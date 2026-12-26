//! What the routes answer with and the bodies they read, where a module's
//! own type is not the answer. The frontend's `contract.gen.ts` is written
//! from these and the module types they name.

use serde::{Deserialize, Serialize};

use broccoli_server_sdk::types::{BroadcastScope, ResultsHeld};

use crate::capture::{CaptureView, SeatsApplied};
use crate::feeds::FeedsView;
use crate::kit::Kit;
use crate::recording::ExportedPlayback;
use crate::show::{Aired, Driver, Note, Offer, Shot, Unoffered};
use crate::slate::Slate;
use crate::slates;
use crate::store::{ExportedMove, LogEntry, Stored};
use crate::suggestions::LoggedSuggestion;
use crate::venue::{Item, Plan};
use crate::venues::{Report, Screen};
use crate::warm::{self, NextFeeds, WarmTeam};

/// The answer of a route with nothing to say but that it was done.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Done {}

/// The show, as its reader is served it: whole for staff, and for a key only
/// what its page draws. What the director readies, and what undo would put
/// back, go to staff and the desk alone; an overlay reads which feeds are
/// likely to go on air next, and nothing else of it.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "Show"))]
pub struct ShowView {
    /// Grows with every move; a move names the version it was made on.
    pub version: i64,
    pub program: Shot,
    /// What the director has ready to take. Staff and the desk only.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub preview: Option<Shot>,
    /// The feeds likely to go on air next, or null. An overlay only.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub next: Option<Option<NextFeeds>>,
    /// What undo puts back on air, or null. Staff and the desk only.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub previous: Option<Option<Shot>>,
    pub held: bool,
    /// The run the director keeps on the ticker, past its time.
    pub pinned_run: Option<i64>,
    /// Epoch milliseconds program last changed.
    pub on_air_at_ms: Option<i64>,
    /// Epoch milliseconds the director last moved by hand.
    pub manual_at_ms: Option<i64>,
    /// The last high story that went on air: what a replay replays.
    pub aired: Option<Aired>,
    /// The replay on air, while it is.
    pub replay: Option<ReplayOnAir>,
    /// Epoch milliseconds of the last move; null before the first.
    pub changed_at_ms: Option<i64>,
    /// Who made the last move: `auto:` and who turned Auto on for one of
    /// Auto's. Staff only.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub changed_by: Option<String>,
    /// Auto as it stands. Staff only: who turned it on is the desk's.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub auto: Option<AutoView>,
    /// The replay the console may take now. Staff only.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub replay_offer: Option<Offer>,
    /// Why no replay is offered, when none is. Staff only.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub replay_unoffered: Option<Unoffered>,
}

/// Auto, without what only the server's next cut needs.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "Auto"))]
pub struct AutoView {
    /// Who turned it on, and when; null while it is off.
    pub driver: Option<Driver>,
    /// The director pinned the shot on air.
    pub paused: bool,
    /// The shot it put on air, while that is on air.
    pub own: Option<Shot>,
    /// The last thing it did.
    pub last: Option<Note>,
}

/// A replay on air.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ReplayOnAir {
    /// When it went on air: its name, which an overlay gives back to end it.
    pub at_ms: i64,
    /// What goes back on air when it ends.
    pub back: Shot,
}

impl ShowView {
    /// `stored` for a broadcast key.
    pub fn for_key(stored: Stored, key: Option<BroadcastScope>) -> Self {
        let next = (key == Some(BroadcastScope::Overlay))
            .then(|| warm::next_feeds(&stored.show, stored.auto_next.as_ref()));
        let desk = key == Some(BroadcastScope::Desk);
        let show = stored.show;
        Self {
            version: show.version,
            program: show.program,
            preview: desk.then_some(show.preview),
            next,
            previous: desk.then_some(show.previous),
            held: show.held,
            pinned_run: show.pinned_run,
            on_air_at_ms: show.on_air_at_ms,
            manual_at_ms: show.manual_at_ms,
            aired: show.aired,
            replay: show.replay.map(|replay| ReplayOnAir {
                at_ms: replay.at_ms,
                back: replay.back,
            }),
            changed_at_ms: stored.changed_at_ms,
            changed_by: None,
            auto: None,
            replay_offer: None,
            replay_unoffered: None,
        }
    }

    /// `stored` for the contest's staff, with the replay it offers or why
    /// it offers none.
    pub fn for_staff(stored: Stored, offer: Result<Offer, Unoffered>) -> Self {
        let auto = AutoView {
            driver: stored.show.auto.driver.clone(),
            paused: stored.show.auto.paused,
            own: stored.show.auto.own.clone(),
            last: stored.show.auto.last.clone(),
        };
        let (replay_offer, replay_unoffered) = match offer {
            Ok(offer) => (Some(offer), None),
            Err(why) => (None, Some(why)),
        };
        Self {
            changed_by: stored.changed_by.clone(),
            auto: Some(auto),
            replay_offer,
            replay_unoffered,
            ..Self::for_key(stored, Some(BroadcastScope::Desk))
        }
    }
}

/// A move that says no more than the show it was made on.
#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Versioned {
    /// The show version the console read.
    pub version: i64,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PreviewRequest {
    pub version: i64,
    pub shot: Shot,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct HoldRequest {
    /// The show version the console read. The hold is made whatever moves
    /// came since.
    pub version: i64,
    pub held: bool,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PinRequest {
    pub version: i64,
    /// The run to keep on the ticker; null lets the pinned one go.
    pub run: Option<i64>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AutoPauseRequest {
    pub version: i64,
    pub paused: bool,
}

/// The newest moves on the show, newest first.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Log {
    pub entries: Vec<LogEntry>,
}

/// The whole log, each list oldest first.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LogExport {
    pub moves: Vec<ExportedMove>,
    pub playbacks: Vec<ExportedPlayback>,
    pub suggestions: Vec<LoggedSuggestion>,
    /// A list stopped at the most one export carries.
    pub truncated: bool,
}

/// How a contest type's rule holds results while the contest runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum Hold {
    Always,
    UntilEnd,
    /// From the start, through the end until staff reveal them.
    UntilReveal,
    /// Only a last stretch, which the board shows as a freeze.
    Late,
    Never,
    /// The type declares no rule.
    Unknown,
}

/// Where team feeds play from, and whether screens may go on air.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FeedSettings {
    #[serde(flatten)]
    pub feeds: FeedsView,
    /// Whether the contest's results are public now, by its type's rule:
    /// `unknown` when the type declares none or could not answer.
    #[cfg_attr(test, ts(type = "'held' | 'open' | 'unknown'"))]
    pub results: ResultsHeld,
    pub hold: Hold,
    /// The contest has started: before it, the run feed is hidden.
    pub started: bool,
    pub ended: bool,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ScreensWhileHeld {
    pub on: bool,
}

/// The teams at work on their screens now, by id.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ActivityFeed {
    pub working: Vec<i32>,
}

/// A token for watching team feeds on the relay.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FeedToken {
    pub token: String,
    /// It opens teams' screens too, not only their webcams.
    pub screens: bool,
    pub expires_in_secs: i64,
}

/// What a relay runs with, read once as it starts.
#[derive(Debug, Serialize)]
pub struct RelayConfig {
    pub mediamtx: String,
    pub auth_path: String,
    pub report_path: String,
    pub warm_path: String,
    pub hub_port: u16,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LookingRequest {
    pub hovered: Option<i32>,
    pub selected: Option<i32>,
}

/// The answer to what a console looks at.
#[derive(Debug, Serialize)]
#[serde(untagged)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum Looking {
    /// On-demand feeds are off: every feed is warm.
    Off {
        #[cfg_attr(test, ts(type = "false"))]
        on: bool,
    },
    On {
        #[cfg_attr(test, ts(type = "true"))]
        on: bool,
        /// How often the console says again what it still looks at.
        repeat_secs: u32,
        /// The teams whose feeds are warm, and why.
        warm: Vec<WarmTeam>,
    },
}

/// The switches of capture to change; one left out stays as it is.
#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CaptureSwitch {
    #[cfg_attr(test, ts(optional))]
    pub paused: Option<bool>,
    /// Keep capturing after the contest is over.
    #[cfg_attr(test, ts(optional))]
    pub after_end: Option<bool>,
    #[cfg_attr(test, ts(optional))]
    pub thumbs: Option<bool>,
    #[cfg_attr(test, ts(optional))]
    pub activity: Option<bool>,
    #[cfg_attr(test, ts(optional))]
    pub on_demand: Option<bool>,
    /// Turn on-demand feeds even though the contest has started, knowing
    /// every feed blinks once.
    #[serde(default)]
    #[cfg_attr(test, ts(as = "Option<bool>", optional))]
    pub confirm: bool,
}

/// What assigning machines from the seat plan did, and capture after it.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SeatsAnswer {
    pub applied: SeatsApplied,
    pub capture: CaptureView,
}

/// The re-enrolled machines staff confirm at once, by id.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ConfirmedMachines {
    #[cfg_attr(test, ts(type = "number[]"))]
    pub agents: Vec<i64>,
}

#[derive(Deserialize)]
pub struct Enrolment {
    pub code: String,
    pub hostname: String,
    /// The secret of the enrolment the machine already keeps, to go on with.
    #[serde(default)]
    pub secret: String,
}

/// What opens one team's recordings on the relay.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PlaybackGrant {
    pub token: String,
    pub expires_in_secs: i64,
    /// The relay's playback server, such as `http://10.0.0.5:9996`.
    pub base: String,
    /// The path of the team's webcam on it.
    pub cam: String,
    /// The path of the team's screen on it.
    pub screen: String,
}

/// What opens the replay on air, or in preview, on the relay.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ReplayGrant {
    pub token: String,
    pub expires_in_secs: i64,
    /// The clip the team's own machine sent the relay, when the relay's
    /// recording does not hold it.
    pub clip: Option<String>,
    /// Where the clip starts in the relay's recording, epoch milliseconds
    /// on the relay's clock; null before the relay reported.
    pub recorded_from_ms: Option<i64>,
    /// The relay's playback server.
    pub base: String,
    /// The path of the team's webcam on it.
    pub path: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ReplayEndRequest {
    /// When the replay went on air: its name in the show (`replay.at_ms`).
    pub at_ms: i64,
    /// The overlay could not play it.
    #[serde(default)]
    #[cfg_attr(test, ts(as = "Option<bool>", optional))]
    pub unavailable: bool,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ReplayEnded {
    /// This report ended it; false when it had already ended.
    pub ended: bool,
}

/// The contest's slates.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SlateList {
    pub slates: Vec<slates::Summary>,
    /// The most slates a contest keeps.
    pub max: i64,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CreateSlate {
    pub name: String,
    /// Absent for an empty slate; a duplicate or an import sends one.
    #[cfg_attr(test, ts(optional))]
    pub slate: Option<Slate>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SaveSlate {
    /// The version the editor read.
    pub version: i64,
    pub name: String,
    pub slate: Slate,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SaveKit {
    /// The version the editor read: 0 for a kit never saved.
    pub version: i64,
    pub kit: Kit,
}

/// The venue for the Screens page.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Venue {
    pub version: i64,
    pub plan: Plan,
    /// Every screen, paired or waiting with its code.
    pub screens: Vec<Screen>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SaveVenue {
    /// The version the Screens page read: 0 before the first save.
    pub version: i64,
    pub plan: Plan,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PairScreen {
    /// The code the screen shows.
    pub code: String,
    pub name: String,
    pub group: String,
    /// The display key the Screens page made for the screen, and its id.
    pub key: String,
    pub key_id: i32,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct UpdateScreen {
    pub name: String,
    pub group: String,
    /// Its own item; null shows its group's.
    pub item: Option<Item>,
}

/// The screen a route changed.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ScreenId {
    pub id: i64,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ForgottenScreen {
    /// The key made for the screen, for the Screens page to revoke.
    pub key_id: Option<i32>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ClearedScreens {
    /// How many waiting screens were forgotten.
    pub cleared: u64,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct HelloRequest {
    pub contest_id: i32,
    /// The secret the screen was given before; null when it has none.
    pub token: Option<String>,
    #[serde(default)]
    pub report: Report,
}

/// What a venue screen shows: its name and item once paired, else a code.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Hello {
    /// The screen's secret, which it keeps and sends with each ask.
    pub token: String,
    pub id: i64,
    pub name: Option<String>,
    pub code: Option<String>,
    pub showing: Option<Item>,
    /// The screen's display key, given once: at the first ask after pairing.
    pub key: Option<String>,
    /// How long the screen shows its name large for, from now.
    pub identify_ms: i64,
    /// The contest's title, once the screen is paired: an unpaired screen
    /// is anyone's, so it learns nothing of the contest.
    pub contest_title: Option<String>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DanmakuSwitch {
    pub enabled: bool,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DanmakuPick {
    /// The show version the console read.
    pub version: i64,
    pub msg_id: String,
}

/// A new inbox token, shown once.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DanmakuToken {
    pub token: String,
}

/// What a posted list of suggestions did.
#[derive(Debug, Serialize)]
pub struct PostedSuggestions {
    pub version: i64,
    /// The list differs from the one before it.
    pub changed: bool,
    /// The move Auto made on it, by its name in the log.
    pub auto: Option<&'static str>,
}
