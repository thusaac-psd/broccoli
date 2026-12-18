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

/// The quiet auto-cut keeps after any move the director makes by hand.
pub const MANUAL_QUIET_MS: i64 = 20_000;
/// The least a shot stays on air before auto-cut moves on from it.
pub const MIN_SHOT_MS: i64 = 15_000;
/// How long auto-cut leaves a team before it cuts to that team again.
pub const REPEAT_MS: i64 = 60_000;
/// The longest auto-cut keeps its own shot on air before it goes back to
/// the shot it cut away from. The driving console times it; the server
/// holds it to `MIN_SHOT_MS`.
pub const DWELL_MS: i64 = 40_000;
/// How long the driving console may go unheard before auto-cut stops.
pub const LAPSE_MS: i64 = 15_000;
/// The scenes auto-cut may cut away from, besides its own shot: never a
/// slate, a break, the desk, the ceremony or anything else the director
/// put up on purpose.
pub const AUTO_FROM: &[&str] = &["board", "team"];
/// The longest console id and text in a reason.
pub const CONSOLE_MAX: usize = 64;
pub const WHY_TEXT_MAX: usize = 120;

/// Why Auto took a shot: the reason of the suggestion it took, as the
/// engine wrote it, with teams by id; each reader names them from the board.
pub type Why = broccoli_studio_engine::Reason;

/// `why`, unless a name in it (a problem's label) runs past
/// [`WHY_TEXT_MAX`].
fn checked_why(why: Why) -> Result<Why, (Refusal, String)> {
    let long = match serde_json::to_value(&why) {
        Ok(Value::Object(fields)) => fields
            .values()
            .filter_map(Value::as_str)
            .any(|text| text.chars().count() > WHY_TEXT_MAX),
        _ => true,
    };
    if long {
        return Err((
            Refusal::InvalidRequestBody,
            format!("A reason's names are at most {WHY_TEXT_MAX} characters"),
        ));
    }
    Ok(why)
}

/// A reason as stored: the engine's, or the shape studio stored before the
/// engine named reasons (`kind`, the team by id and by name, the problem),
/// read as the engine's nearest reason so an older show and its log still
/// read. A run being judged, or submitted while results were held, reads as
/// a team waiting for that run.
fn stored_why<'de, D: serde::Deserializer<'de>>(reader: D) -> Result<Why, D::Error> {
    use serde::de::Error;

    #[derive(Deserialize)]
    #[serde(rename_all = "kebab-case")]
    enum OldKind {
        FirstSolve,
        NewLeader,
        FreezeSoon,
        AboutToPass,
        ManyTries,
        Judging,
        Submitted,
    }
    #[derive(Deserialize)]
    struct Old {
        kind: OldKind,
        team: Option<i64>,
        problem: Option<String>,
        tries: Option<u32>,
        minutes: Option<u32>,
    }

    let value = Value::deserialize(reader)?;
    if value.get("key").is_some() {
        return serde_json::from_value(value).map_err(D::Error::custom);
    }
    let old: Old = serde_json::from_value(value).map_err(D::Error::custom)?;
    let missing = |field: &str| D::Error::custom(format!("an older reason without its {field}"));
    let team = || {
        old.team
            .and_then(|team| i32::try_from(team).ok())
            .ok_or_else(|| missing("team"))
    };
    let problem = || old.problem.clone().ok_or_else(|| missing("problem"));
    Ok(match old.kind {
        OldKind::FirstSolve => Why::FirstSolve {
            team: team()?,
            problem: problem()?,
        },
        OldKind::NewLeader => Why::NewLeader { team: team()? },
        OldKind::FreezeSoon => Why::FreezeSoon {
            minutes: i64::from(old.minutes.ok_or_else(|| missing("minutes"))?),
        },
        OldKind::ManyTries => Why::ManyTries {
            team: team()?,
            problem: problem()?,
            tries: old.tries.ok_or_else(|| missing("tries"))?,
        },
        OldKind::AboutToPass | OldKind::Judging | OldKind::Submitted => Why::Waiting {
            team: team()?,
            problem: problem()?,
        },
    })
}

/// The console that drives auto-cut: the one that turned it on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Driver {
    /// The console's own id, made when it opened.
    pub console: String,
    /// Who turned it on.
    pub by: String,
    /// When the console last said it is still there, epoch milliseconds.
    pub beat_at_ms: i64,
}

/// A team auto-cut cut to, and when.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recent {
    pub team: i64,
    pub at_ms: i64,
}

/// Why auto-cut stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OffReason {
    /// Someone turned it off.
    TurnedOff,
    /// The director took a shot by hand.
    Take,
    /// The director undid by hand.
    Undo,
    /// The driving console went unheard for `LAPSE_MS`.
    Lapsed,
}

/// The last thing auto-cut did, which every console shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Note {
    Cut {
        #[serde(deserialize_with = "stored_why")]
        why: Why,
        at_ms: i64,
    },
    /// It went back to the shot it cut away from.
    Return { at_ms: i64 },
    Off {
        reason: OffReason,
        by: String,
        at_ms: i64,
    },
}

/// Auto-cut: off while it has no driver.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Auto {
    pub driver: Option<Driver>,
    /// The director keeps the shot on air: no cut and no return.
    #[serde(default)]
    pub paused: bool,
    /// The shot auto-cut first cut away from, which it goes back to.
    pub returns_to: Option<Shot>,
    /// The shot auto-cut put on air, while it is still on air.
    pub own: Option<Shot>,
    /// Teams it cut to in the last `REPEAT_MS`.
    #[serde(default)]
    pub recent: Vec<Recent>,
    pub last: Option<Note>,
}

impl Auto {
    /// Auto-cut turned off for `reason`, keeping only that note.
    fn off(reason: OffReason, by: &str, at_ms: i64) -> Self {
        Self {
            last: Some(Note::Off {
                reason,
                by: by.to_owned(),
                at_ms,
            }),
            ..Self::default()
        }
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
    /// Auto-cut, on or off, and what it did last.
    #[serde(default)]
    pub auto: Auto,
    /// When program last changed, epoch milliseconds.
    #[serde(default)]
    pub on_air_at_ms: Option<i64>,
    /// When the director last moved by hand, epoch milliseconds.
    #[serde(default)]
    pub manual_at_ms: Option<i64>,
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
            auto: Auto::default(),
            on_air_at_ms: None,
            manual_at_ms: None,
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
    /// Turn auto-cut on, driven by `console`.
    AutoOn { console: String },
    /// Turn auto-cut off, from any console.
    AutoOff,
    /// Keep the shot on air, or let auto-cut go on.
    AutoPause(bool),
    /// The driving console cuts to `shot` for `why`. `screens` says whether
    /// a team's screen may go on air now; when not, a team shot plays its
    /// webcam.
    AutoCut {
        console: String,
        shot: Shot,
        why: Why,
        screens: bool,
    },
    /// The driving console goes back to the shot auto-cut cut away from.
    AutoReturn { console: String },
    /// Take the danmaku off air, and out of preview.
    ChatOff,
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
            Move::AutoOn { .. } => "auto-on",
            Move::AutoOff => "auto-off",
            Move::AutoPause(true) => "auto-pause",
            Move::AutoPause(false) => "auto-resume",
            Move::AutoCut { .. } => "auto-cut",
            Move::AutoReturn { .. } => "auto-return",
            Move::ChatOff => "chat-off",
        }
    }
}

/// The scene that draws a slate, named in its params by id (`slate`) and
/// version (`version`).
pub const SLATE: &str = "slate";

/// `shot` without a danmaku (`danmaku::CHAT`): a danmaku airs once, when
/// the director takes it, and never again by an undo, a return or a second
/// take.
pub fn without_chat(shot: &Shot) -> Shot {
    let mut shot = shot.clone();
    shot.params.remove(crate::danmaku::CHAT);
    shot
}

/// Whether `shot` draws slate `id`.
pub fn shows_slate(shot: &Shot, id: i64) -> bool {
    shot.scene == SLATE && shot.params.get("slate").and_then(Value::as_i64) == Some(id)
}

/// `show` as it stands at `now_ms`: auto-cut off once its driving console
/// has gone unheard for `LAPSE_MS`, and whether that turned it off.
pub fn settle(show: &Show, now_ms: i64) -> (Show, bool) {
    match &show.auto.driver {
        Some(driver) if now_ms - driver.beat_at_ms > LAPSE_MS => {
            let at_ms = driver.beat_at_ms + LAPSE_MS;
            let mut next = show.clone();
            // Auto-cut's own shot would stay on air with nobody to time
            // its return, so it goes back with the lapse.
            if let (Some(own), Some(back)) = (&show.auto.own, &show.auto.returns_to)
                && own == &show.program
            {
                next.previous = Some(show.program.clone());
                next.program = back.clone();
                next.on_air_at_ms = Some(at_ms);
            }
            next.auto = Auto::off(OffReason::Lapsed, &driver.by, at_ms);
            (next, true)
        }
        _ => (show.clone(), false),
    }
}

/// The team a shot shows: a team shot's `team`, a number or its digits.
fn shot_team(shot: &Shot) -> Option<i64> {
    if shot.scene != "team" {
        return None;
    }
    match shot.params.get("team")? {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

/// Why auto-cut may not move now, if it may not.
fn auto_waits(show: &Show, console: &str, now_ms: i64) -> Result<(), (Refusal, String)> {
    let auto = &show.auto;
    if auto.driver.as_ref().map(|d| d.console.as_str()) != Some(console) {
        return Err((
            Refusal::AutoNotDriver,
            "Auto-cut is off, or another console drives it".into(),
        ));
    }
    let wait = |why: &str| Err((Refusal::AutoWaits, why.to_owned()));
    if auto.paused {
        return wait("The director keeps this shot");
    }
    if show.held {
        return wait("The show is held");
    }
    let since = |at: Option<i64>| at.map_or(i64::MAX, |at| now_ms - at);
    if since(show.manual_at_ms) < MANUAL_QUIET_MS {
        return wait("The director moved in the last 20 seconds");
    }
    if since(show.on_air_at_ms) < MIN_SHOT_MS {
        return wait("The shot on air has run less than 15 seconds");
    }
    Ok(())
}

/// `show` after `mv` by `by`, made at `now_ms` on the show the console
/// read at `expected`.
pub fn apply(
    show: &Show,
    expected: i64,
    mv: Move,
    now_ms: i64,
    by: &str,
) -> Result<Show, (Refusal, String)> {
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
    let by_hand = |next: &mut Show, reason: OffReason| {
        next.manual_at_ms = Some(now_ms);
        next.on_air_at_ms = Some(now_ms);
        if next.auto.driver.is_some() {
            next.auto = Auto::off(reason, by, now_ms);
        } else {
            next.auto.own = None;
            next.auto.returns_to = None;
        }
    };
    match mv {
        Move::Preview(shot) => {
            next.preview = shot.checked()?;
            next.manual_at_ms = Some(now_ms);
        }
        Move::Take => {
            next.previous = Some(show.program.clone());
            next.program = show.preview.clone();
            next.preview = without_chat(&show.preview);
            by_hand(&mut next, OffReason::Take);
        }
        Move::Undo => {
            let Some(previous) = show.previous.clone() else {
                return Err((
                    Refusal::NothingToUndo,
                    "Nothing has been taken to air yet".into(),
                ));
            };
            next.previous = Some(show.program.clone());
            next.program = without_chat(&previous);
            by_hand(&mut next, OffReason::Undo);
        }
        Move::Hold(held) => {
            next.held = held;
            next.manual_at_ms = Some(now_ms);
        }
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
        Move::AutoOn { console } => {
            if console.is_empty() || console.len() > CONSOLE_MAX {
                return Err((
                    Refusal::InvalidRequestBody,
                    format!("A console id is 1 to {CONSOLE_MAX} bytes"),
                ));
            }
            next.auto = Auto {
                driver: Some(Driver {
                    console,
                    by: by.to_owned(),
                    beat_at_ms: now_ms,
                }),
                ..Auto::default()
            };
        }
        Move::AutoOff => next.auto = Auto::off(OffReason::TurnedOff, by, now_ms),
        Move::AutoPause(paused) => {
            if next.auto.driver.is_none() {
                return Err((Refusal::AutoNotDriver, "Auto-cut is off".into()));
            }
            next.auto.paused = paused;
        }
        Move::AutoCut {
            console,
            mut shot,
            why,
            screens,
        } => {
            auto_waits(show, &console, now_ms)?;
            let own = show.auto.own.as_ref() == Some(&show.program);
            if !own && !AUTO_FROM.contains(&show.program.scene.as_str()) {
                return Err((
                    Refusal::AutoWaits,
                    "The director put this shot on air: auto-cut leaves it".into(),
                ));
            }
            let why = checked_why(why)?;
            let recent: Vec<Recent> = show
                .auto
                .recent
                .iter()
                .filter(|r| now_ms - r.at_ms < REPEAT_MS)
                .cloned()
                .collect();
            let team = shot_team(&shot).or(why.team().map(i64::from));
            if let Some(team) = team
                && recent.iter().any(|r| r.team == team)
            {
                return Err((
                    Refusal::AutoWaits,
                    "Auto-cut showed this team in the last minute".into(),
                ));
            }
            if shot.scene == "team" && !screens {
                shot.params.insert("view".into(), Value::from("cam"));
            }
            let shot = shot.checked()?;
            next.previous = Some(show.program.clone());
            next.program = shot.clone();
            next.on_air_at_ms = Some(now_ms);
            let auto = &mut next.auto;
            if !own {
                auto.returns_to = Some(without_chat(&show.program));
            }
            auto.own = Some(shot);
            auto.recent = recent;
            if let Some(team) = team {
                auto.recent.push(Recent {
                    team,
                    at_ms: now_ms,
                });
            }
            auto.last = Some(Note::Cut { why, at_ms: now_ms });
        }
        Move::AutoReturn { console } => {
            auto_waits(show, &console, now_ms)?;
            let (Some(own), Some(back)) = (&show.auto.own, &show.auto.returns_to) else {
                return Err((Refusal::AutoWaits, "Auto-cut has nothing on air".into()));
            };
            if own != &show.program {
                return Err((Refusal::AutoWaits, "Auto-cut has nothing on air".into()));
            }
            next.previous = Some(show.program.clone());
            next.program = back.clone();
            next.on_air_at_ms = Some(now_ms);
            next.auto.own = None;
            next.auto.returns_to = None;
            next.auto.last = Some(Note::Return { at_ms: now_ms });
        }
        Move::ChatOff => {
            next.program = without_chat(&show.program);
            next.preview = without_chat(&show.preview);
        }
    }
    Ok(next)
}

#[cfg(test)]
mod tests {

    /// A show and log stored before the engine named reasons still read,
    /// each older reason as the engine's nearest.
    #[test]
    fn an_older_reason_reads_as_the_engines_nearest() {
        let read = |why: Value| {
            let note: Note =
                serde_json::from_value(json!({ "kind": "cut", "why": why, "at_ms": 1 })).unwrap();
            match note {
                Note::Cut { why, .. } => why,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(
            read(json!({ "kind": "first-solve", "team": 7, "name": "Seven", "problem": "C" })),
            Why::FirstSolve {
                team: 7,
                problem: "C".into()
            }
        );
        assert_eq!(
            read(json!({ "kind": "new-leader", "team": 7, "name": "Seven" })),
            Why::NewLeader { team: 7 }
        );
        assert_eq!(
            read(json!({ "kind": "freeze-soon", "minutes": 4 })),
            Why::FreezeSoon { minutes: 4 }
        );
        assert_eq!(
            read(
                json!({ "kind": "many-tries", "team": 7, "name": "Seven", "problem": "B", "tries": 3 })
            ),
            Why::ManyTries {
                team: 7,
                problem: "B".into(),
                tries: 3
            }
        );
        for kind in ["about-to-pass", "judging", "submitted"] {
            assert_eq!(
                read(
                    json!({ "kind": kind, "team": 7, "name": "Seven", "problem": "D", "passes": "Six" })
                ),
                Why::Waiting {
                    team: 7,
                    problem: "D".into()
                },
                "{kind}"
            );
        }
        // The engine's own shape reads as it is.
        assert_eq!(
            read(json!({ "key": "waiting", "team": 7, "problem": "C" })),
            Why::Waiting {
                team: 7,
                problem: "C".into()
            }
        );
        // A stored show with such a note still reads whole.
        let show: Show = serde_json::from_value(json!({
            "version": 3, "program": { "scene": "board", "params": {} },
            "preview": { "scene": "board", "params": {} }, "previous": null,
            "held": false, "pinned_run": null,
            "auto": { "driver": null, "returns_to": null, "own": null,
                      "last": { "kind": "cut", "at_ms": 1,
                                "why": { "kind": "judging", "team": 7, "name": "Seven", "problem": "C" } } },
        }))
        .unwrap();
        assert!(matches!(
            show.auto.last,
            Some(Note::Cut {
                why: Why::Waiting { team: 7, .. },
                ..
            })
        ));
    }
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
        let show = apply(&show, 0, Move::Preview(shot("board")), 0, "").unwrap();
        assert_eq!((show.version, &show.program.scene), (1, &BLANK.to_string()));
        let show = apply(&show, 1, Move::Take, 0, "").unwrap();
        assert_eq!(show.program, shot("board"));
        assert_eq!(show.previous, Some(Shot::blank()));
        // Preview stays loaded: taking it again is a no-op on air.
        assert_eq!(show.preview, shot("board"));
        let show = apply(&show, 2, Move::Undo, 0, "").unwrap();
        assert_eq!(show.program, Shot::blank());
        // Undo twice is redo.
        let show = apply(&show, 3, Move::Undo, 0, "").unwrap();
        assert_eq!(show.program, shot("board"));
        assert_eq!(show.version, 4);
    }

    #[test]
    fn a_danmaku_airs_once_when_taken_and_comes_off_by_hand() {
        let mut with_chat = shot("board");
        with_chat.params.insert(
            crate::danmaku::CHAT.into(),
            json!({"name": "Ada", "text": "AC!"}),
        );
        let show = apply(&Show::default(), 0, Move::Preview(with_chat.clone()), 0, "").unwrap();
        let show = apply(&show, 1, Move::Take, 0, "").unwrap();
        assert_eq!(show.program, with_chat);
        assert_eq!(show.preview, shot("board"), "a second take airs no danmaku");
        let off = apply(&show, 2, Move::ChatOff, 0, "").unwrap();
        assert_eq!(off.program, shot("board"));
        assert_eq!(Move::ChatOff.action(), "chat-off");
        // Undo back to a shot that carried a danmaku brings the shot back,
        // not the danmaku.
        let show = apply(&show, 2, Move::Preview(shot("stats")), 0, "").unwrap();
        let show = apply(&show, 3, Move::Take, 0, "").unwrap();
        let show = apply(&show, 4, Move::Undo, 0, "").unwrap();
        assert_eq!(show.program, shot("board"));
    }

    #[test]
    fn a_move_on_an_old_version_is_refused() {
        let show = apply(&Show::default(), 0, Move::Hold(true), 0, "").unwrap();
        assert!(show.held);
        let (code, _) = apply(&show, 0, Move::Take, 0, "").unwrap_err();
        assert_eq!(code, Refusal::ShowChanged);
    }

    #[test]
    fn a_pin_keeps_one_run_until_it_is_let_go_or_replaced() {
        let show = apply(&Show::default(), 0, Move::Pin(Some(41)), 0, "").unwrap();
        assert_eq!(show.pinned_run, Some(41));
        // A take leaves the pin: it is the ticker's, not the shot's.
        let show = apply(&show, 1, Move::Take, 0, "").unwrap();
        assert_eq!(show.pinned_run, Some(41));
        let show = apply(&show, 2, Move::Pin(Some(42)), 0, "").unwrap();
        assert_eq!(show.pinned_run, Some(42));
        let show = apply(&show, 3, Move::Pin(None), 0, "").unwrap();
        assert_eq!(show.pinned_run, None);
        assert_eq!(Move::Pin(Some(1)).action(), "pin");
        assert_eq!(Move::Pin(None).action(), "unpin");
    }

    #[test]
    fn undo_with_nothing_taken_is_refused() {
        let (code, _) = apply(&Show::default(), 0, Move::Undo, 0, "").unwrap_err();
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
        let show = apply(&Show::default(), 0, Move::Preview(slate(1)), 0, "").unwrap();
        let refused = apply(
            &show,
            1,
            Move::UpdateSlate {
                slate: 7,
                version: 2,
            },
            0,
            "",
        );
        assert_eq!(refused.unwrap_err().0, Refusal::SlateNotOnAir);
        let show = apply(&show, 1, Move::Take, 0, "").unwrap();
        let show = apply(
            &show,
            2,
            Move::UpdateSlate {
                slate: 7,
                version: 3,
            },
            0,
            "",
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
            0,
            "",
        );
        assert!(other.is_err());
    }

    /// A show on `program` since time 0, with auto-cut on and driven by
    /// console "a", and nothing done by hand.
    fn auto_on(program: Shot) -> Show {
        let show = Show {
            program,
            on_air_at_ms: Some(0),
            ..Show::default()
        };
        let console = "a".to_string();
        apply(&show, 0, Move::AutoOn { console }, 0, "dana").unwrap()
    }

    fn team(id: i64) -> Shot {
        Shot {
            scene: "team".into(),
            params: json!({ "team": id }).as_object().cloned().unwrap(),
        }
    }

    fn why(team: i64) -> Why {
        Why::FirstSolve {
            team: i32::try_from(team).unwrap(),
            problem: "C".into(),
        }
    }

    fn cut(show: &Show, console: &str, to: i64, now: i64) -> Result<Show, Refusal> {
        apply(
            show,
            show.version,
            Move::AutoCut {
                console: console.into(),
                shot: team(to),
                why: why(to),
                screens: true,
            },
            now,
            "dana",
        )
        .map_err(|(code, _)| code)
    }

    #[test]
    fn auto_cut_takes_straight_to_program_and_leaves_preview_alone() {
        let mut show = auto_on(shot("board"));
        show.preview = shot("stats");
        let show = cut(&show, "a", 7, 15_000).unwrap();
        assert_eq!(show.program, team(7));
        assert_eq!(show.preview, shot("stats"));
        assert_eq!(show.previous, Some(shot("board")));
        assert_eq!(show.auto.returns_to, Some(shot("board")));
        assert_eq!(
            show.auto.last,
            Some(Note::Cut {
                why: why(7),
                at_ms: 15_000
            })
        );
        assert_eq!(
            Move::AutoCut {
                console: String::new(),
                shot: team(1),
                why: why(1),
                screens: true
            }
            .action(),
            "auto-cut"
        );
    }

    #[test]
    fn only_the_console_that_turned_auto_cut_on_may_cut() {
        let show = auto_on(shot("board"));
        assert_eq!(cut(&show, "b", 7, 30_000), Err(Refusal::AutoNotDriver));
        let off = apply(&show, show.version, Move::AutoOff, 1, "lee").unwrap();
        assert_eq!(cut(&off, "a", 7, 30_000), Err(Refusal::AutoNotDriver));
        assert_eq!(
            off.auto.last,
            Some(Note::Off {
                reason: OffReason::TurnedOff,
                by: "lee".into(),
                at_ms: 1
            })
        );
        // Turned on again from another console, that one drives.
        let console = "b".to_string();
        let show = apply(&off, off.version, Move::AutoOn { console }, 2, "lee").unwrap();
        assert!(cut(&show, "b", 7, 30_000).is_ok());
        assert_eq!(cut(&show, "a", 7, 30_000), Err(Refusal::AutoNotDriver));
    }

    #[test]
    fn auto_cut_waits_while_held_or_kept() {
        let mut show = auto_on(shot("board"));
        show.held = true;
        assert_eq!(cut(&show, "a", 7, 30_000), Err(Refusal::AutoWaits));
        let show = auto_on(shot("board"));
        let kept = apply(&show, show.version, Move::AutoPause(true), 1, "dana").unwrap();
        assert_eq!(cut(&kept, "a", 7, 30_000), Err(Refusal::AutoWaits));
        let going = apply(&kept, kept.version, Move::AutoPause(false), 2, "dana").unwrap();
        assert!(cut(&going, "a", 7, 30_000).is_ok());
    }

    #[test]
    fn auto_cut_waits_20_seconds_after_a_move_by_hand() {
        let show = auto_on(shot("board"));
        let show = apply(
            &show,
            show.version,
            Move::Preview(shot("stats")),
            10_000,
            "dana",
        )
        .unwrap();
        assert_eq!(cut(&show, "a", 7, 29_999), Err(Refusal::AutoWaits));
        assert!(cut(&show, "a", 7, 30_000).is_ok());
    }

    #[test]
    fn a_shot_stays_15_seconds_before_auto_cut_moves_on() {
        let show = auto_on(shot("board"));
        assert_eq!(cut(&show, "a", 7, 14_999), Err(Refusal::AutoWaits));
        let show = cut(&show, "a", 7, 15_000).unwrap();
        assert_eq!(cut(&show, "a", 8, 29_999), Err(Refusal::AutoWaits));
        // From its own shot to another team: back still goes to the board.
        let show = cut(&show, "a", 8, 30_000).unwrap();
        assert_eq!(show.auto.returns_to, Some(shot("board")));
    }

    #[test]
    fn auto_cut_leaves_a_team_alone_for_a_minute() {
        let show = auto_on(shot("board"));
        let show = cut(&show, "a", 7, 15_000).unwrap();
        let show = cut(&show, "a", 8, 30_000).unwrap();
        assert_eq!(cut(&show, "a", 7, 74_999), Err(Refusal::AutoWaits));
        let show = cut(&show, "a", 7, 75_000).unwrap();
        // The minute-old cut to 7 is forgotten; 8 is still recent.
        let teams: Vec<i64> = show.auto.recent.iter().map(|r| r.team).collect();
        assert_eq!(teams, vec![8, 7]);
    }

    #[test]
    fn auto_cut_never_cuts_away_from_a_shot_the_director_chose() {
        for scene in [
            "slate",
            "hold",
            "paused",
            "ceremony",
            "lower-third",
            "split",
            "blank",
        ] {
            let show = auto_on(shot(scene));
            assert_eq!(
                cut(&show, "a", 7, 60_000),
                Err(Refusal::AutoWaits),
                "{scene}"
            );
        }
        for scene in ["board", "team"] {
            assert!(
                cut(&auto_on(shot(scene)), "a", 7, 60_000).is_ok(),
                "{scene}"
            );
        }
        // Its own first-solve shot is its to leave.
        let show = auto_on(shot("board"));
        let show = apply(
            &show,
            show.version,
            Move::AutoCut {
                console: "a".into(),
                shot: shot("first-solve"),
                why: why(3),
                screens: true,
            },
            15_000,
            "dana",
        )
        .unwrap();
        assert!(cut(&show, "a", 7, 30_000).is_ok());
    }

    #[test]
    fn while_screens_may_not_go_on_air_an_auto_cut_plays_the_webcam() {
        let show = auto_on(shot("board"));
        let held = apply(
            &show,
            show.version,
            Move::AutoCut {
                console: "a".into(),
                shot: team(7),
                why: why(7),
                screens: false,
            },
            15_000,
            "dana",
        )
        .unwrap();
        assert_eq!(held.program.params.get("view"), Some(&json!("cam")));
        let open = cut(&show, "a", 7, 15_000).unwrap();
        assert_eq!(open.program.params.get("view"), None);
    }

    #[test]
    fn auto_cut_goes_back_to_where_it_cut_away_from() {
        let show = auto_on(shot("board"));
        let console = || "a".to_string();
        let back = |show: &Show, now| {
            apply(
                show,
                show.version,
                Move::AutoReturn { console: console() },
                now,
                "dana",
            )
        };
        assert_eq!(back(&show, 60_000).unwrap_err().0, Refusal::AutoWaits);
        let show = cut(&show, "a", 7, 15_000).unwrap();
        assert_eq!(back(&show, 29_999).unwrap_err().0, Refusal::AutoWaits);
        let show = back(&show, 55_000).unwrap();
        assert_eq!(show.program, shot("board"));
        assert_eq!(show.auto.own, None);
        assert_eq!(show.auto.last, Some(Note::Return { at_ms: 55_000 }));
    }

    #[test]
    fn a_take_or_undo_by_hand_turns_auto_cut_off_and_says_so() {
        let show = cut(&auto_on(shot("board")), "a", 7, 15_000).unwrap();
        let taken = apply(&show, show.version, Move::Take, 20_000, "lee").unwrap();
        assert_eq!(taken.auto.driver, None);
        assert_eq!(
            taken.auto.last,
            Some(Note::Off {
                reason: OffReason::Take,
                by: "lee".into(),
                at_ms: 20_000
            })
        );
        let undone = apply(&show, show.version, Move::Undo, 20_000, "lee").unwrap();
        assert_eq!(undone.program, shot("board"));
        assert!(matches!(
            undone.auto.last,
            Some(Note::Off {
                reason: OffReason::Undo,
                ..
            })
        ));
    }

    #[test]
    fn auto_cut_stops_once_its_console_goes_unheard() {
        let show = auto_on(shot("board"));
        let (same, lapsed) = settle(&show, LAPSE_MS);
        assert!(!lapsed);
        assert_eq!(same, show);
        let (show, lapsed) = settle(&show, LAPSE_MS + 1);
        assert!(lapsed);
        assert_eq!(
            show.auto.last,
            Some(Note::Off {
                reason: OffReason::Lapsed,
                by: "dana".into(),
                at_ms: LAPSE_MS
            })
        );
        assert_eq!(
            cut(&show, "a", 7, LAPSE_MS + 1),
            Err(Refusal::AutoNotDriver)
        );
    }

    #[test]
    fn a_lapse_while_auto_cut_has_its_own_shot_on_air_goes_back() {
        let show = auto_on(shot("board"));
        let show = cut(&show, "a", 7, 15_000).unwrap();
        let (show, lapsed) = settle(&show, 15_000 + LAPSE_MS);
        assert!(lapsed);
        assert_eq!(show.program, shot("board"));
        assert_eq!(show.previous, Some(team(7)));
        assert_eq!(show.on_air_at_ms, Some(LAPSE_MS));
        assert_eq!(show.auto.own, None);
        assert_eq!(show.auto.returns_to, None);
    }

    #[test]
    fn a_lapse_leaves_a_shot_auto_cut_did_not_put_on_air() {
        let show = auto_on(team(3));
        let (show, lapsed) = settle(&show, LAPSE_MS + 1);
        assert!(lapsed);
        assert_eq!(show.program, team(3));
        assert_eq!(show.on_air_at_ms, Some(0));
    }

    #[test]
    fn the_repeat_rule_reads_the_team_from_the_shot() {
        let show = auto_on(shot("board"));
        let show = cut(&show, "a", 7, 15_000).unwrap();
        let mut shot = team(7);
        shot.params.insert("team".into(), json!("7"));
        let again = apply(
            &show,
            show.version,
            Move::AutoCut {
                console: "a".into(),
                shot,
                why: why(9),
                screens: true,
            },
            30_000,
            "dana",
        );
        assert_eq!(again.map_err(|(code, _)| code), Err(Refusal::AutoWaits));
    }
}
