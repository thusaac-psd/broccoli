//! The show state and the director's moves on it, kept off wasm so they
//! unit-test on the host. A move is checked against the version the console
//! last read, so of two consoles the second is told the show changed instead
//! of overwriting the first.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use broccoli_server_sdk::types::ResultsHeld;
use broccoli_studio_engine::Stakes;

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
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Shot {
    pub scene: String,
    #[serde(default)]
    #[cfg_attr(test, ts(type = "Record<string, unknown>"))]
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

/// The quiet Auto keeps after any move the director makes by hand.
pub const MANUAL_QUIET_MS: i64 = 20_000;
/// How long Auto stays on with no suggestions posted before it turns
/// itself off: it says so in the log, and the shot on air stays.
pub const UNHEARD_MS: i64 = 60_000;
/// The scenes Auto may cut away from, whoever put them on air: never a
/// slate, a break, the desk, the ceremony or anything else the director
/// put up on purpose. The console's `auto.ts` holds the same list, pinned by
/// its test.
pub const AUTO_FROM: &[&str] = &["board", "team", "first-solve"];
/// The scene of the standings, which Auto goes back to.
pub const STANDINGS: &str = "board";
/// The standings' param for their page, 0-based: none for the first.
pub const PAGE: &str = "page";
/// The standings' param for the team they are centred on, whatever page.
pub const AROUND: &str = "around";
/// The most teams Auto remembers showing, newest kept.
pub const SHOWN_MAX: usize = 4096;
/// The shot param that holds the bar's notice.
pub const NOTICE: &str = "notice";
/// The longest text in a reason.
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

/// Who turned Auto on, and when.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Driver {
    pub by: String,
    /// Epoch milliseconds. A show stored while a console drove Auto keeps
    /// that console's last beat here.
    #[serde(alias = "beat_at_ms")]
    pub on_at_ms: i64,
}

/// A team that went on air, by Auto or by hand, and when.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recent {
    pub team: i64,
    pub at_ms: i64,
}

/// Why Auto stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum OffReason {
    /// Someone turned it off.
    TurnedOff,
    /// The director took a shot by hand: an older show's reason, from
    /// before a move by hand only kept Auto quiet.
    Take,
    /// The director undid by hand, as `Take`.
    Undo,
    /// No suggestions came for `UNHEARD_MS`.
    Lapsed,
}

/// The last thing Auto did, which every console shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Note {
    Cut {
        #[serde(deserialize_with = "stored_why")]
        why: Why,
        at_ms: i64,
    },
    /// It went back to the standings.
    Return { at_ms: i64 },
    Off {
        reason: OffReason,
        by: String,
        at_ms: i64,
    },
}

/// Auto: off while it has no driver.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Auto {
    pub driver: Option<Driver>,
    /// The director pinned the shot on air: Auto leaves it until it is
    /// unpinned, or the director puts another shot on air.
    #[serde(default)]
    pub paused: bool,
    /// The shot Auto put on air, while it is still on air: with the danmaku
    /// the director aired over it, if any.
    pub own: Option<Shot>,
    /// How much the story Auto took for `own` matters.
    #[serde(default)]
    pub own_stakes: Option<Stakes>,
    /// When each team last went on air, one entry a team, oldest first.
    #[serde(default)]
    pub shown: Vec<Recent>,
    /// When Auto last turned a page of the standings.
    #[serde(default)]
    pub paged_at_ms: Option<i64>,
    pub last: Option<Note>,
}

impl Auto {
    /// Auto turned off for `reason`, keeping that note and the teams shown.
    fn off(&self, reason: OffReason, by: &str, at_ms: i64) -> Self {
        Self {
            last: Some(Note::Off {
                reason,
                by: by.to_owned(),
                at_ms,
            }),
            shown: self.shown.clone(),
            ..Self::default()
        }
    }

    /// When `team` last went on air.
    pub fn shown_at(&self, team: i64) -> Option<i64> {
        self.shown.iter().find(|r| r.team == team).map(|r| r.at_ms)
    }

    /// Notes `team` on air at `at_ms`.
    fn show_team(&mut self, team: i64, at_ms: i64) {
        self.shown.retain(|r| r.team != team);
        self.shown.push(Recent { team, at_ms });
        if self.shown.len() > SHOWN_MAX {
            let extra = self.shown.len() - SHOWN_MAX;
            self.shown.drain(..extra);
        }
    }
}

/// The scene that replays a team's webcam around a verdict: `team`, and
/// `verdict_at_ms`, when the verdict was given on the server's clock.
pub const REPLAY: &str = "replay";
/// How long after its verdict a story that went on air may be replayed.
pub const REPLAY_OFFER_MS: i64 = 120_000;
/// A replay plays the webcam from this long before the verdict...
pub const REPLAY_BEFORE_MS: i64 = 3_000;
/// ...to this long after it.
pub const REPLAY_AFTER_MS: i64 = 7_000;
/// A replay is ready once this long after the verdict is recorded: its
/// end, and a second for the relay to write it.
pub const REPLAY_READY_MS: i64 = REPLAY_AFTER_MS + 1_000;
/// The longest an overlay takes besides playing a clip that is ready: to hear
/// of the take, to get its token and the relay's list and to fetch the clip
/// (`ASK_TIMEOUT_MS` twice and `CLIP_TIMEOUT_MS` in the frontend's `clip.ts`,
/// pinned by `clip.test.ts`), and to report the end.
pub const REPLAY_SLACK_MS: i64 = 15_000;

/// A high story that went on air: what a replay replays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Aired {
    pub team: i64,
    /// When the verdict that made the story was given, epoch milliseconds
    /// on the server's clock.
    pub verdict_at_ms: i64,
    pub why: Why,
    /// When it went on air, epoch milliseconds.
    pub at_ms: i64,
}

impl Aired {
    /// The shot that replays it.
    pub fn replay(&self) -> Shot {
        let mut params = Map::new();
        params.insert("team".into(), Value::from(self.team));
        params.insert("verdict_at_ms".into(), Value::from(self.verdict_at_ms));
        Shot {
            scene: REPLAY.into(),
            params,
        }
    }
}

/// When a replay taken at `at_ms` is over, whatever the overlays say: they
/// play it once it is recorded, [`REPLAY_READY_MS`] after its verdict, if it
/// was taken before that.
fn replay_deadline_ms(at_ms: i64, verdict_at_ms: i64) -> i64 {
    at_ms.max(verdict_at_ms + REPLAY_READY_MS)
        + REPLAY_BEFORE_MS
        + REPLAY_AFTER_MS
        + REPLAY_SLACK_MS
}

/// The team and verdict a replay shot plays.
pub fn replayed(shot: &Shot) -> Option<(i32, i64)> {
    if shot.scene != REPLAY {
        return None;
    }
    let team = shot.params.get("team").and_then(Value::as_i64)?;
    let verdict_at_ms = shot.params.get("verdict_at_ms").and_then(Value::as_i64)?;
    Some((i32::try_from(team).ok()?, verdict_at_ms))
}

/// A replay on air, and what it gives back when it ends: the shot it
/// replaced, when that shot first went on air, and whether it was Auto's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Replaying {
    /// When it went on air, epoch milliseconds: the replay's own name,
    /// which an overlay reporting its end gives back.
    pub at_ms: i64,
    pub back: Shot,
    pub back_on_air_at_ms: Option<i64>,
    pub back_own: Option<Shot>,
    pub back_own_stakes: Option<Stakes>,
    /// What Undo put back before the replay, and does again once it is over.
    pub back_previous: Option<Shot>,
}

/// What a replay needs that the show does not hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReplayNeeds {
    /// Until when verdicts count as held, epoch milliseconds: when a post
    /// of the director's suggestions last found the contest's results held,
    /// or the first that found them open after that.
    pub results_held_at_ms: Option<i64>,
    /// The last post of the director's suggestions could not tell whether
    /// the results were held: no replay is offered until one can.
    pub results_unknown: bool,
    /// The relay records webcams now, and said so lately.
    pub webcams_recorded: bool,
    /// Team machines are asked for their clips now
    /// ([`crate::recording::asks_machines`]), and the relay that asks them
    /// was heard lately.
    pub clips_asked: bool,
    /// Since when the team's webcam has been up without a break, epoch
    /// milliseconds, while it is up.
    pub cam_up_since_ms: Option<i64>,
    /// Since when the team's machine has kept its webcam without a break,
    /// epoch milliseconds, while it does and the relay can ask it for a clip.
    pub kept_since_ms: Option<i64>,
    /// Whether the machine had the clip the relay asked it for; none until
    /// it answers.
    pub clip: Option<bool>,
    /// How far the relay's clock runs ahead of the server's, by its last
    /// report: where its recording holds a moment the server timed.
    pub relay_ahead_ms: Option<i64>,
}

/// Where a replay's footage comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Footage {
    /// The relay's own recording.
    Relay,
    /// The clip the team's machine sends the relay.
    Clip,
}

impl ReplayNeeds {
    /// Where the replay of the verdict at `verdict_at_ms` plays from: the
    /// relay's recording when the webcam was up at full rate since before
    /// the clip, else the machine's clip when it came or can still come.
    pub fn footage(&self, verdict_at_ms: i64) -> Result<Footage, Unoffered> {
        let from = verdict_at_ms - REPLAY_BEFORE_MS;
        if self.webcams_recorded && self.cam_up_since_ms.is_some_and(|up| up <= from) {
            return Ok(Footage::Relay);
        }
        let kept = self.kept_since_ms.is_some_and(|kept| kept <= from);
        match self.clip.filter(|_| self.clips_asked) {
            Some(true) => Ok(Footage::Clip),
            Some(false) => Err(Unoffered::ClipMissing),
            None if self.clips_asked && kept => Ok(Footage::Clip),
            None if self.webcams_recorded => Err(Unoffered::FeedDropped),
            None => Err(Unoffered::NotRecorded),
        }
    }
}

/// What the posts of the director's suggestions have found of a contest's
/// results: until when verdicts count as held, whether the last known
/// answer was `Held`, and whether the last post could not tell.
/// `suggestions::note_results` keeps the same in the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ResultsSeen {
    pub held_at_ms: Option<i64>,
    pub was_held: bool,
    pub unknown: bool,
}

impl ResultsSeen {
    /// What is known once a post at `now_ms` read `answer`. A known `Held`
    /// marks the verdicts before it as held, and so does the first `Open`
    /// after one: the hold ended somewhere between the two posts, so every
    /// verdict before the first post that knew the results open counts as
    /// held. An `Unknown` marks nothing by itself and keeps the last known
    /// answer; it stops replays only until an answer is known again.
    pub fn noted(self, answer: ResultsHeld, now_ms: i64) -> Self {
        match answer {
            ResultsHeld::Held => Self {
                held_at_ms: Some(now_ms),
                was_held: true,
                unknown: false,
            },
            ResultsHeld::Open => Self {
                held_at_ms: if self.was_held {
                    Some(now_ms)
                } else {
                    self.held_at_ms
                },
                was_held: false,
                unknown: false,
            },
            ResultsHeld::Unknown => Self {
                unknown: true,
                ..self
            },
        }
    }
}

/// A replay the console may take now.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "ReplayOffer"))]
pub struct Offer {
    pub team: i64,
    pub verdict_at_ms: i64,
    pub why: Why,
    /// How long until the replay's end is recorded: it may be taken before,
    /// and the overlay waits.
    pub ready_in_ms: i64,
    /// When the offer goes, epoch milliseconds.
    pub until_ms: i64,
}

/// The replay `show` offers at `now_ms`: its last high story on air, within
/// [`REPLAY_OFFER_MS`] of the verdict, when the last post knew whether the
/// results were held, that verdict was given after the results were last
/// held (a reaction never tells a held verdict, even once the results are
/// out), webcams are recorded, and the relay or the team's machine has the
/// webcam since [`REPLAY_BEFORE_MS`] before the verdict
/// ([`ReplayNeeds::footage`]).
pub fn replay_offer(show: &Show, now_ms: i64, needs: &ReplayNeeds) -> Result<Offer, Unoffered> {
    let aired = show.aired.as_ref().ok_or(Unoffered::NoStory)?;
    let verdict = aired.verdict_at_ms;
    if verdict > now_ms || now_ms - verdict > REPLAY_OFFER_MS {
        return Err(Unoffered::Expired);
    }
    if needs.results_unknown {
        return Err(Unoffered::ResultsUnknown);
    }
    if needs.results_held_at_ms.is_some_and(|held| held >= verdict) {
        return Err(Unoffered::ResultsHeld);
    }
    needs.footage(verdict)?;
    Ok(Offer {
        team: aired.team,
        verdict_at_ms: verdict,
        why: aired.why.clone(),
        ready_in_ms: (verdict + REPLAY_READY_MS - now_ms).max(0),
        until_ms: verdict + REPLAY_OFFER_MS,
    })
}

/// Why no replay is offered, for the console to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum Unoffered {
    /// No high story has gone on air yet.
    NoStory,
    /// The last one's verdict is over [`REPLAY_OFFER_MS`] old.
    Expired,
    /// Its verdict was given while the results were held.
    ResultsHeld,
    /// The last post could not tell whether the results are held.
    ResultsUnknown,
    /// The relay does not record webcams, or has not said so lately.
    NotRecorded,
    /// The team's webcam was not up through the clip.
    FeedDropped,
    /// The team's machine did not hold the clip.
    ClipMissing,
}

/// Whether `shot` replays what `offer` offers.
pub fn replays(shot: &Shot, offer: &Offer) -> bool {
    replayed(shot)
        .is_some_and(|(team, at)| i64::from(team) == offer.team && at == offer.verdict_at_ms)
}

/// What the clock did to a show on a read ([`settle`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Settled {
    /// Auto went unheard for [`UNHEARD_MS`] and turned off.
    pub lapsed: bool,
    /// A replay ran past its deadline ([`replay_deadline_ms`]) and ended.
    pub replay_ended: bool,
}

impl Settled {
    pub fn any(self) -> bool {
        self.lapsed || self.replay_ended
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
    /// Auto, on or off, and what it did last.
    #[serde(default)]
    pub auto: Auto,
    /// When program last changed, epoch milliseconds.
    #[serde(default)]
    pub on_air_at_ms: Option<i64>,
    /// When the director last moved by hand, epoch milliseconds.
    #[serde(default)]
    pub manual_at_ms: Option<i64>,
    /// The last high story that went on air, by Auto or by hand from the
    /// suggestions: what the console offers to replay.
    #[serde(default)]
    pub aired: Option<Aired>,
    /// The replay on air, while it is.
    #[serde(default)]
    pub replay: Option<Replaying>,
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
            aired: None,
            replay: None,
        }
    }
}

/// One of the director's moves, or Auto's.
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
    /// Turn Auto on.
    AutoOn,
    /// Turn Auto off.
    AutoOff,
    /// Pin the shot on air, or let Auto go on.
    AutoPause(bool),
    /// Auto cuts to `shot` for `why`, a story with `stakes` made by a
    /// verdict given at `verdict_at_ms`, if one made it. `screens` says
    /// whether a team's screen may go on air now; when not, a team shot
    /// plays its webcam.
    AutoCut {
        shot: Shot,
        why: Why,
        stakes: Stakes,
        verdict_at_ms: Option<i64>,
        screens: bool,
    },
    /// Auto goes back to the standings.
    AutoReturn,
    /// Auto turns the standings to `page`: no cut, the standings stay.
    AutoPage(u32),
    /// Take the danmaku off air, and out of preview.
    ChatOff,
    /// The replay that went on air at `at_ms` ended, played or, when
    /// `unavailable`, not: what it replaced goes back on air.
    ReplayEnd { at_ms: i64, unavailable: bool },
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
            Move::AutoOn => "auto-on",
            Move::AutoOff => "auto-off",
            Move::AutoPause(true) => "auto-pause",
            Move::AutoPause(false) => "auto-resume",
            Move::AutoCut { .. } => "auto-cut",
            Move::AutoReturn => "auto-return",
            Move::AutoPage(_) => "auto-page",
            Move::ChatOff => "chat-off",
            Move::ReplayEnd {
                unavailable: false, ..
            } => "replay-end",
            Move::ReplayEnd {
                unavailable: true, ..
            } => "replay-unavailable",
        }
    }

    /// Whether it sets a state outright, whatever the show was: holding the
    /// frame or stopping Auto means the same after a move the console has not
    /// read yet, and is most wanted just when Auto cuts. Any other move is
    /// made on the show the console read.
    fn sets_state(&self) -> bool {
        matches!(self, Move::Hold(_) | Move::AutoOff)
    }

    /// Whether Auto makes it, not a person.
    pub fn by_auto(&self) -> bool {
        matches!(
            self,
            Move::AutoCut { .. } | Move::AutoReturn | Move::AutoPage(_)
        )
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

/// The shot that shows danmaku `chat` over `show`: over the shot on air, or
/// while a replay is, over the one it gives back, since a replay airs only
/// as it is offered.
pub fn with_chat(show: &Show, chat: Value) -> Shot {
    let under = show
        .replay
        .as_ref()
        .map_or(&show.program, |replay| &replay.back);
    let mut shot = without_chat(under);
    shot.params.insert(crate::danmaku::CHAT.into(), chat);
    shot
}

/// Whether `shot` draws slate `id`.
pub fn shows_slate(shot: &Shot, id: i64) -> bool {
    shot.scene == SLATE && shot.params.get("slate").and_then(Value::as_i64) == Some(id)
}

/// The standings at `page` (0-based): the first page has no params.
pub fn standings(page: u32) -> Shot {
    let mut shot = Shot {
        scene: STANDINGS.into(),
        params: Map::new(),
    };
    if page > 0 {
        shot.params.insert(PAGE.into(), Value::from(page));
    }
    shot
}

/// `shot`, one of Auto's, with the notice the bar carries on `on_air`: every
/// scene Auto cuts between has the bar (`WITH_NOTICE` in the console's
/// `Composer.tsx`), and a notice stays until the director takes it off.
fn keeping_notice(mut shot: Shot, on_air: &Shot) -> Shot {
    if let Some(notice) = on_air.params.get(NOTICE) {
        shot.params.insert(NOTICE.into(), notice.clone());
    }
    shot
}

/// Whether two shots are one, a danmaku aired over either aside.
fn same_shot(one: &Shot, other: &Shot) -> bool {
    without_chat(one) == without_chat(other)
}

/// `show` as it stands at `now_ms`, with suggestions last posted at
/// `heard_at_ms`, and what the clock did to it: a replay on air past
/// its deadline ([`replay_deadline_ms`]) ends, as its overlay would have ended it, and Auto
/// turns off once no suggestions came for [`UNHEARD_MS`] since it turned on
/// (the shot on air stays). The time comes from the clock on every read, so
/// no timer is needed.
pub fn settle(show: &Show, now_ms: i64, heard_at_ms: Option<i64>) -> (Show, Settled) {
    let mut next = show.clone();
    let mut settled = Settled::default();
    if let Some(replay) = &show.replay
        && let verdict_at_ms = replayed(&show.program).map_or(0, |(_, verdict)| verdict)
        && now_ms > replay_deadline_ms(replay.at_ms, verdict_at_ms)
        && let Some(ended) = end_replay(show)
    {
        next = ended;
        settled.replay_ended = true;
    }
    if let Some(driver) = &next.auto.driver {
        let since = heard_at_ms.map_or(driver.on_at_ms, |at| at.max(driver.on_at_ms));
        if now_ms - since > UNHEARD_MS {
            next.auto = next
                .auto
                .off(OffReason::Lapsed, &driver.by.clone(), since + UNHEARD_MS);
            settled.lapsed = true;
        }
    }
    (next, settled)
}

/// `show` with its replay ended: what the replay replaced back on air as it
/// was, from when it first went on air and, while Auto is on, as Auto's
/// own if it was. None when no replay is on air.
fn end_replay(show: &Show) -> Option<Show> {
    let replay = show.replay.as_ref()?;
    if show.program.scene != REPLAY {
        return None;
    }
    let mut next = show.clone();
    next.program = replay.back.clone();
    next.previous = replay.back_previous.clone();
    next.on_air_at_ms = replay.back_on_air_at_ms;
    if next.auto.driver.is_some() {
        next.auto.own = replay.back_own.clone();
        next.auto.own_stakes = replay.back_own_stakes;
    }
    next.replay = None;
    Some(next)
}

/// Notes on `show` that the shot just taken at `now_ms` is `story`'s, a high
/// story made by a verdict, when it shows that story's team: what the
/// console then offers to replay.
pub fn note_aired(show: &mut Show, story: Option<(Why, i64)>, now_ms: i64) {
    let Some((why, verdict_at_ms)) = story else {
        return;
    };
    let Some(team) = why.team().map(i64::from) else {
        return;
    };
    if shot_team(&show.program) == Some(team) || show.program.scene == "first-solve" {
        show.aired = Some(Aired {
            team,
            verdict_at_ms,
            why,
            at_ms: now_ms,
        });
    }
}

/// The team a shot shows: a team shot's `team`, a number or its digits.
pub fn shot_team(shot: &Shot) -> Option<i64> {
    if shot.scene != "team" {
        return None;
    }
    match shot.params.get("team")? {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

/// Why Auto may not move now, if it may not: it is off, the shot is
/// pinned, the show is held, the director moved by hand in the last
/// [`MANUAL_QUIET_MS`], or the shot on air is not one Auto leaves.
pub fn auto_waits(show: &Show, now_ms: i64) -> Result<(), (Refusal, String)> {
    let auto = &show.auto;
    if auto.driver.is_none() {
        return Err((Refusal::AutoNotDriver, "Auto is off".into()));
    }
    let wait = |why: &str| Err((Refusal::AutoWaits, why.to_owned()));
    if auto.paused {
        return wait("The director pinned this shot");
    }
    if show.held {
        return wait("The show is held");
    }
    if show
        .manual_at_ms
        .is_some_and(|at| now_ms - at < MANUAL_QUIET_MS)
    {
        return wait("The director moved in the last 20 seconds");
    }
    if !AUTO_FROM.contains(&show.program.scene.as_str()) {
        return wait("The director put this shot on air: Auto leaves it");
    }
    Ok(())
}

/// `show` after `mv` by `by`, made at `now_ms` on the show read at
/// `expected`: a compare-and-set, so a move decided on an older show is
/// refused, unless it sets a state whatever the show was
/// ([`Move::sets_state`]).
pub fn apply(
    show: &Show,
    expected: i64,
    mv: Move,
    now_ms: i64,
    by: &str,
) -> Result<Show, (Refusal, String)> {
    if expected != show.version && !mv.sets_state() {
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
    // A move by hand keeps Auto quiet; whatever it put on air is no longer
    // Auto's own.
    // The shot the director works on: a replay on air is over it, and gives
    // it back.
    let under = show
        .replay
        .as_ref()
        .map_or(&show.program, |replay| &replay.back);
    let by_hand = |next: &mut Show| {
        next.manual_at_ms = Some(now_ms);
        next.on_air_at_ms = Some(now_ms);
        next.auto.own = None;
        next.auto.own_stakes = None;
        if let Some(team) = shot_team(&next.program) {
            next.auto.show_team(team, now_ms);
        }
    };
    match mv {
        Move::Preview(shot) => {
            next.preview = shot.checked()?;
            next.manual_at_ms = Some(now_ms);
        }
        Move::Take if same_shot(&show.preview, under) => {
            // The shot is on air already, or under the replay: taken again
            // (a second Space, a danmaku over it) it stays the shot it was,
            // Auto's if it was Auto's, still pinned if it was, and Undo
            // still puts back what was before it.
            next.program = show.preview.clone();
            next.preview = without_chat(&show.preview);
            next.manual_at_ms = Some(now_ms);
            if let Some(replay) = &show.replay {
                next.previous = replay.back_previous.clone();
                next.auto.own = replay.back_own.clone();
                next.auto.own_stakes = replay.back_own_stakes;
            }
            if next.auto.own.is_some() {
                next.auto.own = Some(next.program.clone());
            }
            // A danmaku counts its time on air from the take that airs it.
            let airs_chat = next.program.params.contains_key(crate::danmaku::CHAT);
            if show.replay.is_some() || airs_chat {
                next.on_air_at_ms = Some(now_ms);
            }
            if let Some(team) = shot_team(&next.program) {
                next.auto.show_team(team, now_ms);
            }
        }
        Move::Take => {
            // Undo never puts a replay back: over one, it puts back what the
            // replay replaced.
            next.previous = Some(under.clone());
            next.program = show.preview.clone();
            next.preview = without_chat(&show.preview);
            if next.program.scene == REPLAY {
                // A replay over a replay gives back what the first replaced.
                next.replay = Some(match &show.replay {
                    Some(earlier) => Replaying {
                        at_ms: now_ms,
                        ..earlier.clone()
                    },
                    None => Replaying {
                        at_ms: now_ms,
                        back: without_chat(&show.program),
                        back_on_air_at_ms: show.on_air_at_ms,
                        back_own: show.auto.own.clone(),
                        back_own_stakes: show.auto.own_stakes,
                        back_previous: show.previous.clone(),
                    },
                });
            } else {
                // The pin was of the shot that goes. A replay gives that
                // shot back, still pinned.
                next.auto.paused = false;
            }
            by_hand(&mut next);
        }
        Move::Undo => {
            let Some(previous) = show.previous.clone() else {
                return Err((
                    Refusal::NothingToUndo,
                    "Nothing has been taken to air yet".into(),
                ));
            };
            next.previous = match &show.replay {
                Some(replay) => replay.back_previous.clone(),
                None => Some(show.program.clone()),
            };
            next.program = without_chat(&previous);
            if !same_shot(&next.program, under) {
                next.auto.paused = false;
            }
            by_hand(&mut next);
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
        Move::AutoOn => {
            if show.auto.driver.is_none() {
                next.auto = Auto {
                    driver: Some(Driver {
                        by: by.to_owned(),
                        on_at_ms: now_ms,
                    }),
                    shown: show.auto.shown.clone(),
                    ..Auto::default()
                };
            }
        }
        // Off already, it keeps who turned it off, or why it stopped.
        Move::AutoOff if show.auto.driver.is_none() => {}
        Move::AutoOff => next.auto = show.auto.off(OffReason::TurnedOff, by, now_ms),
        Move::AutoPause(paused) => {
            if next.auto.driver.is_none() {
                return Err((Refusal::AutoNotDriver, "Auto is off".into()));
            }
            next.auto.paused = paused;
        }
        Move::AutoCut {
            mut shot,
            why,
            stakes,
            verdict_at_ms,
            screens,
        } => {
            auto_waits(show, now_ms)?;
            let why = checked_why(why)?;
            if shot.scene == "team" && !screens {
                shot.params.insert("view".into(), Value::from("cam"));
            }
            let shot = keeping_notice(shot.checked()?, &show.program);
            next.previous = Some(show.program.clone());
            next.program = shot.clone();
            next.on_air_at_ms = Some(now_ms);
            let auto = &mut next.auto;
            if let Some(team) = shot_team(&shot).or(why.team().map(i64::from)) {
                auto.show_team(team, now_ms);
            }
            auto.own = Some(shot);
            auto.own_stakes = Some(stakes);
            auto.last = Some(Note::Cut {
                why: why.clone(),
                at_ms: now_ms,
            });
            if stakes == Stakes::High {
                note_aired(&mut next, verdict_at_ms.map(|at| (why, at)), now_ms);
            }
        }
        Move::AutoReturn => {
            auto_waits(show, now_ms)?;
            if show.program.scene == STANDINGS {
                return Err((Refusal::AutoWaits, "The standings are on air".into()));
            }
            next.previous = Some(show.program.clone());
            next.program = keeping_notice(standings(0), &show.program);
            next.on_air_at_ms = Some(now_ms);
            next.auto.own = None;
            next.auto.own_stakes = None;
            next.auto.last = Some(Note::Return { at_ms: now_ms });
        }
        Move::AutoPage(page) => {
            auto_waits(show, now_ms)?;
            if show.program.scene != STANDINGS {
                return Err((Refusal::AutoWaits, "The standings are not on air".into()));
            }
            // A page is no cut: the standings stay on air as they are, and
            // Undo still puts back what was on air before them.
            next.program.params.remove(PAGE);
            if page > 0 {
                next.program.params.insert(PAGE.into(), Value::from(page));
            }
            next.auto.paged_at_ms = Some(now_ms);
        }
        Move::ChatOff => {
            next.program = without_chat(&show.program);
            next.preview = without_chat(&show.preview);
            next.auto.own = show.auto.own.as_ref().map(without_chat);
        }
        Move::ReplayEnd { at_ms, .. } => {
            let ended = show
                .replay
                .as_ref()
                .filter(|replay| replay.at_ms == at_ms)
                .and_then(|_| end_replay(show))
                .ok_or((Refusal::NoReplay, "That replay is not on air".to_owned()))?;
            next = Show {
                version: next.version,
                ..ended
            };
        }
    }
    // Whatever takes a replay off air ends it.
    if next.program.scene != REPLAY {
        next.replay = None;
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

    /// A show on `program` since time 0, with Auto on and nothing done by
    /// hand.
    fn auto_on(program: Shot) -> Show {
        let show = Show {
            program,
            on_air_at_ms: Some(0),
            ..Show::default()
        };
        apply(&show, 0, Move::AutoOn, 0, "dana").unwrap()
    }

    fn team(id: i64) -> Shot {
        Shot {
            scene: "team".into(),
            params: json!({ "team": id }).as_object().cloned().unwrap(),
        }
    }

    fn cut(show: &Show, to: i64, screens: bool, now: i64) -> Result<Show, Refusal> {
        apply(
            show,
            show.version,
            Move::AutoCut {
                shot: team(to),
                why: Why::FirstSolve {
                    team: i32::try_from(to).unwrap(),
                    problem: "C".into(),
                },
                stakes: Stakes::High,
                verdict_at_ms: None,
                screens,
            },
            now,
            "dana",
        )
        .map_err(|(code, _)| code)
    }

    #[test]
    fn an_auto_cut_takes_straight_to_program_and_leaves_preview_alone() {
        let mut show = auto_on(shot("board"));
        show.preview = shot("stats");
        let show = cut(&show, 7, true, 15_000).unwrap();
        assert_eq!(show.program, team(7));
        assert_eq!(show.preview, shot("stats"));
        assert_eq!(show.previous, Some(shot("board")));
        assert_eq!(show.auto.own, Some(team(7)));
        assert_eq!(show.auto.own_stakes, Some(Stakes::High));
        assert_eq!(show.auto.shown_at(7), Some(15_000));
        assert!(matches!(
            show.auto.last,
            Some(Note::Cut { at_ms: 15_000, .. })
        ));
    }

    #[test]
    fn while_screens_may_not_go_on_air_an_auto_cut_plays_the_webcam() {
        let show = auto_on(shot("board"));
        let held = cut(&show, 7, false, 15_000).unwrap();
        assert_eq!(held.program.params.get("view"), Some(&json!("cam")));
        let open = cut(&show, 7, true, 15_000).unwrap();
        assert_eq!(open.program.params.get("view"), None);
    }

    #[test]
    fn auto_moves_only_while_on_unpinned_unheld_and_quiet_on_a_shot_it_may_leave() {
        let show = auto_on(shot("board"));
        let off = apply(&show, show.version, Move::AutoOff, 1, "lee").unwrap();
        assert_eq!(cut(&off, 7, true, 30_000), Err(Refusal::AutoNotDriver));
        assert_eq!(
            off.auto.last,
            Some(Note::Off {
                reason: OffReason::TurnedOff,
                by: "lee".into(),
                at_ms: 1
            })
        );
        let pinned = apply(&show, show.version, Move::AutoPause(true), 1, "lee").unwrap();
        assert_eq!(cut(&pinned, 7, true, 30_000), Err(Refusal::AutoWaits));
        let mut held = show.clone();
        held.held = true;
        assert_eq!(cut(&held, 7, true, 30_000), Err(Refusal::AutoWaits));
        let readied = apply(
            &show,
            show.version,
            Move::Preview(shot("stats")),
            10_000,
            "lee",
        )
        .unwrap();
        assert_eq!(cut(&readied, 7, true, 29_999), Err(Refusal::AutoWaits));
        assert!(cut(&readied, 7, true, 30_000).is_ok());
        for scene in ["slate", "ceremony", "split", "blank"] {
            assert_eq!(
                cut(&auto_on(shot(scene)), 7, true, 60_000),
                Err(Refusal::AutoWaits),
                "{scene}"
            );
        }
        for scene in ["board", "team", "first-solve"] {
            assert!(
                cut(&auto_on(shot(scene)), 7, true, 60_000).is_ok(),
                "{scene}"
            );
        }
    }

    #[test]
    fn a_take_or_undo_by_hand_keeps_auto_on_and_quiet() {
        let show = cut(&auto_on(shot("board")), 7, true, 15_000).unwrap();
        let mut ready = show.clone();
        ready.preview = team(3);
        let taken = apply(&ready, ready.version, Move::Take, 20_000, "lee").unwrap();
        assert!(taken.auto.driver.is_some());
        assert_eq!(taken.auto.own, None);
        assert_eq!(taken.manual_at_ms, Some(20_000));
        assert_eq!(taken.auto.shown_at(3), Some(20_000));
        let undone = apply(&show, show.version, Move::Undo, 20_000, "lee").unwrap();
        assert_eq!(undone.program, shot("board"));
        assert!(undone.auto.driver.is_some());
        assert_eq!(cut(&undone, 8, true, 39_999), Err(Refusal::AutoWaits));
    }

    #[test]
    fn back_is_always_the_standings_and_a_page_is_no_cut() {
        let mut show = auto_on(shot("board"));
        show.program = standings(2);
        let show = cut(&show, 7, true, 15_000).unwrap();
        let back = apply(&show, show.version, Move::AutoReturn, 80_000, "dana").unwrap();
        assert_eq!(back.program, standings(0));
        assert_eq!(back.previous, Some(team(7)));
        assert_eq!(back.on_air_at_ms, Some(80_000));
        assert_eq!(back.auto.last, Some(Note::Return { at_ms: 80_000 }));
        let again = apply(&back, back.version, Move::AutoReturn, 90_000, "dana");
        assert_eq!(again.unwrap_err().0, Refusal::AutoWaits);
        let paged = apply(&back, back.version, Move::AutoPage(1), 140_000, "dana").unwrap();
        assert_eq!(paged.program, standings(1));
        assert_eq!(paged.previous, Some(team(7)));
        assert_eq!(paged.on_air_at_ms, Some(80_000));
        assert_eq!(paged.auto.paged_at_ms, Some(140_000));
        assert_eq!(Move::AutoPage(1).action(), "auto-page");
        assert_eq!(Move::AutoReturn.action(), "auto-return");
    }

    #[test]
    fn a_show_stored_while_a_console_drove_auto_still_reads() {
        let show: Show = serde_json::from_value(json!({
            "version": 3, "program": { "scene": "board", "params": {} },
            "preview": { "scene": "board", "params": {} }, "previous": null,
            "held": false, "pinned_run": null,
            "auto": { "driver": { "console": "a", "by": "dana", "beat_at_ms": 5 },
                      "returns_to": null, "own": null, "recent": [], "last": null },
        }))
        .unwrap();
        assert_eq!(
            show.auto.driver,
            Some(Driver {
                by: "dana".into(),
                on_at_ms: 5
            })
        );
    }

    #[test]
    fn turning_auto_off_or_on_again_keeps_the_teams_it_showed() {
        let show = cut(&auto_on(shot("board")), 7, true, 15_000).unwrap();
        let off = apply(&show, show.version, Move::AutoOff, 20_000, "lee").unwrap();
        assert_eq!(off.auto.shown_at(7), Some(15_000));
        let on = apply(&off, off.version, Move::AutoOn, 21_000, "lee").unwrap();
        assert_eq!(on.auto.shown_at(7), Some(15_000));
        assert_eq!(on.auto.driver.as_ref().map(|d| d.on_at_ms), Some(21_000));
        assert_eq!(on.auto.last, None, "it is on, so no word of why it was off");
    }

    #[test]
    fn a_shot_taken_again_or_under_a_danmaku_keeps_its_undo_and_stays_autos() {
        let mut show = cut(&auto_on(shot("board")), 7, true, 15_000).unwrap();
        show.auto.paused = true;
        show.preview = team(7);
        let again = apply(&show, show.version, Move::Take, 20_000, "lee").unwrap();
        assert_eq!(again.program, team(7));
        assert_eq!(again.previous, Some(shot("board")));
        assert_eq!(again.on_air_at_ms, Some(15_000));
        assert_eq!(again.auto.own, Some(team(7)));
        assert_eq!(again.auto.own_stakes, Some(Stakes::High));
        assert!(again.auto.paused);
        assert_eq!(again.manual_at_ms, Some(20_000));
        // A danmaku over it is timed from its own take.
        show.preview = with_chat(&show, json!({"name": "Ada", "text": "AC!"}));
        let aired = apply(&show, show.version, Move::Take, 21_000, "lee").unwrap();
        assert_eq!(aired.program, show.preview);
        assert_eq!(aired.previous, Some(shot("board")));
        assert_eq!(aired.on_air_at_ms, Some(21_000));
        assert_eq!(aired.auto.own, Some(aired.program.clone()));
        let off = apply(&aired, aired.version, Move::ChatOff, 25_000, "lee").unwrap();
        assert_eq!(off.auto.own, Some(off.program.clone()));
        // Undone, the board is another shot: the pin was of the team's.
        let undone = apply(&aired, aired.version, Move::Undo, 22_000, "lee").unwrap();
        assert_eq!(undone.program, shot("board"));
        assert!(!undone.auto.paused);
    }

    #[test]
    fn what_a_replay_is_over_taken_again_ends_it_and_keeps_its_undo() {
        let mut replaying = take_replay(&on_a_high_story(), 20_000);
        replaying.preview = with_chat(&replaying, json!({"name": "Ada", "text": "AC!"}));
        let aired = apply(&replaying, replaying.version, Move::Take, 22_000, "lee").unwrap();
        assert_eq!(aired.program, replaying.preview);
        assert_eq!(aired.replay, None);
        assert_eq!(aired.previous, Some(shot("board")));
        assert_eq!(aired.on_air_at_ms, Some(22_000));
        assert_eq!(aired.auto.own, Some(aired.program.clone()));
        assert_eq!(aired.auto.own_stakes, Some(Stakes::High));
    }

    #[test]
    fn a_pin_goes_with_its_shot_and_outlasts_a_replay_over_it() {
        let show = on_a_high_story();
        let pinned = apply(&show, show.version, Move::AutoPause(true), 16_000, "lee").unwrap();
        let replaying = take_replay(&pinned, 20_000);
        assert!(replaying.auto.paused);
        let undone = apply(&replaying, replaying.version, Move::Undo, 21_000, "lee").unwrap();
        assert!(undone.auto.paused, "undone back to the pinned shot");
        let ended = end(&replaying, 20_000, 30_000).unwrap();
        assert!(ended.auto.paused);
        let readied = Show {
            preview: shot("board"),
            ..ended
        };
        let taken = apply(&readied, readied.version, Move::Take, 31_000, "lee").unwrap();
        assert!(!taken.auto.paused);
    }

    #[test]
    fn a_hold_and_auto_off_are_made_whatever_move_came_first() {
        let read = auto_on(shot("board"));
        let show = cut(&read, 7, true, 15_000).unwrap();
        let held = apply(&show, read.version, Move::Hold(true), 15_100, "lee").unwrap();
        assert!(held.held && held.program == team(7));
        assert_eq!(held.version, show.version + 1);
        let off = apply(&show, read.version, Move::AutoOff, 15_100, "lee").unwrap();
        assert_eq!(off.auto.driver, None);
        assert_eq!(off.program, team(7));
        // Turned off again by a console that had not heard, it says who did.
        let twice = apply(&off, read.version, Move::AutoOff, 15_200, "sam").unwrap();
        assert_eq!(twice.auto.last, off.auto.last);
        let (code, _) = apply(&show, read.version, Move::Undo, 15_100, "lee").unwrap_err();
        assert_eq!(code, Refusal::ShowChanged);
    }

    #[test]
    fn auto_keeps_the_bars_notice_as_it_cuts_pages_and_goes_back() {
        let mut board = shot("board");
        board.params.insert(NOTICE.into(), json!("Lunch at noon"));
        let show = auto_on(board.clone());
        let paged = apply(&show, show.version, Move::AutoPage(2), 60_000, "dana").unwrap();
        assert_eq!(
            Value::Object(paged.program.params.clone()),
            json!({ "notice": "Lunch at noon", "page": 2 })
        );
        let first = apply(&paged, paged.version, Move::AutoPage(0), 120_000, "dana").unwrap();
        assert_eq!(first.program, board);
        let on_team = cut(&paged, 7, true, 121_000).unwrap();
        assert_eq!(
            on_team.program.params.get(NOTICE),
            Some(&json!("Lunch at noon"))
        );
        assert_eq!(on_team.auto.own, Some(on_team.program.clone()));
        let back = apply(&on_team, on_team.version, Move::AutoReturn, 190_000, "dana").unwrap();
        assert_eq!(back.program, board);
    }

    #[test]
    fn a_replay_taken_before_it_is_recorded_plays_whole() {
        // The verdict at 10 s is recorded by 18 s; taken at 15 s, the clip
        // starts at 18 s at the earliest and runs ten seconds.
        let replaying = take_replay(&on_a_high_story(), 15_000);
        assert!(
            !settle(&replaying, 18_000 + 10_000 + REPLAY_SLACK_MS, Some(20_000))
                .1
                .any()
        );
        assert!(
            settle(&replaying, 18_001 + 10_000 + REPLAY_SLACK_MS, Some(20_000))
                .1
                .replay_ended
        );
    }

    /// Auto on a high story of team 7, a first solve whose verdict came at
    /// 10 s, cut to at 15 s.
    fn on_a_high_story() -> Show {
        let show = auto_on(shot("board"));
        apply(
            &show,
            show.version,
            Move::AutoCut {
                shot: team(7),
                why: Why::FirstSolve {
                    team: 7,
                    problem: "C".into(),
                },
                stakes: Stakes::High,
                verdict_at_ms: Some(10_000),
                screens: true,
            },
            15_000,
            "dana",
        )
        .unwrap()
    }

    fn take_replay(show: &Show, now: i64) -> Show {
        let aired = show.aired.as_ref().unwrap();
        let readied = apply(
            show,
            show.version,
            Move::Preview(aired.replay()),
            now,
            "lee",
        )
        .unwrap();
        apply(&readied, readied.version, Move::Take, now, "lee").unwrap()
    }

    fn end(show: &Show, at_ms: i64, now: i64) -> Result<Show, Refusal> {
        let mv = Move::ReplayEnd {
            at_ms,
            unavailable: false,
        };
        apply(show, show.version, mv, now, "overlay").map_err(|(code, _)| code)
    }

    #[test]
    fn a_high_story_made_by_a_verdict_is_noted_as_aired_and_others_are_not() {
        let show = on_a_high_story();
        assert_eq!(
            show.aired,
            Some(Aired {
                team: 7,
                verdict_at_ms: 10_000,
                why: Why::FirstSolve {
                    team: 7,
                    problem: "C".into()
                },
                at_ms: 15_000,
            })
        );
        let replay = show.aired.as_ref().unwrap().replay();
        assert_eq!(replay.scene, REPLAY);
        assert_eq!(
            Value::Object(replay.params),
            json!({ "team": 7, "verdict_at_ms": 10_000 })
        );
        // No verdict time, or no high story: nothing to replay.
        assert_eq!(
            cut(&auto_on(shot("board")), 7, true, 15_000).unwrap().aired,
            None
        );
        // By hand, a story is noted only when the shot shows its team.
        let mut hand = Show {
            program: team(8),
            ..Show::default()
        };
        let why = Why::NewLeader { team: 7 };
        note_aired(&mut hand, Some((why.clone(), 1_000)), 2_000);
        assert_eq!(hand.aired, None);
        hand.program = team(7);
        note_aired(&mut hand, Some((why, 1_000)), 2_000);
        assert_eq!(hand.aired.map(|a| (a.team, a.at_ms)), Some((7, 2_000)));
    }

    #[test]
    fn a_replay_ends_back_on_what_it_replaced_as_it_was() {
        let show = on_a_high_story();
        let replaying = take_replay(&show, 20_000);
        assert_eq!(replaying.program.scene, REPLAY);
        assert_eq!(replaying.auto.own, None, "a replay is a move by hand");
        assert_eq!(replaying.manual_at_ms, Some(20_000));
        assert_eq!(
            replaying.replay,
            Some(Replaying {
                at_ms: 20_000,
                back: team(7),
                back_on_air_at_ms: Some(15_000),
                back_own: Some(team(7)),
                back_own_stakes: Some(Stakes::High),
                back_previous: Some(shot("board")),
            })
        );
        // The first overlay's end puts the story back, as Auto's own, on
        // air since it first went up; the quiet still runs from the take.
        let ended = end(&replaying, 20_000, 30_000).unwrap();
        assert_eq!(ended.program, team(7));
        assert_eq!(ended.on_air_at_ms, Some(15_000));
        assert_eq!(ended.auto.own, Some(team(7)));
        assert_eq!(ended.auto.own_stakes, Some(Stakes::High));
        assert_eq!(ended.manual_at_ms, Some(20_000));
        assert_eq!(ended.replay, None);
        assert_eq!(ended.version, replaying.version + 1);
        // The backup's end of the same replay finds it over.
        assert_eq!(end(&ended, 20_000, 30_100), Err(Refusal::NoReplay));
        // An end of another replay changes nothing.
        assert_eq!(end(&replaying, 19_000, 30_000), Err(Refusal::NoReplay));
        // A preview in between does not stop the overlay ending it.
        let previewed = apply(
            &replaying,
            replaying.version,
            Move::Preview(shot("stats")),
            25_000,
            "lee",
        )
        .unwrap();
        assert_eq!(end(&previewed, 20_000, 30_000).unwrap().program, team(7));
    }

    #[test]
    fn a_replay_no_overlay_ends_is_ended_by_the_clock() {
        let replaying = take_replay(&on_a_high_story(), 20_000);
        let (same, settled) = settle(&replaying, replay_deadline_ms(20_000, 10_000), Some(20_000));
        assert_eq!(settled, Settled::default());
        assert_eq!(same, replaying);
        let (ended, settled) = settle(&replaying, replay_deadline_ms(20_001, 10_000), Some(20_000));
        assert!(settled.replay_ended && !settled.lapsed);
        assert_eq!(ended.program, team(7));
        assert_eq!(ended.on_air_at_ms, Some(15_000));
        assert_eq!(ended.replay, None);
        // Auto that went unheard meanwhile turns off too, and keeps no shot.
        let (ended, settled) = settle(&replaying, 200_000, Some(20_000));
        assert!(settled.replay_ended && settled.lapsed);
        assert_eq!(ended.program, team(7));
        assert_eq!(ended.auto.driver, None);
        assert_eq!(ended.auto.own, None);
    }

    #[test]
    fn undo_or_another_take_during_a_replay_ends_it_and_a_hold_does_not() {
        let replaying = take_replay(&on_a_high_story(), 20_000);
        let undone = apply(&replaying, replaying.version, Move::Undo, 22_000, "lee").unwrap();
        assert_eq!(undone.program, team(7));
        assert_eq!(undone.replay, None);
        assert_eq!(undone.on_air_at_ms, Some(22_000));
        let readied = apply(
            &replaying,
            replaying.version,
            Move::Preview(shot("stats")),
            21_000,
            "lee",
        )
        .unwrap();
        let taken = apply(&readied, readied.version, Move::Take, 22_000, "lee").unwrap();
        assert_eq!(taken.program, shot("stats"));
        assert_eq!(taken.replay, None);
        assert_eq!(end(&taken, 20_000, 30_000), Err(Refusal::NoReplay));
        assert_eq!(end(&undone, 20_000, 30_000), Err(Refusal::NoReplay));
        // Holding the frame leaves the replay to end as it would, back on
        // what it replaced, still held.
        let held = apply(
            &replaying,
            replaying.version,
            Move::Hold(true),
            21_000,
            "lee",
        )
        .unwrap();
        assert_eq!(held.replay, replaying.replay);
        let ended = end(&held, 20_000, 30_000).unwrap();
        assert_eq!(
            (ended.program, ended.held, ended.replay),
            (team(7), true, None)
        );
        let (ended, settled) = settle(&held, replay_deadline_ms(20_001, 10_000), Some(20_000));
        assert!(settled.replay_ended);
        assert_eq!(ended.program, team(7));
    }

    #[test]
    fn a_replay_over_a_replay_gives_back_what_the_first_replaced() {
        let first = take_replay(&on_a_high_story(), 20_000);
        let again = apply(&first, first.version, Move::Take, 25_000, "lee").unwrap();
        let replay = again.replay.clone().unwrap();
        assert_eq!((replay.at_ms, replay.back), (25_000, team(7)));
        assert_eq!(again.previous, Some(team(7)));
        assert_eq!(end(&again, 25_000, 35_000).unwrap().program, team(7));
    }

    /// Every show reachable from a replay by takes, undos and the replay's
    /// end keeps to the rules: a replay on air can always be ended, and Undo
    /// never puts one back.
    #[test]
    fn no_undo_puts_a_replay_back_on_air() {
        let moves = ["take-stats", "take-replay", "undo", "end"];
        let mut shows = vec![take_replay(&on_a_high_story(), 20_000)];
        for step in 0..4 {
            let now = 21_000 + step;
            let mut reached = Vec::new();
            for show in &shows {
                for name in moves {
                    let next = match name {
                        "take-stats" => {
                            let readied = Show {
                                preview: shot("stats"),
                                ..show.clone()
                            };
                            apply(&readied, readied.version, Move::Take, now, "lee").ok()
                        }
                        "take-replay" => Some(take_replay(show, now)),
                        "undo" => apply(show, show.version, Move::Undo, now, "lee").ok(),
                        _ => show
                            .replay
                            .as_ref()
                            .and_then(|replay| end(show, replay.at_ms, now).ok()),
                    };
                    let Some(next) = next else { continue };
                    assert_eq!(
                        next.program.scene == REPLAY,
                        next.replay.is_some(),
                        "after {name}: a replay on air is one that ends"
                    );
                    assert_ne!(
                        next.previous.as_ref().map(|shot| shot.scene.as_str()),
                        Some(REPLAY),
                        "after {name}: Undo would air a replay"
                    );
                    reached.push(next);
                }
            }
            shows = reached;
        }
    }

    #[test]
    fn a_replay_that_ended_leaves_undo_what_it_was_before() {
        let show = on_a_high_story();
        let undo = |show: &Show| {
            let undone = apply(show, show.version, Move::Undo, 40_000, "lee").unwrap();
            (undone.program, undone.previous)
        };
        let replaying = take_replay(&show, 20_000);
        let ended = end(&replaying, 20_000, 30_000).unwrap();
        assert_eq!(ended.previous, show.previous);
        assert_eq!(undo(&ended).0, shot("board"));
        let (settled, _) = settle(&replaying, replay_deadline_ms(20_001, 10_000), Some(20_000));
        assert_eq!(undo(&settled).0, shot("board"));
        // Undone while it plays, or replayed again, it leaves the same.
        assert_eq!(undo(&replaying), (team(7), Some(shot("board"))));
        let again = apply(&replaying, replaying.version, Move::Take, 25_000, "lee").unwrap();
        assert_eq!(
            end(&again, 25_000, 35_000).unwrap().previous,
            Some(shot("board"))
        );
        // Another shot taken over it: Undo puts back what it replaced.
        let readied = Show {
            preview: shot("stats"),
            ..replaying
        };
        let taken = apply(&readied, readied.version, Move::Take, 22_000, "lee").unwrap();
        assert_eq!(undo(&taken), (team(7), Some(shot("stats"))));
    }

    #[test]
    fn a_danmaku_does_not_come_back_after_a_replay() {
        let mut show = on_a_high_story();
        show.program.params.insert(
            crate::danmaku::CHAT.into(),
            json!({"name": "Ada", "text": "AC!"}),
        );
        let ended = end(&take_replay(&show, 20_000), 20_000, 30_000).unwrap();
        assert_eq!(ended.program, team(7));
    }

    #[test]
    fn a_danmaku_goes_over_what_stays_on_air_once_a_replay_ends() {
        let chat = json!({"name": "Ada", "text": "AC!"});
        let mut on_team = team(7);
        on_team
            .params
            .insert(crate::danmaku::CHAT.into(), chat.clone());
        let show = on_a_high_story();
        assert_eq!(with_chat(&show, chat.clone()), on_team);
        assert_eq!(with_chat(&take_replay(&show, 20_000), chat), on_team);
    }

    #[test]
    fn a_replay_is_offered_for_two_minutes_only_when_it_can_play() {
        let show = on_a_high_story();
        let needs = ReplayNeeds {
            results_held_at_ms: Some(5_000),
            results_unknown: false,
            webcams_recorded: true,
            clips_asked: true,
            cam_up_since_ms: Some(1_000),
            ..ReplayNeeds::default()
        };
        let offer = replay_offer(&show, 15_000, &needs).unwrap();
        assert_eq!((offer.team, offer.verdict_at_ms), (7, 10_000));
        assert_eq!(offer.ready_in_ms, 10_000 + REPLAY_READY_MS - 15_000);
        assert_eq!(offer.until_ms, 10_000 + REPLAY_OFFER_MS);
        assert!(replays(&show.aired.as_ref().unwrap().replay(), &offer));
        assert!(!replays(&team(7), &offer));
        let ready = replay_offer(&show, 30_000, &needs).unwrap();
        assert_eq!(ready.ready_in_ms, 0);
        // Two minutes after the verdict, it is gone.
        assert!(replay_offer(&show, 10_000 + REPLAY_OFFER_MS, &needs).is_ok());
        assert_eq!(
            replay_offer(&show, 10_001 + REPLAY_OFFER_MS, &needs),
            Err(Unoffered::Expired)
        );
        // A verdict given while the results were held, even once they are
        // out; no recording; a webcam that came up too late or is down.
        for (needs, why) in [
            (
                ReplayNeeds {
                    results_held_at_ms: Some(10_000),
                    ..needs
                },
                Unoffered::ResultsHeld,
            ),
            (
                ReplayNeeds {
                    results_unknown: true,
                    ..needs
                },
                Unoffered::ResultsUnknown,
            ),
            (
                ReplayNeeds {
                    webcams_recorded: false,
                    clips_asked: false,
                    ..needs
                },
                Unoffered::NotRecorded,
            ),
            (
                ReplayNeeds {
                    cam_up_since_ms: Some(10_000 - REPLAY_BEFORE_MS + 1),
                    ..needs
                },
                Unoffered::FeedDropped,
            ),
            (
                ReplayNeeds {
                    cam_up_since_ms: None,
                    ..needs
                },
                Unoffered::FeedDropped,
            ),
        ] {
            assert_eq!(replay_offer(&show, 15_000, &needs), Err(why), "{needs:?}");
        }
        // A webcam the relay did not hear plays from the machine's clip: one
        // that came, or one it can still send. A clip it did not have, or
        // footage it began to keep too late, is no replay.
        let cold = ReplayNeeds {
            cam_up_since_ms: None,
            ..needs
        };
        let from = 10_000 - REPLAY_BEFORE_MS;
        for (clip, kept_since_ms, plays) in [
            (Some(true), None, Ok(Footage::Clip)),
            (None, Some(from), Ok(Footage::Clip)),
            (None, Some(from + 1), Err(Unoffered::FeedDropped)),
            (Some(false), Some(from), Err(Unoffered::ClipMissing)),
        ] {
            let needs = ReplayNeeds {
                clip,
                kept_since_ms,
                ..cold
            };
            assert_eq!(needs.footage(10_000), plays, "{needs:?}");
            let offered = replay_offer(&show, 15_000, &needs);
            assert_eq!(offered.err(), plays.err(), "{needs:?}");
        }
        assert_eq!(needs.footage(10_000), Ok(Footage::Relay));
        // A relay that records nothing, its disk full, still plays a clip a
        // machine sends it, whatever the relay hears of the webcam.
        for (kept_since_ms, plays) in [
            (Some(from), Ok(Footage::Clip)),
            (None, Err(Unoffered::NotRecorded)),
        ] {
            let needs = ReplayNeeds {
                webcams_recorded: false,
                kept_since_ms,
                ..needs
            };
            assert_eq!(needs.footage(10_000), plays, "{needs:?}");
        }
        // Results never held, a webcam up since just in time: offered.
        let needs = ReplayNeeds {
            results_held_at_ms: None,
            cam_up_since_ms: Some(10_000 - REPLAY_BEFORE_MS),
            ..needs
        };
        assert!(replay_offer(&show, 15_000, &needs).is_ok());
        // Nothing aired, nothing offered.
        assert_eq!(
            replay_offer(&auto_on(shot("board")), 15_000, &needs),
            Err(Unoffered::NoStory)
        );
    }

    /// The replay offer of the story aired at 10 s, read at 15 s, once
    /// posts read `answers` at the given times.
    fn offer_after(answers: &[(i64, ResultsHeld)]) -> Result<Offer, Unoffered> {
        let seen = answers
            .iter()
            .fold(ResultsSeen::default(), |seen, &(at, answer)| {
                seen.noted(answer, at)
            });
        let needs = ReplayNeeds {
            results_held_at_ms: seen.held_at_ms,
            results_unknown: seen.unknown,
            webcams_recorded: true,
            clips_asked: true,
            cam_up_since_ms: Some(1_000),
            ..ReplayNeeds::default()
        };
        replay_offer(&on_a_high_story(), 15_000, &needs)
    }

    #[test]
    fn an_unknown_answer_between_two_opens_stops_replays_only_while_it_lasts() {
        let open = ResultsHeld::Open;
        let unknown = ResultsHeld::Unknown;
        assert!(offer_after(&[(9_000, open)]).is_ok());
        // While the hold cannot be told, nothing is offered.
        assert_eq!(
            offer_after(&[(9_000, open), (12_000, unknown)]),
            Err(Unoffered::ResultsUnknown)
        );
        // Once it is known open again, the verdict is not taken for held:
        // the unknown answer marked nothing.
        let answers = [(9_000, open), (12_000, unknown), (14_000, open)];
        let seen = answers
            .iter()
            .fold(ResultsSeen::default(), |seen, &(at, answer)| {
                seen.noted(answer, at)
            });
        assert_eq!(seen, ResultsSeen::default());
        assert!(offer_after(&answers).is_ok());
    }

    #[test]
    fn an_unknown_answer_then_held_stops_replays_of_verdicts_before_the_hold() {
        let unknown = ResultsHeld::Unknown;
        let held = ResultsHeld::Held;
        let open = ResultsHeld::Open;
        assert_eq!(
            offer_after(&[(9_000, open), (11_000, unknown)]),
            Err(Unoffered::ResultsUnknown)
        );
        // Held is known after the verdict: it is held for good.
        assert_eq!(
            offer_after(&[(9_000, open), (11_000, unknown), (12_000, held)]),
            Err(Unoffered::ResultsHeld)
        );
        assert_eq!(
            offer_after(&[
                (9_000, open),
                (11_000, unknown),
                (12_000, held),
                (14_000, open)
            ]),
            Err(Unoffered::ResultsHeld)
        );
        assert_eq!(
            ResultsSeen::default()
                .noted(unknown, 9_000)
                .noted(held, 12_000),
            ResultsSeen {
                held_at_ms: Some(12_000),
                was_held: true,
                unknown: false,
            }
        );
    }

    #[test]
    fn verdicts_until_the_first_post_that_knows_the_results_open_count_as_held() {
        let unknown = ResultsHeld::Unknown;
        let held = ResultsHeld::Held;
        let open = ResultsHeld::Open;
        // Held at 9 s, the verdict at 10 s while still held, the hold ends,
        // and the next post reads Open at 11 s: held.
        assert_eq!(
            offer_after(&[(9_000, held), (11_000, open)]),
            Err(Unoffered::ResultsHeld)
        );
        // An unknown stretch in between, the verdict inside it: held too,
        // however long the stretch.
        assert_eq!(
            offer_after(&[(8_000, held), (9_000, unknown), (14_000, open)]),
            Err(Unoffered::ResultsHeld)
        );
        // Only the first Open after a Held stamps: a later one moves
        // nothing, and Open, Unknown, Open marks nothing at all.
        let seen = ResultsSeen::default()
            .noted(held, 1_000)
            .noted(open, 2_000)
            .noted(unknown, 3_000)
            .noted(open, 4_000);
        assert_eq!(seen.held_at_ms, Some(2_000));
        assert!(
            offer_after(&[
                (1_000, held),
                (2_000, open),
                (9_000, unknown),
                (14_000, open)
            ])
            .is_ok()
        );
        assert!(offer_after(&[(9_000, open), (12_000, unknown), (14_000, open)]).is_ok());
    }
}
