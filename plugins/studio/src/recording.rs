//! Recording: the relay's MediaMTX writes the team feeds to its own disk,
//! in fMP4 segments, while the contest runs. Until staff choose, a contest
//! with a relay keeps the last [`REPLAY_KEEP_MINUTES`] of webcams for
//! replays, and one without records nothing.
//!
//! Studio decides; the relay obeys through its report answer. Each report
//! says what to record now: the feeds the setting names, within the
//! contest's window (from [`MARGIN_SECS`] before its start until
//! [`MARGIN_SECS`] after it closes, read again on every report, so an
//! extension or a delay moves it), and only while the relay's disk keeps
//! more than [`STOP_FREE_PERCENT`] free, so a full disk never touches live
//! feeds. The relay deletes files past the retention itself, and deletes
//! every recording when staff ask.

use broccoli_server_sdk::contest::{ContestTime, clock, instant_ms_sql};
use broccoli_server_sdk::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use broccoli_server_sdk::types::host_io::LiveAudience;

use crate::capture::{SCREEN, WEBCAM};

/// The live topic a change of what is recorded announces, to the contest's
/// staff: `studio.recording`. The relay's own progress (what it records now,
/// its disk) arrives in its report every few seconds and is not announced.
pub const TOPIC: &str = "recording";

/// Tells the contest's staff that its recording setting changed, or that a
/// delete was asked. The change stands whether or not the hint goes out:
/// the setup page also polls.
fn announce(host: &Host, contest_id: i32) {
    if let Err(error) = host.live.publish(contest_id, TOPIC, LiveAudience::Staff) {
        let _ = host.log.info(&format!(
            "Could not announce the recording's change: {error}"
        ));
    }
}

/// Which feeds are recorded: `Replays` keeps only the last
/// [`REPLAY_KEEP_MINUTES`] of webcams, for the broadcast's replays; the
/// others keep what they name for the retention's days.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "RecordingMode"))]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Off,
    Replays,
    Webcams,
    Screens,
    Both,
}

/// How long `Replays` keeps webcams, in minutes: a replay plays the moments
/// after a verdict, never older footage.
pub const REPLAY_KEEP_MINUTES: i32 = 10;

impl Mode {
    pub fn webcams(self) -> bool {
        matches!(self, Self::Replays | Self::Webcams | Self::Both)
    }

    pub fn screens(self) -> bool {
        matches!(self, Self::Screens | Self::Both)
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Replays => "replays",
            Self::Webcams => "webcams",
            Self::Screens => "screens",
            Self::Both => "both",
        }
    }

    fn parse(text: &str) -> Result<Self, SdkError> {
        match text {
            "off" => Ok(Self::Off),
            "replays" => Ok(Self::Replays),
            "webcams" => Ok(Self::Webcams),
            "screens" => Ok(Self::Screens),
            "both" => Ok(Self::Both),
            other => Err(SdkError::Other(format!(
                "the stored recording mode {other:?} is not one studio writes"
            ))),
        }
    }
}

/// How long the relay keeps a recorded file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    Minutes(i32),
    Days(i32),
}

impl Keep {
    pub fn minutes(self) -> i64 {
        match self {
            Self::Minutes(minutes) => i64::from(minutes),
            Self::Days(days) => i64::from(days) * 24 * 60,
        }
    }
}

/// How long footage is kept under `mode`: replays for their minutes, the
/// rest for the retention's days. Turning recording off keeps the rule the
/// footage was made under (`recorded`), since contestants were told it.
pub fn keep_of(mode: Mode, recorded: Option<Mode>, retention_days: i32) -> Keep {
    match (mode, recorded) {
        (Mode::Replays, _) | (Mode::Off, Some(Mode::Replays)) => Keep::Minutes(REPLAY_KEEP_MINUTES),
        _ => Keep::Days(retention_days),
    }
}

/// How long recordings are kept by default, in days.
pub const RETENTION_DEFAULT_DAYS: i32 = 30;

/// The longest retention, in days.
pub const RETENTION_MAX_DAYS: i32 = 365;

/// How long before the contest starts, and after it closes, recording runs.
pub const MARGIN_SECS: i64 = 30 * 60;

/// Below this share of the relay's disk free, the relay tells Operations.
pub const WARN_FREE_PERCENT: f64 = 5.0;

/// Below this share free, recording stops so live feeds keep the disk.
pub const STOP_FREE_PERCENT: f64 = 2.0;

/// A relay silent this long has not been deleting expired files.
pub const RELAY_SILENT_SECS: f64 = 60.0;

/// The relay's disk, as it last reported it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DiskReport {
    /// Free bytes on the recordings' filesystem.
    pub free_bytes: u64,
    /// That filesystem's size.
    pub total_bytes: u64,
    /// What the recordings take now.
    pub recorded_bytes: u64,
}

impl DiskReport {
    /// The share of the disk free, in percent.
    pub fn free_percent(&self) -> f64 {
        if self.total_bytes == 0 {
            return 100.0;
        }
        self.free_bytes as f64 * 100.0 / self.total_bytes as f64
    }
}

/// The setting staff save.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "RecordingSetting"))]
pub struct Setting {
    pub mode: Mode,
    pub retention_days: i32,
}

/// What the relay records now, and what it deletes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecordAnswer {
    pub webcams: bool,
    pub screens: bool,
    /// MediaMTX deletes segments older than this.
    pub delete_after_days: i32,
    /// For replays only, MediaMTX deletes segments older than this many
    /// minutes instead; a relay that knows only days keeps a day.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delete_after_minutes: Option<i32>,
    /// Delete every recording now, then report this id back as deleted.
    pub delete: Option<String>,
    /// Seconds until the window closes, 0 once it has: a relay that stops
    /// hearing studio stops recording then on its own.
    pub stop_in_secs: i64,
}

/// Which feeds to record: the setting's, within the window, while the disk
/// has room. The disk as last reported; none yet records.
pub fn record_now(mode: Mode, in_window: bool, disk: Option<&DiskReport>) -> (bool, bool) {
    if !in_window || disk.is_some_and(|disk| disk.free_percent() < STOP_FREE_PERCENT) {
        return (false, false);
    }
    (mode.webcams(), mode.screens())
}

/// Whether team machines that keep their own webcam are asked for the clips
/// of replays: in `Replays`, within the window. The relay's disk has no say,
/// since a clip never touches it, and nor has a delete of what is on it.
pub fn asks_machines(mode: Mode, in_window: bool) -> bool {
    mode == Mode::Replays && in_window
}

/// The bytes `machines` capturing machines record in `secs` under `mode`,
/// at the bitrates the agents encode at. Replays hold their minutes and one
/// 60 s segment not yet deleted, however long the window.
pub fn estimate_bytes(mode: Mode, machines: i64, secs: i64) -> u64 {
    let secs = if mode == Mode::Replays {
        secs.min(i64::from(REPLAY_KEEP_MINUTES) * 60 + 60)
    } else {
        secs
    };
    let kbps = u64::from(if mode.webcams() { WEBCAM.kbps } else { 0 })
        + u64::from(if mode.screens() { SCREEN.kbps } else { 0 });
    kbps * 1000 / 8 * machines.max(0) as u64 * secs.max(0) as u64
}

#[derive(Debug, Deserialize)]
struct Row {
    mode: String,
    /// Staff saved a choice, or asked for a delete; the relay's own reports
    /// store a row with no one's name.
    #[serde(default)]
    chosen: bool,
    retention_days: i32,
    delete_id: Option<String>,
    recorded_mode: Option<String>,
    disk: Option<Value>,
    last_recorded_ms: Option<f64>,
    deleted_ms: Option<f64>,
    deleted_by: Option<String>,
}

/// Contest `contest_id`'s recording row, or the defaults before staff
/// saved one.
fn row(host: &Host, contest_id: i32) -> Result<Row, SdkError> {
    let row: Option<Row> = host.db.query_one_with_args(
        &format!(
            "SELECT mode, changed_by <> '' AS chosen, retention_days, delete_id, recorded_mode, disk, \
                    {} AS last_recorded_ms, {} AS deleted_ms, deleted_by \
             FROM studio_recording WHERE contest_id = $1",
            instant_ms_sql("last_recorded_at"),
            instant_ms_sql("deleted_at")
        ),
        &[Value::from(contest_id)],
    )?;
    Ok(row.unwrap_or(Row {
        mode: Mode::Off.as_str().into(),
        chosen: false,
        retention_days: RETENTION_DEFAULT_DAYS,
        delete_id: None,
        recorded_mode: None,
        disk: None,
        last_recorded_ms: None,
        deleted_ms: None,
        deleted_by: None,
    }))
}

/// What contest `contest_id` records under `row`: staff's choice, or until
/// they choose, replays once a relay is set and nothing before.
fn mode_of(host: &Host, contest_id: i32, row: &Row) -> Result<Mode, SdkError> {
    if row.chosen {
        return Mode::parse(&row.mode);
    }
    Ok(default_mode(
        crate::feeds::read(host, contest_id)?.relay_url.is_some(),
    ))
}

/// The mode a contest records in, from its stored `mode` once staff chose
/// one, and whether a relay is set until then: what `mode_of` reads, for a
/// query that has both.
pub fn mode_in(chosen: Option<&str>, relay_set: bool) -> Result<Mode, SdkError> {
    match chosen {
        Some(mode) => Mode::parse(mode),
        None => Ok(default_mode(relay_set)),
    }
}

/// The mode before staff choose: replays with a relay, else off.
pub fn default_mode(relay_set: bool) -> Mode {
    if relay_set { Mode::Replays } else { Mode::Off }
}

fn disk_of(row: &Row) -> Result<Option<DiskReport>, SdkError> {
    row.disk
        .clone()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| SdkError::Other(format!("the stored relay disk: {e}")))
}

/// The contest's recording window as of now, from its clock: an extension,
/// a pause or a late start moves it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub start_ms: i64,
    pub end_ms: i64,
    pub now_ms: i64,
}

impl Window {
    pub fn of(time: &ContestTime) -> Self {
        Self {
            start_ms: time.clock.start_ms - MARGIN_SECS * 1000,
            end_ms: time.closes_at_ms() + MARGIN_SECS * 1000,
            now_ms: time.now_ms,
        }
    }

    pub fn contains_now(&self) -> bool {
        (self.start_ms..=self.end_ms).contains(&self.now_ms)
    }

    pub fn secs(&self) -> i64 {
        (self.end_ms - self.start_ms).max(0) / 1000
    }

    /// Whole seconds until the window closes; 0 once it has.
    pub fn left_secs(&self) -> i64 {
        (self.end_ms - self.now_ms).max(0) / 1000
    }
}

fn window(host: &Host, contest_id: i32) -> Result<Window, SdkError> {
    Ok(Window::of(&clock(host, contest_id)?))
}

fn keep_in(row: &Row, mode: Mode) -> Result<Keep, SdkError> {
    let recorded = row.recorded_mode.as_deref().map(Mode::parse).transpose()?;
    Ok(keep_of(mode, recorded, row.retention_days))
}

/// How long contest `contest_id`'s relay keeps a recorded file now.
pub fn keep(host: &Host, contest_id: i32) -> Result<Keep, SdkError> {
    let row = row(host, contest_id)?;
    keep_in(&row, mode_of(host, contest_id, &row)?)
}

/// Saves contest `contest_id`'s setting. None when the retention is out of
/// range.
pub fn save(
    host: &Host,
    contest_id: i32,
    setting: Setting,
    by: &str,
) -> Result<Option<()>, SdkError> {
    if !(1..=RETENTION_MAX_DAYS).contains(&setting.retention_days) {
        return Ok(None);
    }
    host.db.execute_with_args(
        "INSERT INTO studio_recording (contest_id, mode, retention_days, changed_at, changed_by) \
         VALUES ($1, $2, $3, now(), $4) \
         ON CONFLICT (contest_id) DO UPDATE \
           SET mode = EXCLUDED.mode, retention_days = EXCLUDED.retention_days, \
               changed_at = now(), changed_by = EXCLUDED.changed_by",
        &[
            Value::from(contest_id),
            Value::from(setting.mode.as_str()),
            Value::from(setting.retention_days),
            Value::from(by),
        ],
    )?;
    announce(host, contest_id);
    Ok(Some(()))
}

/// Asks every relay that ran for contest `contest_id` to delete its
/// recordings; each does on its next report, so one that no longer runs is
/// listed ([`left_on`]) until it does or staff say it is done by hand.
pub fn request_delete(host: &Host, contest_id: i32, by: &str) -> Result<(), SdkError> {
    host.db.execute_with_args(
        &format!(
            "INSERT INTO studio_recording \
               (contest_id, mode, retention_days, delete_id, delete_by, changed_at, changed_by) \
             VALUES ($1, 'off', $2, substr({}, 1, 16), $3, now(), $3) \
             ON CONFLICT (contest_id) DO UPDATE \
               SET delete_id = EXCLUDED.delete_id, delete_by = EXCLUDED.delete_by",
            crate::relay::NEW_SECRET_SQL
        ),
        &[
            Value::from(contest_id),
            Value::from(RETENTION_DEFAULT_DAYS),
            Value::from(by),
        ],
    )?;
    host.db.execute_with_args(
        "UPDATE studio_recording_relay r SET delete_id = s.delete_id \
         FROM studio_recording s \
         WHERE s.contest_id = $1 AND r.contest_id = $1",
        &[Value::from(contest_id)],
    )?;
    announce(host, contest_id);
    Ok(())
}

/// The relay contest `contest_id` hears now, as an SQL expression over the
/// contest bound at `$1`; '' for one that names no instance.
const CURRENT_RELAY_SQL: &str =
    "COALESCE((SELECT relay_instance FROM studio_feed WHERE contest_id = $1), '')";

/// A relay that no longer runs for its contest and still held recordings
/// when it last reported.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LeftRelay {
    pub instance: String,
    /// The machine's name, or its address.
    pub name: String,
    pub recorded_bytes: i64,
    /// When it last reported, in epoch milliseconds.
    pub reported_ms: f64,
}

/// The relays other than the current one that still hold contest
/// `contest_id`'s recordings, as each last reported.
pub fn left_on(host: &Host, contest_id: i32) -> Result<Vec<LeftRelay>, SdkError> {
    host.db.query_with_args(
        &format!(
            "SELECT instance, name, recorded_bytes, {}::float8 AS reported_ms \
             FROM studio_recording_relay \
             WHERE contest_id = $1 AND recorded_bytes > 0 AND instance <> {CURRENT_RELAY_SQL} \
             ORDER BY reported_at DESC, instance",
            instant_ms_sql("reported_at")
        ),
        &[Value::from(contest_id)],
    )
}

/// Takes relay `instance` off [`left_on`]'s list: staff deleted what it
/// held by hand. The current relay reports for itself and stays.
pub fn forget_relay(host: &Host, contest_id: i32, instance: &str) -> Result<(), SdkError> {
    host.db.execute_with_args(
        &format!(
            "DELETE FROM studio_recording_relay \
             WHERE contest_id = $1 AND instance = $2 AND instance <> {CURRENT_RELAY_SQL}"
        ),
        &[Value::from(contest_id), Value::from(instance)],
    )?;
    announce(host, contest_id);
    Ok(())
}

#[derive(Deserialize)]
struct PendingDelete {
    delete_id: Option<String>,
}

/// Notes what the relay contest `contest_id` hears now holds, under `name`,
/// and answers a delete it has yet to carry out.
fn note_relay(
    host: &Host,
    contest_id: i32,
    name: &str,
    disk: &DiskReport,
) -> Result<Option<String>, SdkError> {
    host.db.execute_with_args(
        &format!(
            "INSERT INTO studio_recording_relay \
               (contest_id, instance, name, recorded_bytes, reported_at) \
             VALUES ($1, {CURRENT_RELAY_SQL}, $2, $3, now()) \
             ON CONFLICT (contest_id, instance) DO UPDATE \
               SET name = EXCLUDED.name, recorded_bytes = EXCLUDED.recorded_bytes, \
                   reported_at = EXCLUDED.reported_at"
        ),
        &[
            Value::from(contest_id),
            Value::from(name),
            Value::from(i64::try_from(disk.recorded_bytes).unwrap_or(i64::MAX)),
        ],
    )?;
    let row: Option<PendingDelete> = host.db.query_one_with_args(
        &format!(
            "SELECT delete_id FROM studio_recording_relay \
             WHERE contest_id = $1 AND instance = {CURRENT_RELAY_SQL}"
        ),
        &[Value::from(contest_id)],
    )?;
    Ok(row.and_then(|row| row.delete_id))
}

/// Takes in the disk of the relay `name` and what it deleted, and answers
/// what it records now.
pub fn on_report(
    host: &Host,
    contest_id: i32,
    name: &str,
    disk: Option<&DiskReport>,
    deleted: Option<&str>,
) -> Result<RecordAnswer, SdkError> {
    if let Some(deleted) = deleted.filter(|id| !id.is_empty()) {
        host.db.execute_with_args(
            "UPDATE studio_recording \
             SET delete_id = NULL, deleted_at = now(), deleted_by = delete_by, \
                 last_recorded_at = NULL, recorded_mode = NULL \
             WHERE contest_id = $1 AND delete_id = $2",
            &[Value::from(contest_id), Value::from(deleted)],
        )?;
        host.db.execute_with_args(
            &format!(
                "UPDATE studio_recording_relay SET delete_id = NULL \
                 WHERE contest_id = $1 AND delete_id = $2 AND instance = {CURRENT_RELAY_SQL}"
            ),
            &[Value::from(contest_id), Value::from(deleted)],
        )?;
    }
    let mut own_delete = None;
    if let Some(disk) = disk {
        own_delete = note_relay(host, contest_id, name, disk)?;
        let disk = serde_json::to_value(disk)
            .map_err(|e| SdkError::Other(format!("the relay's disk: {e}")))?;
        host.db.execute_with_args(
            "INSERT INTO studio_recording (contest_id, mode, retention_days, disk, changed_at, changed_by) \
             VALUES ($1, 'off', $2, $3::jsonb, now(), '') \
             ON CONFLICT (contest_id) DO UPDATE SET disk = EXCLUDED.disk",
            &[
                Value::from(contest_id),
                Value::from(RETENTION_DEFAULT_DAYS),
                Value::from(disk.to_string()),
            ],
        )?;
    }
    let row = row(host, contest_id)?;
    // A relay that was away when staff asked still has its own to do.
    let delete = row.delete_id.clone().or(own_delete);
    let mode = mode_of(host, contest_id, &row)?;
    let window = window(host, contest_id)?;
    let in_window = window.contains_now();
    // A delete pending stops recording until the relay says it is done.
    let (webcams, screens) = if delete.is_some() {
        (false, false)
    } else {
        record_now(mode, in_window, disk_of(&row)?.as_ref())
    };
    if webcams || screens {
        host.db.execute_with_args(
            "UPDATE studio_recording SET last_recorded_at = now(), recorded_mode = $2 \
             WHERE contest_id = $1",
            &[Value::from(contest_id), Value::from(mode.as_str())],
        )?;
    }
    let keep = keep_in(&row, mode)?;
    Ok(RecordAnswer {
        webcams,
        screens,
        delete_after_days: match keep {
            Keep::Minutes(_) => 1,
            Keep::Days(days) => days,
        },
        delete_after_minutes: match keep {
            Keep::Minutes(minutes) => Some(minutes),
            Keep::Days(_) => None,
        },
        delete,
        stop_in_secs: window.left_secs(),
    })
}

/// What the relay records now, as its next report answer will say, without
/// writing anything: the warm set reads it to keep recorded feeds full.
pub fn recorded_now(host: &Host, contest_id: i32) -> Result<crate::warm::Recorded, SdkError> {
    let row = row(host, contest_id)?;
    let mode = mode_of(host, contest_id, &row)?;
    let in_window = window(host, contest_id)?.contains_now();
    let (webcams, screens) = if row.delete_id.is_some() {
        (false, false)
    } else {
        record_now(mode, in_window, disk_of(&row)?.as_ref())
    };
    Ok(crate::warm::Recorded {
        webcams,
        screens,
        replays_only: mode == Mode::Replays,
        clips_asked: asks_machines(mode, in_window),
    })
}

/// Recording as the setup page shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct RecordingView {
    pub mode: Mode,
    /// Staff chose the mode; until then it is the default.
    pub chosen: bool,
    pub retention_days: i32,
    /// How long the relay keeps a recorded file now, in minutes: a setting
    /// that keeps less deletes older footage at once.
    pub keep_minutes: i64,
    /// The window, in epoch milliseconds.
    pub window_start_ms: i64,
    pub window_end_ms: i64,
    pub in_window: bool,
    /// What the relay records now, by the rules it is answered with.
    pub recording_webcams: bool,
    pub recording_screens: bool,
    /// The setting records, in the window, but the disk is too full.
    pub stopped_for_space: bool,
    /// Machines assigned a team and not stopped.
    pub machines: i64,
    /// Those machines also count how much each screen changes, so the
    /// notice says so ([`Notice::activity`]).
    pub activity: bool,
    /// What the window takes on disk under each mode, for those machines.
    pub estimates: Estimates,
    /// The relay's disk as last reported; none before a relay reported.
    pub disk: Option<DiskReport>,
    /// Seconds since the relay last reported.
    pub relay_heard_secs_ago: Option<f64>,
    /// When the last recorded files are due for deletion, in epoch
    /// milliseconds.
    pub due_ms: Option<f64>,
    /// Files are past due and the relay, which deletes them, is silent.
    pub overdue: bool,
    pub delete_pending: bool,
    /// Relays no longer in use that still held recordings when they last
    /// reported.
    pub left_on: Vec<LeftRelay>,
    pub deleted_ms: Option<f64>,
    pub deleted_by: Option<String>,
    /// The database clock's now, in epoch milliseconds, for the page.
    pub now_ms: f64,
    /// Who opened which team's recordings, newest first.
    pub playbacks: Vec<Playback>,
}

/// One playback token issued: who opened which team's recordings, when.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Playback {
    pub user_id: i32,
    pub username: Option<String>,
    pub display_name: Option<String>,
    pub viewer: String,
    pub at_ms: f64,
}

/// The most playbacks the setup page lists.
pub const PLAYBACKS_MAX: i64 = 50;

/// Contest `contest_id`'s latest playbacks, newest first.
pub fn playbacks(host: &Host, contest_id: i32) -> Result<Vec<Playback>, SdkError> {
    host.db.query_with_args(
        "SELECT l.user_id, u.username, u.display_name, l.viewer, \
                (extract(epoch FROM l.issued_at) * 1000)::float8 AS at_ms \
         FROM studio_playback_log l LEFT JOIN \"user\" u ON u.id = l.user_id \
         WHERE l.contest_id = $1 ORDER BY l.issued_at DESC, l.id DESC LIMIT $2",
        &[Value::from(contest_id), Value::from(PLAYBACKS_MAX)],
    )
}

/// One playback, as the log export writes it: its time as UTC text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ExportedPlayback {
    pub user_id: i32,
    pub username: Option<String>,
    pub display_name: Option<String>,
    pub viewer: String,
    /// UTC, to the millisecond.
    pub at: String,
}

/// Up to `limit` of contest `contest_id`'s playbacks, oldest first.
pub fn export_playbacks(
    host: &Host,
    contest_id: i32,
    limit: i64,
) -> Result<Vec<ExportedPlayback>, SdkError> {
    host.db.query_with_args(
        &format!(
            "SELECT l.user_id, u.username, u.display_name, l.viewer, {} AS at \
             FROM studio_playback_log l LEFT JOIN \"user\" u ON u.id = l.user_id \
             WHERE l.contest_id = $1 ORDER BY l.issued_at, l.id LIMIT $2",
            crate::store::utc_text("l.issued_at")
        ),
        &[Value::from(contest_id), Value::from(limit)],
    )
}

/// What each mode takes over the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Estimates {
    /// Steady, not over the window: the last minutes only.
    pub replays: u64,
    pub webcams: u64,
    pub screens: u64,
    pub both: u64,
}

#[derive(Deserialize)]
struct Count {
    n: i64,
}

#[derive(Deserialize)]
struct Heard {
    secs: Option<f64>,
}

/// Whether contest `contest_id`'s machines count how much each screen
/// changes: screen activity and the small copies it reads are both on.
fn measured(host: &Host, contest_id: i32) -> Result<bool, SdkError> {
    let row: Option<Measured> = host.db.query_one_with_args(
        "SELECT activity AND thumbs AS measured FROM studio_capture WHERE contest_id = $1",
        &[Value::from(contest_id)],
    )?;
    Ok(row.is_some_and(|row| row.measured))
}

/// Contest `contest_id`'s recording, for the setup page.
pub fn read(host: &Host, contest_id: i32) -> Result<RecordingView, SdkError> {
    let row = row(host, contest_id)?;
    let mode = mode_of(host, contest_id, &row)?;
    let disk = disk_of(&row)?;
    let window = window(host, contest_id)?;
    let in_window = window.contains_now();
    let (recording_webcams, recording_screens) = if row.delete_id.is_some() {
        (false, false)
    } else {
        record_now(mode, in_window, disk.as_ref())
    };
    let machines: Option<Count> = host.db.query_one_with_args(
        "SELECT count(*) AS n FROM studio_capture_agent \
         WHERE contest_id = $1 AND user_id IS NOT NULL AND NOT stopped",
        &[Value::from(contest_id)],
    )?;
    let machines = machines.map_or(0, |c| c.n);
    let secs = window.secs();
    let heard: Option<Heard> = host.db.query_one_with_args(
        "SELECT extract(epoch FROM now() - relay_seen_at)::float8 AS secs \
         FROM studio_feed WHERE contest_id = $1",
        &[Value::from(contest_id)],
    )?;
    let relay_heard_secs_ago = heard.and_then(|h| h.secs);
    let keep_minutes = keep_in(&row, mode)?.minutes();
    let due_ms = row
        .last_recorded_ms
        .map(|at| at + keep_minutes as f64 * 60_000.0);
    let now_ms = window.now_ms as f64;
    let overdue = due_ms.is_some_and(|due| due < now_ms)
        && relay_heard_secs_ago.is_none_or(|secs| secs > RELAY_SILENT_SECS);
    Ok(RecordingView {
        mode,
        chosen: row.chosen,
        retention_days: row.retention_days,
        keep_minutes,
        window_start_ms: window.start_ms,
        window_end_ms: window.end_ms,
        in_window,
        recording_webcams,
        recording_screens,
        stopped_for_space: in_window
            && mode != Mode::Off
            && row.delete_id.is_none()
            && !recording_webcams
            && !recording_screens,
        machines,
        activity: machines > 0 && measured(host, contest_id)?,
        estimates: Estimates {
            replays: estimate_bytes(Mode::Replays, machines, secs),
            webcams: estimate_bytes(Mode::Webcams, machines, secs),
            screens: estimate_bytes(Mode::Screens, machines, secs),
            both: estimate_bytes(Mode::Both, machines, secs),
        },
        disk,
        relay_heard_secs_ago,
        due_ms,
        overdue,
        delete_pending: row.delete_id.is_some(),
        left_on: left_on(host, contest_id)?,
        deleted_ms: row.deleted_ms,
        deleted_by: row.deleted_by,
        now_ms,
        playbacks: playbacks(host, contest_id)?,
    })
}

/// What a contestant is told: whether their contest captures machines and
/// what it records, and for how long it keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "RecordingNotice"))]
pub struct Notice {
    pub capture: bool,
    pub mode: Mode,
    pub retention_days: i32,
    /// The machines also count how much each screen changes: the contest
    /// captures, measures screen activity, and sends the small copies the
    /// meter reads.
    pub activity: bool,
}

#[derive(Debug, Deserialize)]
struct Measured {
    measured: bool,
}

/// The notice for contest `contest_id`'s contestants.
pub fn notice(host: &Host, contest_id: i32) -> Result<Notice, SdkError> {
    let row = row(host, contest_id)?;
    let machines: Option<Count> = host.db.query_one_with_args(
        "SELECT count(*) AS n FROM studio_capture_agent \
         WHERE contest_id = $1 AND user_id IS NOT NULL AND NOT stopped",
        &[Value::from(contest_id)],
    )?;
    let capture = machines.is_some_and(|c| c.n > 0);
    Ok(Notice {
        capture,
        mode: mode_of(host, contest_id, &row)?,
        retention_days: row.retention_days,
        activity: capture && measured(host, contest_id)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_follows_the_setting_only_within_the_window() {
        assert_eq!(record_now(Mode::Both, true, None), (true, true));
        assert_eq!(record_now(Mode::Webcams, true, None), (true, false));
        assert_eq!(record_now(Mode::Screens, true, None), (false, true));
        assert_eq!(record_now(Mode::Off, true, None), (false, false));
        assert_eq!(record_now(Mode::Replays, true, None), (true, false));
        assert_eq!(record_now(Mode::Replays, false, None), (false, false));
        assert_eq!(record_now(Mode::Both, false, None), (false, false));
    }

    #[test]
    fn turning_replays_off_keeps_the_minutes_contestants_were_told() {
        let replays = Keep::Minutes(REPLAY_KEEP_MINUTES);
        assert_eq!(keep_of(Mode::Replays, None, 30), replays);
        assert_eq!(keep_of(Mode::Replays, Some(Mode::Both), 30), replays);
        assert_eq!(keep_of(Mode::Off, Some(Mode::Replays), 30), replays);
        // Footage kept for days stays for its days once recording is off.
        assert_eq!(keep_of(Mode::Off, Some(Mode::Both), 30), Keep::Days(30));
        assert_eq!(keep_of(Mode::Off, None, 30), Keep::Days(30));
        assert_eq!(
            keep_of(Mode::Webcams, Some(Mode::Replays), 7),
            Keep::Days(7)
        );
        assert_eq!(Keep::Days(7).minutes(), 7 * 24 * 60);
    }

    #[test]
    fn until_staff_choose_a_contest_with_a_relay_keeps_replays() {
        assert_eq!(default_mode(true), Mode::Replays);
        assert_eq!(default_mode(false), Mode::Off);
        assert_eq!(Mode::parse("replays").unwrap(), Mode::Replays);
        assert_eq!(Mode::Replays.as_str(), "replays");
        assert!(Mode::Replays.webcams() && !Mode::Replays.screens());
    }

    #[test]
    fn replays_hold_their_last_minutes_however_long_the_window() {
        // 200 webcams at 1 Mbps for 10 minutes and one segment: 16.5 GB.
        assert_eq!(
            estimate_bytes(Mode::Replays, 200, 6 * 3600),
            1_000 * 125 * 200 * 660
        );
        assert_eq!(estimate_bytes(Mode::Replays, 1, 8), 1_000_000);
    }

    #[test]
    fn a_nearly_full_disk_stops_recording() {
        let disk = |free: u64| DiskReport {
            free_bytes: free,
            total_bytes: 1000,
            recorded_bytes: 0,
        };
        assert_eq!(record_now(Mode::Both, true, Some(&disk(21))), (true, true));
        assert_eq!(record_now(Mode::Both, true, Some(&disk(20))), (true, true));
        assert_eq!(
            record_now(Mode::Both, true, Some(&disk(19))),
            (false, false)
        );
        assert_eq!(disk(0).free_percent(), 0.0);
        assert_eq!(DiskReport::default().free_percent(), 100.0);
    }

    #[test]
    fn the_estimate_is_the_encoded_bitrate_over_the_window() {
        // 200 teams, both feeds (2.5 Mbps), a 5 hour contest and an hour of
        // margin: 1.35 TB.
        assert_eq!(
            estimate_bytes(Mode::Both, 200, 6 * 3600),
            2_500 * 125 * 200 * 6 * 3600
        );
        assert_eq!(estimate_bytes(Mode::Both, 200, 6 * 3600), 1_350_000_000_000);
        assert_eq!(estimate_bytes(Mode::Webcams, 1, 8), 1_000_000);
        assert_eq!(estimate_bytes(Mode::Screens, 1, 8), 1_500_000);
        assert_eq!(estimate_bytes(Mode::Off, 200, 3600), 0);
        assert_eq!(estimate_bytes(Mode::Both, -1, 3600), 0);
    }

    #[test]
    fn a_saved_setting_and_a_delete_are_told_to_the_contests_staff_alone() {
        let host = Host::mock();
        let setting = Setting {
            mode: Mode::Both,
            retention_days: 7,
        };
        save(&host, 4, setting, "admin").unwrap();
        request_delete(&host, 4, "admin").unwrap();
        // A retention out of range saves nothing and tells nobody.
        let refused = Setting {
            mode: Mode::Both,
            retention_days: 0,
        };
        assert_eq!(save(&host, 4, refused, "admin").unwrap(), None);
        let published = host.live.published();
        assert_eq!(published.len(), 2);
        for sent in published {
            assert_eq!(sent.contest_id, Some(4));
            assert_eq!(sent.name, TOPIC);
            assert_eq!(sent.audience, LiveAudience::Staff);
        }
    }

    #[test]
    fn a_mode_reads_back_as_saved() {
        for mode in [Mode::Off, Mode::Webcams, Mode::Screens, Mode::Both] {
            assert_eq!(Mode::parse(mode.as_str()).unwrap(), mode);
        }
        assert!(Mode::parse("anything").is_err());
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;
    use broccoli_server_sdk::types::{ContestClock, ContestPause};

    const HOUR: i64 = 3_600_000;

    fn window(now_ms: i64, end_ms: i64, pauses: Vec<ContestPause>) -> Window {
        Window::of(&ContestTime::new(
            ContestClock::new(10 * HOUR, end_ms, pauses),
            now_ms,
        ))
    }

    #[test]
    fn the_window_opens_half_an_hour_before_the_start_and_closes_half_an_hour_after_the_end() {
        let end = 15 * HOUR;
        assert!(!window(10 * HOUR - HOUR / 2 - 1, end, vec![]).contains_now());
        assert!(window(10 * HOUR - HOUR / 2, end, vec![]).contains_now());
        assert!(window(end + HOUR / 2, end, vec![]).contains_now());
        assert!(!window(end + HOUR / 2 + 1, end, vec![]).contains_now());
        assert_eq!(window(0, end, vec![]).secs(), 6 * 3600);
        // The relay is told how long is left, so it stops on its own.
        assert_eq!(window(end, end, vec![]).left_secs(), 1800);
        assert_eq!(window(end + HOUR / 2 - 999, end, vec![]).left_secs(), 0);
        assert_eq!(window(end + HOUR, end, vec![]).left_secs(), 0);
    }

    #[test]
    fn an_extended_or_paused_contest_keeps_recording() {
        // Past the old end, an extension keeps the window open.
        let now = 16 * HOUR;
        assert!(!window(now, 15 * HOUR, vec![]).contains_now());
        assert!(window(now, 16 * HOUR, vec![]).contains_now());
        // A pause of an hour moves the end by an hour.
        let paused = vec![ContestPause {
            started_ms: 11 * HOUR,
            ended_ms: Some(12 * HOUR),
        }];
        assert!(window(now, 15 * HOUR, paused).contains_now());
    }
}
