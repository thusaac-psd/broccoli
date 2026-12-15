//! The show state and the director's moves on it, kept off wasm so they
//! unit-test on the host. A move is checked against the version the console
//! last read, so of two consoles the second is told the show changed instead
//! of overwriting the first.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::refusal::Refusal;

/// The longest scene name.
pub const SCENE_MAX: usize = 40;

/// The most bytes a shot's parameters take, as JSON.
pub const PARAMS_MAX_BYTES: usize = 4096;

/// What the show starts with, and what a contest with no show reads.
pub const BLANK: &str = "blank";

/// What one overlay page draws: a scene, named by the overlay kit (`board`,
/// `team`, `card`, ...), and what it needs to draw it (a team's id, a card's
/// text). The server checks its shape and size only; what a scene means is
/// the overlays'.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    pub scene: String,
    #[serde(default)]
    pub params: Map<String, Value>,
}

impl Shot {
    pub fn blank() -> Self {
        Self {
            scene: BLANK.into(),
            params: Map::new(),
        }
    }

    /// The shot, or why it is refused.
    pub fn checked(self) -> Result<Self, (Refusal, String)> {
        let scene_ok = (1..=SCENE_MAX).contains(&self.scene.len())
            && self
                .scene
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
        if !scene_ok {
            return Err((
                Refusal::InvalidScene,
                format!("A scene name is 1 to {SCENE_MAX} of a-z, 0-9, '_' and '-'"),
            ));
        }
        let size = serde_json::to_vec(&self.params).map_or(usize::MAX, |b| b.len());
        if size > PARAMS_MAX_BYTES {
            return Err((
                Refusal::InvalidParams,
                format!("A shot's parameters are at most {PARAMS_MAX_BYTES} bytes"),
            ));
        }
        Ok(self)
    }
}

/// A contest's show, as stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Show {
    /// Grows by one with every move.
    pub version: i64,
    /// What is on air.
    pub program: Shot,
    /// What the director has ready to take.
    pub preview: Shot,
    /// What was on air before the last take or undo: what undo restores.
    pub previous: Option<Shot>,
    /// Whether the overlays hold their current frame.
    pub held: bool,
    /// The run the director keeps on the ticker, by its id, whatever the
    /// ticker's rules for how long a run stays.
    pub pinned_run: Option<i64>,
}

impl Default for Show {
    fn default() -> Self {
        Self {
            version: 0,
            program: Shot::blank(),
            preview: Shot::blank(),
            previous: None,
            held: false,
            pinned_run: None,
        }
    }
}

/// One of the director's moves.
#[derive(Debug, Clone, PartialEq)]
pub enum Move {
    /// Ready `shot` in preview.
    Preview(Shot),
    /// Put preview on air.
    Take,
    /// Put back what was on air before the last take or undo.
    Undo,
    /// Hold the overlays' frame, or release it.
    Hold(bool),
    /// Keep a run on the ticker, or let it go.
    Pin(Option<i64>),
    /// Move slate `slate`, on air or in preview, to `version`: its latest
    /// save. A slate on air keeps the version taken until this.
    UpdateSlate { slate: i64, version: i64 },
}

impl Move {
    /// The name the show log files it under.
    pub fn action(&self) -> &'static str {
        match self {
            Move::Preview(_) => "preview",
            Move::Take => "take",
            Move::Undo => "undo",
            Move::Hold(true) => "hold",
            Move::Hold(false) => "release",
            Move::Pin(Some(_)) => "pin",
            Move::Pin(None) => "unpin",
            Move::UpdateSlate { .. } => "update-slate",
        }
    }
}

/// The scene that draws a slate, named in its params by id (`slate`) and
/// version (`version`).
pub const SLATE: &str = "slate";

/// Whether `shot` draws slate `id`.
pub fn shows_slate(shot: &Shot, id: i64) -> bool {
    shot.scene == SLATE && shot.params.get("slate").and_then(Value::as_i64) == Some(id)
}

/// `show` after `mv`, made on the show the console read at `expected`.
pub fn apply(show: &Show, expected: i64, mv: Move) -> Result<Show, (Refusal, String)> {
    if expected != show.version {
        return Err((
            Refusal::ShowChanged,
            format!(
                "The show is at version {}, not {expected}: another move came first",
                show.version
            ),
        ));
    }
    let mut next = show.clone();
    next.version += 1;
    match mv {
        Move::Preview(shot) => next.preview = shot.checked()?,
        Move::Take => {
            next.previous = Some(show.program.clone());
            next.program = show.preview.clone();
        }
        Move::Undo => {
            let Some(previous) = show.previous.clone() else {
                return Err((
                    Refusal::NothingToUndo,
                    "Nothing has been taken to air yet".into(),
                ));
            };
            next.previous = Some(show.program.clone());
            next.program = previous;
        }
        Move::Hold(held) => next.held = held,
        Move::Pin(run) => next.pinned_run = run,
        Move::UpdateSlate { slate, version } => {
            if !shows_slate(&show.program, slate) {
                return Err((Refusal::SlateNotOnAir, "That slate is not on air".into()));
            }
            for shot in [&mut next.program, &mut next.preview] {
                if shows_slate(shot, slate) {
                    shot.params.insert("version".into(), Value::from(version));
                }
            }
        }
    }
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn shot(scene: &str) -> Shot {
        Shot {
            scene: scene.into(),
            params: Map::new(),
        }
    }

    #[test]
    fn preview_then_take_puts_it_on_air_and_undo_puts_back_what_was() {
        let show = Show::default();
        let show = apply(&show, 0, Move::Preview(shot("board"))).unwrap();
        assert_eq!((show.version, &show.program.scene), (1, &BLANK.to_string()));
        let show = apply(&show, 1, Move::Take).unwrap();
        assert_eq!(show.program, shot("board"));
        assert_eq!(show.previous, Some(Shot::blank()));
        // Preview stays loaded: taking it again is a no-op on air.
        assert_eq!(show.preview, shot("board"));
        let show = apply(&show, 2, Move::Undo).unwrap();
        assert_eq!(show.program, Shot::blank());
        // Undo twice is redo.
        let show = apply(&show, 3, Move::Undo).unwrap();
        assert_eq!(show.program, shot("board"));
        assert_eq!(show.version, 4);
    }

    #[test]
    fn a_move_on_an_old_version_is_refused() {
        let show = apply(&Show::default(), 0, Move::Hold(true)).unwrap();
        assert!(show.held);
        let (code, _) = apply(&show, 0, Move::Take).unwrap_err();
        assert_eq!(code, Refusal::ShowChanged);
    }

    #[test]
    fn a_pin_keeps_one_run_until_it_is_let_go_or_replaced() {
        let show = apply(&Show::default(), 0, Move::Pin(Some(41))).unwrap();
        assert_eq!(show.pinned_run, Some(41));
        // A take leaves the pin: it is the ticker's, not the shot's.
        let show = apply(&show, 1, Move::Take).unwrap();
        assert_eq!(show.pinned_run, Some(41));
        let show = apply(&show, 2, Move::Pin(Some(42))).unwrap();
        assert_eq!(show.pinned_run, Some(42));
        let show = apply(&show, 3, Move::Pin(None)).unwrap();
        assert_eq!(show.pinned_run, None);
        assert_eq!(Move::Pin(Some(1)).action(), "pin");
        assert_eq!(Move::Pin(None).action(), "unpin");
    }

    #[test]
    fn undo_with_nothing_taken_is_refused() {
        let (code, _) = apply(&Show::default(), 0, Move::Undo).unwrap_err();
        assert_eq!(code, Refusal::NothingToUndo);
    }

    #[test]
    fn a_shot_is_checked_for_its_scene_and_size() {
        for bad in ["", "Board", "a b", &"x".repeat(SCENE_MAX + 1)] {
            let (code, _) = shot(bad).checked().unwrap_err();
            assert_eq!(code, Refusal::InvalidScene, "{bad:?}");
        }
        let mut big = shot("card");
        big.params
            .insert("text".into(), json!("x".repeat(PARAMS_MAX_BYTES)));
        let (code, _) = big.checked().unwrap_err();
        assert_eq!(code, Refusal::InvalidParams);
        let mut team = shot("team");
        team.params.insert("team_id".into(), json!(12));
        assert!(team.checked().is_ok());
    }

    #[test]
    fn updating_a_slate_on_air_moves_it_to_its_latest_version() {
        let slate = |version: i64| Shot {
            scene: SLATE.into(),
            params: json!({ "slate": 7, "version": version })
                .as_object()
                .cloned()
                .unwrap(),
        };
        let show = apply(&Show::default(), 0, Move::Preview(slate(1))).unwrap();
        let refused = apply(
            &show,
            1,
            Move::UpdateSlate {
                slate: 7,
                version: 2,
            },
        );
        assert_eq!(refused.unwrap_err().0, Refusal::SlateNotOnAir);
        let show = apply(&show, 1, Move::Take).unwrap();
        let show = apply(
            &show,
            2,
            Move::UpdateSlate {
                slate: 7,
                version: 3,
            },
        )
        .unwrap();
        assert_eq!(show.program, slate(3));
        assert_eq!(show.preview, slate(3));
        // What undo puts back is what was on air before the take.
        assert_eq!(show.previous, Some(Shot::blank()));
        let other = apply(
            &show,
            3,
            Move::UpdateSlate {
                slate: 8,
                version: 1,
            },
        );
        assert!(other.is_err());
    }
}
