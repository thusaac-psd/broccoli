//! The capture agents: one per contestant machine, sending its webcam and
//! screen to the relay as the team's feeds.
//!
//! A machine enrols with the contest's enrolment code and its hostname, and
//! gets a secret of its own. Staff then assign it to a team, by hand or
//! from a seat map. Every 10 seconds the agent beats with its secret: it
//! says what it found and runs, and the answer tells it what to capture and
//! where to publish. Its secret is also its capture token: the relay lets it
//! publish the assigned team's two paths and nothing else, and only while
//! the machine is assigned, not stopped, capture is not paused for the
//! contest and the contest is not over.

use broccoli_server_sdk::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::recording;
use crate::relay::{FeedPath, StoredFeed, feed_path, hash_of, hub_base, new_secret, rtsp_base};

/// How long an enrolment code lasts.
pub const CODE_HOURS: i32 = 24;

/// The most machines one contest enrols: a machine per team of a large
/// final, with spares.
pub const AGENTS_MAX: i64 = 1_000;

/// The longest hostname kept.
pub const HOSTNAME_MAX: usize = 64;

/// How often an agent beats, in seconds.
pub const BEAT_SECS: u32 = 10;

/// An agent silent this long is listed silent.
pub const SILENT_SECS: f64 = 30.0;

/// The letters an enrolment code is written in: Crockford's base 32, with
/// no I, L, O or U to misread.
const CODE_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// The characters of an enrolment code, 60 random bits, shown in groups of
/// [`CODE_GROUP`].
const CODE_LEN: usize = 12;
const CODE_GROUP: usize = 4;

/// Wrong enrolment codes counted across every contest per
/// [`FAILURE_WINDOW_SECS`]. Past it, a wrong code is refused as busy and
/// not counted, which keeps the count bounded, and the Team machines tab
/// says someone may be guessing. A right code always enrols: a code is 60
/// random bits, so the limit is for staff to see, not for security.
pub const FAILURES_MAX: i64 = 30;
pub const FAILURE_WINDOW_SECS: f64 = 60.0;

/// The code written from a new secret's first 16 hex digits, grouped:
/// `7K3M-Q9TD-2XWB`. The secret is random UUIDs, so digit 12 is always the
/// UUID version and is skipped, leaving 60 random bits.
fn code_of(hex: &str) -> Option<String> {
    let digits = format!("{}{}", hex.get(..12)?, hex.get(13..16)?);
    let bits = u64::from_str_radix(&digits, 16).ok()?;
    let chars: Vec<u8> = (0..CODE_LEN)
        .rev()
        .map(|i| CODE_ALPHABET[((bits >> (i * 5)) & 31) as usize])
        .collect();
    Some(
        chars
            .chunks(CODE_GROUP)
            .map(|group| String::from_utf8_lossy(group).into_owned())
            .collect::<Vec<_>>()
            .join("-"),
    )
}

/// The code a person typed, as it is stored: any case, with or without
/// dashes and spaces, and with O, I and L read as 0, 1 and 1. None when it
/// is not 12 of the code's letters.
pub fn normalize_code(typed: &str) -> Option<String> {
    let chars: Vec<u8> = typed
        .bytes()
        .filter(|b| !matches!(b, b'-' | b' ' | b'\t'))
        .map(|b| match b.to_ascii_uppercase() {
            b'O' => b'0',
            b'I' | b'L' => b'1',
            b => b,
        })
        .collect();
    if chars.len() != CODE_LEN || !chars.iter().all(|b| CODE_ALPHABET.contains(b)) {
        return None;
    }
    Some(
        chars
            .chunks(CODE_GROUP)
            .map(|group| String::from_utf8_lossy(group).into_owned())
            .collect::<Vec<_>>()
            .join("-"),
    )
}

/// Whether `hostname` is one a machine may enrol with: 1 to
/// [`HOSTNAME_MAX`] of letters, digits, `.`, `-` and `_`.
pub fn valid_hostname(hostname: &str) -> bool {
    (1..=HOSTNAME_MAX).contains(&hostname.len())
        && hostname
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
}

/// How one stream is captured: the spike's settings, which cost about 5%
/// of a core for the screen and 14 to 22% for the webcam.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Encode {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub kbps: u32,
    /// Seconds between keyframes, so a feed opened mid-stream starts soon.
    pub keyframe_secs: u32,
}

/// The webcam: 720p30 at 1 Mbps.
pub const WEBCAM: Encode = Encode {
    width: 1280,
    height: 720,
    fps: 30,
    kbps: 1_000,
    keyframe_secs: 1,
};

/// The screen: 1080p5 at 1.5 Mbps.
pub const SCREEN: Encode = Encode {
    width: 1920,
    height: 1080,
    fps: 5,
    kbps: 1_500,
    keyframe_secs: 1,
};

/// The small copy of each feed that the console's feed wall plays: 180p at
/// 2 frames a second, about 60 kbps, so a page of 48 teams stays near
/// 6 Mbps and the relay sends every team's for under 25 Mbps.
pub const THUMB: Encode = Encode {
    width: 320,
    height: 180,
    fps: 2,
    kbps: 60,
    keyframe_secs: 1,
};

/// What an agent says of itself in each beat, kept as it was last said.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(default)]
pub struct AgentReport {
    /// The webcams it found, by name.
    pub cameras: Vec<String>,
    /// Whether it can capture the screen.
    pub screen: bool,
    /// The screen is not captured because the desktop runs on Wayland.
    pub wayland: bool,
    /// Whether each feed goes out now: its encoder runs and has sent a
    /// frame.
    pub cam_running: bool,
    pub screen_running: bool,
    /// How many times an encoder was started again since the agent started.
    pub restarts: u32,
    /// Its last error, in one line.
    pub last_error: Option<String>,
    /// The agent's release.
    pub version: String,
    /// Its ffmpeg has no tee muxer, so it sends no small copies.
    pub no_tee: bool,
    /// The feeds, `cam` or `screen`, whose lost small copy it gave up
    /// bringing back: restarting the feed did not.
    #[cfg_attr(test, ts(type = "('cam' | 'screen')[]"))]
    pub copy_lost: Vec<String>,
    /// It cannot measure screen activity: its ffmpeg lacks the meter's
    /// filters, or the meter kept its screen feed from starting.
    pub no_meter: bool,
    /// How much the screen changes against its own last 10 minutes, from 0
    /// to [`ACTIVITY_MAX`]; none when the agent has no value. Only the
    /// latest is kept.
    pub activity: Option<f64>,
    /// It holds its long poll on the relay's order hub, so it follows
    /// on-demand feeds.
    pub hub: bool,
    /// Why it sends every feed at full rate though on-demand is on, in one
    /// line: the hub cannot be reached, or its platform does not follow
    /// on-demand.
    pub fallback: Option<String>,
    /// Each running feed's measured frames a second against its encoded
    /// rate: under it, ffmpeg cannot keep up, as when the CPU is busy.
    pub rates: Vec<FeedRate>,
    /// The share of the machine's cores busy since its last beat, 0 to 1.
    pub cpu_busy: Option<f64>,
    /// How many seconds back the webcam it keeps in memory for replays
    /// reaches without a break; none while it keeps none.
    pub replay_secs: Option<f64>,
    /// The name the machine goes by now, whatever name it enrolled under.
    pub hostname: String,
    /// A hash of the machine's own id. It is compared with the enrolment's
    /// ([`AgentReport::identity`]) and kept out of the stored report.
    #[serde(skip_serializing)]
    #[cfg_attr(test, ts(skip))]
    pub machine_id: String,
}

/// One feed's measured rate, as an agent reports it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(default)]
pub struct FeedRate {
    /// `cam` or `screen`.
    #[cfg_attr(test, ts(type = "'cam' | 'screen'"))]
    pub feed: String,
    pub fps: f64,
    /// The rate it is encoded at.
    pub want: u32,
}

/// The most cameras, and the longest names and error, a report keeps.
const CAMERAS_MAX: usize = 8;
const NAME_MAX: usize = 100;
const ERROR_MAX: usize = 300;
const VERSION_MAX: usize = 32;
/// The longest hash of a machine's id: SHA-256 in hexadecimal.
const MACHINE_ID_MAX: usize = 64;
/// The highest frame rate a report keeps.
const FPS_MAX: u32 = 240;
/// The longest webcam a report says it keeps, in seconds.
const REPLAY_SECS_MAX: f64 = 3_600.0;
/// The highest activity value: the agent's clamp.
pub const ACTIVITY_MAX: f64 = 10.0;

fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

impl AgentReport {
    /// Which machine sent this: a lab image copied after it enrolled gives
    /// many machines one secret, and this tells them apart.
    fn identity(&self) -> String {
        format!(
            "{} {}",
            cut(self.hostname.trim(), HOSTNAME_MAX),
            cut(&self.machine_id, MACHINE_ID_MAX)
        )
    }

    /// The report cut to what is kept: a machine never stores more than a
    /// few hundred bytes.
    pub fn trimmed(self) -> Self {
        Self {
            cameras: self
                .cameras
                .iter()
                .take(CAMERAS_MAX)
                .map(|name| cut(name, NAME_MAX))
                .collect(),
            screen: self.screen,
            wayland: self.wayland,
            cam_running: self.cam_running,
            screen_running: self.screen_running,
            restarts: self.restarts,
            last_error: self
                .last_error
                .filter(|error| !error.trim().is_empty())
                .map(|error| cut(error.trim(), ERROR_MAX)),
            version: cut(&self.version, VERSION_MAX),
            no_tee: self.no_tee,
            copy_lost: self
                .copy_lost
                .into_iter()
                .filter(|kind| kind == "cam" || kind == "screen")
                .take(2)
                .collect(),
            no_meter: self.no_meter,
            activity: self
                .activity
                .filter(|value| value.is_finite())
                .map(|value| value.clamp(0.0, ACTIVITY_MAX)),
            hub: self.hub,
            fallback: self
                .fallback
                .filter(|why| !why.trim().is_empty())
                .map(|why| cut(why.trim(), ERROR_MAX)),
            rates: self
                .rates
                .into_iter()
                .filter(|rate| {
                    (rate.feed == "cam" || rate.feed == "screen")
                        && rate.fps.is_finite()
                        && (1..=FPS_MAX).contains(&rate.want)
                })
                .take(2)
                .map(|rate| FeedRate {
                    fps: rate.fps.clamp(0.0, f64::from(FPS_MAX)),
                    ..rate
                })
                .collect(),
            cpu_busy: self
                .cpu_busy
                .filter(|value| value.is_finite())
                .map(|value| value.clamp(0.0, 1.0)),
            replay_secs: self
                .replay_secs
                .filter(|value| value.is_finite())
                .map(|value| value.clamp(0.0, REPLAY_SECS_MAX)),
            hostname: cut(self.hostname.trim(), HOSTNAME_MAX),
            machine_id: String::new(),
        }
    }
}

/// Why an agent captures nothing now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Idle {
    /// No team is assigned to the machine yet.
    Unassigned,
    /// The contest is over, or deleted, and staff do not keep capture on
    /// after it: a machine nobody removed the agent from films nobody.
    Over,
    /// Staff stopped this machine.
    Stopped,
    /// The machine enrolled again under a name already taken, and the
    /// contest has started: it sends nothing until staff confirm it is
    /// theirs, since anyone holding the code could have sent it.
    Unconfirmed,
    /// Staff paused capture for the whole contest.
    Paused,
    /// No relay address is set, so there is nowhere to publish.
    NoRelay,
}

/// The team an agent captures for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentTeam {
    pub user_id: i32,
    pub username: String,
    pub display_name: String,
}

/// What an agent is told in answer to each beat.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AgentOrders {
    pub contest_id: i32,
    pub hostname: String,
    pub team: Option<AgentTeam>,
    /// Why it captures nothing, or none when it captures.
    pub idle: Option<Idle>,
    /// Where it publishes over RTSP, such as `rtsp://10.0.0.5:8554`.
    pub publish_base: Option<String>,
    /// The password it publishes with: new at every beat, and spent two
    /// beats later. So one read off the machine's process list soon stops
    /// working while the machine keeps beating; a machine that falls silent
    /// keeps its last ones until it is stopped, paused or enrolled again.
    pub publish_token: Option<String>,
    /// Where it publishes, under the relay's address.
    pub cam_path: Option<String>,
    pub screen_path: Option<String>,
    /// Where the small copies for the feed wall go.
    pub cam_thumb_path: Option<String>,
    pub screen_thumb_path: Option<String>,
    pub webcam: Encode,
    pub screen: Encode,
    pub thumb: Encode,
    /// The feeds, `cam` or `screen`, whose small copy the relay lost while
    /// the feed itself carries on: the agent starts that feed's ffmpeg
    /// again, which blips the feed, so only while the team is off air.
    pub respawn: Vec<String>,
    /// Whether to measure screen activity: only while the small copies are
    /// sent, since the meter reads the screen's.
    pub activity: bool,
    /// With on-demand feeds on, the relay's order hub, such as
    /// `http://10.0.0.5:8890`: the agent holds a long poll there and sends
    /// a feed at full rate only when told; one that cannot hear it sends
    /// everything. None while on-demand is off or the agent is idle.
    pub hub: Option<String>,
    /// Keep the webcam's last minutes in memory, for the clips the hub
    /// orders: with on-demand feeds on and replays recorded, since the relay
    /// then hears the webcam at full rate only now and then.
    pub replays: bool,
    /// The server's clock, epoch milliseconds: clips are named by it.
    pub now_ms: i64,
    /// Seconds to the next beat.
    pub beat_secs: u32,
}

#[derive(Debug, Deserialize)]
struct AgentRow {
    contest_id: i32,
    hostname: String,
    user_id: Option<i32>,
    username: Option<String>,
    display_name: Option<String>,
    stopped: bool,
    unconfirmed: bool,
    over: bool,
    paused: Option<bool>,
    thumbs: Option<bool>,
    activity: Option<bool>,
    on_demand: Option<bool>,
    relay_url: Option<String>,
    relay_feeds: Option<Value>,
    program: Option<Value>,
    preview: Option<Value>,
    recording_mode: Option<String>,
    now_ms: i64,
}

/// Whether the agent `a` enrolled again and staff have not confirmed it
/// while its contest is under way: such a machine publishes nothing.
/// Before the start the table's flag is enough.
pub(crate) fn held_sql() -> String {
    format!(
        "(a.reenrolled_at IS NOT NULL AND EXISTS (SELECT 1 FROM contest hc \
           WHERE hc.id = a.contest_id AND {} >= 0))",
        broccoli_server_sdk::contest::elapsed_ms_sql("hc", "now()")
    )
}

/// Whether the contest row aliased `contest` closed for its last contestant
/// longer ago than the recording window's margin ([`recording::Window`]),
/// so an extension or a pause moves it and capture resumes by itself.
fn closed_sql(contest: &str) -> String {
    format!(
        "({} > {} + {})",
        broccoli_server_sdk::contest::instant_ms_sql("now()"),
        broccoli_server_sdk::contest::closes_ms_sql(contest, "now()"),
        recording::MARGIN_SECS * 1000
    )
}

/// Whether capture is over for the agent `a`, with its contest's switches
/// `c` (`studio_capture`, which may be NULL): the contest is deleted, or
/// over with no word from staff to keep capturing.
pub(crate) fn over_sql() -> String {
    format!(
        "NOT EXISTS (SELECT 1 FROM contest oc \
           WHERE oc.id = a.contest_id AND oc.deleted_at IS NULL \
             AND (COALESCE(c.after_end, false) OR NOT {}))",
        closed_sql("oc")
    )
}

/// Whether `value`, a shot or any part of one, names team `user_id` in its
/// params. It reads every param, so a scene that shows several teams counts
/// for each, and an id that only matches by chance makes the agent wait
/// longer, never cut a feed on air.
fn names_team(value: &Value, user_id: i32) -> bool {
    match value {
        Value::Number(n) => n.as_i64() == Some(i64::from(user_id)),
        Value::String(s) => s.parse::<i64>().ok() == Some(i64::from(user_id)),
        Value::Array(items) => items.iter().any(|item| names_team(item, user_id)),
        Value::Object(map) => map.values().any(|item| names_team(item, user_id)),
        _ => false,
    }
}

/// The feeds of team `user_id` whose small copy the relay reports lost
/// (published once, not now) while the feed itself is up, unless the team
/// is on air or in preview, where starting its ffmpeg again would blip the
/// feed people watch.
pub fn respawn_for(
    contest_id: i32,
    user_id: i32,
    feeds: &[StoredFeed],
    shown: bool,
) -> Vec<String> {
    if shown {
        return Vec::new();
    }
    let ready = |kind: &str| {
        feeds.iter().find_map(|feed| {
            feed_path(&feed.path)
                .filter(|path| {
                    path.contest_id == contest_id && path.user_id == user_id && path.kind == kind
                })
                .map(|_| feed.ready)
        })
    };
    ["cam", "screen"]
        .into_iter()
        .filter(|kind| ready(kind) == Some(true) && ready(&format!("{kind}-thumb")) == Some(false))
        .map(String::from)
        .collect()
}

/// What an agent is told, from its row and the relay's last report.
fn orders(row: AgentRow, feeds: &[StoredFeed]) -> AgentOrders {
    let team = match (row.user_id, row.username) {
        (Some(user_id), Some(username)) => Some(AgentTeam {
            user_id,
            display_name: row.display_name.unwrap_or_default(),
            username,
        }),
        _ => None,
    };
    let idle = if row.over {
        Some(Idle::Over)
    } else if team.is_none() {
        Some(Idle::Unassigned)
    } else if row.stopped {
        Some(Idle::Stopped)
    } else if row.unconfirmed {
        Some(Idle::Unconfirmed)
    } else if row.paused.unwrap_or(false) {
        Some(Idle::Paused)
    } else if row.relay_url.is_none() {
        Some(Idle::NoRelay)
    } else {
        None
    };
    let path = |kind: &str| {
        team.as_ref()
            .filter(|_| idle.is_none())
            .map(|team| format!("c{}/u{}/{kind}", row.contest_id, team.user_id))
    };
    let thumbs = row.thumbs.unwrap_or(true);
    let thumb_path = |kind: &str| path(kind).filter(|_| thumbs);
    let shown = team.as_ref().is_some_and(|team| {
        [&row.program, &row.preview]
            .into_iter()
            .flatten()
            .any(|shot| {
                shot.get("params")
                    .is_some_and(|p| names_team(p, team.user_id))
            })
    });
    let respawn = match &team {
        Some(team) if idle.is_none() && thumbs => {
            respawn_for(row.contest_id, team.user_id, feeds, shown)
        }
        _ => Vec::new(),
    };
    let hub = row
        .relay_url
        .as_deref()
        .filter(|_| idle.is_none() && thumbs && row.on_demand.unwrap_or(false))
        .and_then(hub_base);
    AgentOrders {
        contest_id: row.contest_id,
        hostname: row.hostname,
        cam_path: path("cam"),
        screen_path: path("screen"),
        cam_thumb_path: thumb_path("cam-thumb"),
        screen_thumb_path: thumb_path("screen-thumb"),
        replays: false,
        now_ms: row.now_ms,
        hub,
        publish_base: row
            .relay_url
            .filter(|_| idle.is_none())
            .and_then(|url| rtsp_base(&url)),
        publish_token: None,
        team,
        idle,
        webcam: WEBCAM,
        screen: SCREEN,
        thumb: THUMB,
        respawn,
        activity: thumbs && row.activity.unwrap_or(false),
        beat_secs: BEAT_SECS,
    }
}

#[derive(Debug, Deserialize)]
struct Found {
    contest_id: i32,
}

/// The machine a secret belongs to.
#[derive(Debug, Deserialize)]
struct Held {
    contest_id: i32,
    hostname: String,
}

#[derive(Debug, Deserialize)]
struct Count {
    n: i64,
}

/// Why an enrolment is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnrolRefused {
    /// No such code, or it expired or was revoked.
    Code,
    /// The hostname is empty, too long or has other characters.
    Hostname,
    /// The contest has [`AGENTS_MAX`] machines.
    Full,
    /// A wrong code, after [`FAILURES_MAX`] others within
    /// [`FAILURE_WINDOW_SECS`]: someone may be guessing.
    Busy,
    /// A machine of this hostname beat or enrolled within
    /// [`SILENT_SECS`]: it is running, and only staff forgetting it frees
    /// its name.
    Active,
}

/// An enrolled machine: its contest and its secret, shown to it once.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Enrolled {
    pub contest_id: i32,
    pub secret: String,
}

/// Enrols the machine `hostname` with enrolment code `code`. The code
/// passes through every contestant machine, so a hostname already enrolled
/// is taken again only while its machine is silent: a reinstalled machine
/// gets a new secret and keeps its team, and is marked re-enrolled until
/// staff confirm it, since anyone holding the code could have sent it.
///
/// A machine that sends the `secret` it already enrolled with keeps that
/// enrolment untouched, so installing the agent again only replaces the
/// program: with no code whatever its contest, and with a code when it
/// names the same contest and hostname.
pub fn enrol(
    host: &Host,
    code: &str,
    hostname: &str,
    secret: &str,
) -> Result<Result<Enrolled, EnrolRefused>, SdkError> {
    if !valid_hostname(hostname) {
        return Ok(Err(EnrolRefused::Hostname));
    }
    let held: Option<Held> = if secret.is_empty() {
        None
    } else {
        host.db.query_one_with_args(
            &format!(
                "SELECT contest_id, hostname FROM studio_capture_agent WHERE secret_hash = {}",
                hash_of(1)
            ),
            &[Value::from(secret)],
        )?
    };
    let keep = |held: &Held| Enrolled {
        contest_id: held.contest_id,
        secret: secret.to_owned(),
    };
    if code.is_empty() {
        return Ok(held.as_ref().map(keep).ok_or(EnrolRefused::Code));
    }
    let found: Option<Found> = match normalize_code(code) {
        Some(code) => host.db.query_one_with_args(
            "SELECT contest_id FROM studio_capture WHERE code = $1 AND code_expires_at > now()",
            &[Value::from(code)],
        )?,
        None => None,
    };
    let Some(Found { contest_id }) = found else {
        if guessing(host)? {
            return Ok(Err(EnrolRefused::Busy));
        }
        host.db.execute_with_args(
            "DELETE FROM studio_enrol_failure \
             WHERE at < now() - make_interval(secs => $1::float8)",
            &[Value::from(FAILURE_WINDOW_SECS)],
        )?;
        host.db
            .execute("INSERT INTO studio_enrol_failure (at) VALUES (now())")?;
        return Ok(Err(EnrolRefused::Code));
    };
    if let Some(held) = held.filter(|h| h.contest_id == contest_id && h.hostname == hostname) {
        return Ok(Ok(keep(&held)));
    }
    let count: Option<Count> = host.db.query_one_with_args(
        "SELECT count(*) AS n FROM studio_capture_agent WHERE contest_id = $1 AND hostname <> $2",
        &[Value::from(contest_id), Value::from(hostname)],
    )?;
    if count.map_or(0, |c| c.n) >= AGENTS_MAX {
        return Ok(Err(EnrolRefused::Full));
    }
    let secret = new_secret(host)?;
    let taken = host.db.execute_with_args(
        &format!(
            "INSERT INTO studio_capture_agent (contest_id, hostname, secret_hash, enrolled_at) \
             VALUES ($2, $3, {}, now()) \
             ON CONFLICT (contest_id, hostname) DO UPDATE \
               SET secret_hash = EXCLUDED.secret_hash, enrolled_at = now(), \
                   seen_at = NULL, report = NULL, publish_hash = NULL, \
                   publish_hash_before = NULL, reenrolled_at = now(), \
                   identity = NULL, identity_changed = false \
               WHERE COALESCE(studio_capture_agent.seen_at, studio_capture_agent.enrolled_at) \
                     < now() - make_interval(secs => $4::float8)",
            hash_of(1)
        ),
        &[
            Value::from(secret.as_str()),
            Value::from(contest_id),
            Value::from(hostname),
            Value::from(SILENT_SECS),
        ],
    )?;
    if taken == 0 {
        return Ok(Err(EnrolRefused::Active));
    }
    assign_from_plan(host, contest_id, hostname)?;
    Ok(Ok(Enrolled { contest_id, secret }))
}

/// Records the beat of the agent holding `secret` and answers what it
/// does next; none for a secret no machine holds.
///
/// A beat from another machine than the first one heard marks the enrolment
/// as one that enrolled again: its feeds may show another team's desk, so
/// it waits for staff to confirm it, which takes the next one heard as the
/// machine.
pub fn beat(
    host: &Host,
    secret: &str,
    report: AgentReport,
) -> Result<Option<AgentOrders>, SdkError> {
    if secret.is_empty() {
        return Ok(None);
    }
    let row: Option<AgentRow> = host.db.query_one_with_args(
        &format!(
            "SELECT a.contest_id, a.hostname, a.user_id, u.username, u.display_name, \
                    a.stopped, {} AS unconfirmed, {} AS over, c.paused, c.thumbs, c.activity, c.on_demand, f.relay_url, \
                    f.relay_feeds, s.program, s.preview, \
                    CASE WHEN r.changed_by <> '' THEN r.mode END AS recording_mode, \
                    (extract(epoch FROM clock_timestamp()) * 1000)::bigint AS now_ms \
             FROM studio_capture_agent a \
             LEFT JOIN contest_user cu ON cu.contest_id = a.contest_id AND cu.user_id = a.user_id \
             LEFT JOIN \"user\" u ON u.id = cu.user_id AND u.deleted_at IS NULL \
             LEFT JOIN studio_capture c ON c.contest_id = a.contest_id \
             LEFT JOIN studio_feed f ON f.contest_id = a.contest_id \
             LEFT JOIN studio_show s ON s.contest_id = a.contest_id \
             LEFT JOIN studio_recording r ON r.contest_id = a.contest_id \
             WHERE a.secret_hash = {}",
            held_sql(),
            over_sql(),
            hash_of(1)
        ),
        &[Value::from(secret)],
    )?;
    let Some(row) = row else {
        return Ok(None);
    };
    let feeds: Vec<StoredFeed> = match &row.relay_feeds {
        Some(feeds) => serde_json::from_value(feeds.clone())
            .map_err(|e| SdkError::Other(format!("the stored relay report: {e}")))?,
        None => Vec::new(),
    };
    let mode = recording::mode_in(row.recording_mode.as_deref(), row.relay_url.is_some())?;
    let mut orders = orders(row, &feeds);
    orders.replays = orders.hub.is_some() && mode == recording::Mode::Replays;
    // A capturing agent gets a new publish token; an idle one has none.
    let token = if orders.publish_base.is_some() {
        new_secret(host)?
    } else {
        String::new()
    };
    let identity = report.identity();
    let report = serde_json::to_value(report.trimmed())
        .map_err(|e| SdkError::Other(format!("the agent report: {e}")))?;
    let recorded = host.db.execute_with_args(
        &format!(
            "UPDATE studio_capture_agent SET seen_at = now(), report = $2::jsonb, \
                    identity = COALESCE(identity, $4), \
                    identity_changed = identity_changed OR COALESCE(identity <> $4, false), \
                    reenrolled_at = CASE WHEN identity <> $4 AND NOT identity_changed \
                      THEN now() ELSE reenrolled_at END, \
                    publish_hash_before = CASE WHEN $3 = '' THEN NULL ELSE publish_hash END, \
                    publish_hash = CASE WHEN $3 = '' THEN NULL ELSE {} END \
             WHERE secret_hash = {}",
            hash_of(3),
            hash_of(1)
        ),
        &[
            Value::from(secret),
            Value::from(report.to_string()),
            Value::from(token.clone()),
            Value::from(identity),
        ],
    )?;
    if recorded == 0 {
        // Forgotten between the read and the write.
        return Ok(None);
    }
    orders.publish_token = (!token.is_empty()).then_some(token);
    Ok(Some(orders))
}

/// Whether the agent whose publish token is `token` may publish `path` on
/// the relay of contest `relay_contest`: its own team's path, while it
/// captures. The token of its last beat counts, and the one before: until
/// the answer that carries a new token arrives, or when it is lost, the
/// machine still holds the old one, and a feed that warms then must come up.
/// Its enrolment secret never publishes.
pub fn may_publish(
    host: &Host,
    relay_contest: i32,
    token: &str,
    path: &FeedPath<'_>,
) -> Result<bool, SdkError> {
    if token.is_empty() || path.contest_id != relay_contest {
        return Ok(false);
    }
    let found: Option<Value> = host.db.query_one_with_args(
        &format!(
            "SELECT true AS ok FROM studio_capture_agent a \
             LEFT JOIN studio_capture c ON c.contest_id = a.contest_id \
             WHERE a.contest_id = $2 AND a.user_id = $3 \
               AND {} IN (a.publish_hash, a.publish_hash_before) \
               AND NOT a.stopped AND NOT COALESCE(c.paused, false) AND NOT {} AND NOT {}",
            hash_of(1),
            held_sql(),
            over_sql()
        ),
        &[
            Value::from(token),
            Value::from(path.contest_id),
            Value::from(path.user_id),
        ],
    )?;
    Ok(found.is_some())
}

#[derive(Debug, Deserialize)]
struct Publisher {
    user_id: i32,
}

/// The teams of contest `contest_id` a machine may currently publish for:
/// each assigned to a machine that is not stopped or held unconfirmed,
/// while capture is neither paused nor over.
pub fn publishing(host: &Host, contest_id: i32) -> Result<Vec<i32>, SdkError> {
    let rows: Vec<Publisher> = host.db.query_with_args(
        &format!(
            "SELECT a.user_id FROM studio_capture_agent a \
             LEFT JOIN studio_capture c ON c.contest_id = a.contest_id \
             WHERE a.contest_id = $1 AND a.user_id IS NOT NULL \
               AND NOT a.stopped AND NOT COALESCE(c.paused, false) AND NOT {} AND NOT {}",
            held_sql(),
            over_sql()
        ),
        &[Value::from(contest_id)],
    )?;
    Ok(rows.into_iter().map(|row| row.user_id).collect())
}

/// Whether [`FAILURES_MAX`] wrong codes came within
/// [`FAILURE_WINDOW_SECS`], across every contest.
fn guessing(host: &Host) -> Result<bool, SdkError> {
    let failures: Option<Count> = host.db.query_one_with_args(
        "SELECT count(*) AS n FROM studio_enrol_failure \
         WHERE at > now() - make_interval(secs => $1::float8)",
        &[Value::from(FAILURE_WINDOW_SECS)],
    )?;
    Ok(failures.map_or(0, |c| c.n) >= FAILURES_MAX)
}

/// A new enrolment code for contest `contest_id`, valid for
/// [`CODE_HOURS`]; it replaces the one before.
pub fn make_code(host: &Host, contest_id: i32, by: &str) -> Result<(), SdkError> {
    let secret = new_secret(host)?;
    let code = code_of(&secret)
        .ok_or_else(|| SdkError::Other("the database made a secret that is not hex".into()))?;
    host.db.execute_with_args(
        "INSERT INTO studio_capture (contest_id, code, code_expires_at, paused, changed_at, changed_by) \
         VALUES ($1, $2, now() + make_interval(hours => $3::int), false, now(), $4) \
         ON CONFLICT (contest_id) DO UPDATE \
           SET code = EXCLUDED.code, code_expires_at = EXCLUDED.code_expires_at, \
               changed_at = now(), changed_by = EXCLUDED.changed_by",
        &[
            Value::from(contest_id),
            Value::from(code),
            Value::from(CODE_HOURS),
            Value::from(by),
        ],
    )?;
    Ok(())
}

/// Revokes contest `contest_id`'s enrolment code. Machines enrolled with it
/// keep their secrets.
pub fn revoke_code(host: &Host, contest_id: i32, by: &str) -> Result<(), SdkError> {
    host.db.execute_with_args(
        "UPDATE studio_capture SET code = NULL, code_expires_at = NULL, \
                changed_at = now(), changed_by = $2 \
         WHERE contest_id = $1",
        &[Value::from(contest_id), Value::from(by)],
    )?;
    Ok(())
}

/// Pauses capture on every machine of contest `contest_id`, or resumes it.
pub fn set_paused(host: &Host, contest_id: i32, paused: bool, by: &str) -> Result<(), SdkError> {
    host.db.execute_with_args(
        "INSERT INTO studio_capture (contest_id, code, code_expires_at, paused, changed_at, changed_by) \
         VALUES ($1, NULL, NULL, $2, now(), $3) \
         ON CONFLICT (contest_id) DO UPDATE \
           SET paused = EXCLUDED.paused, changed_at = now(), changed_by = EXCLUDED.changed_by",
        &[Value::from(contest_id), Value::from(paused), Value::from(by)],
    )?;
    Ok(())
}

/// Keeps capture on after contest `contest_id` is over, or lets it end.
pub fn set_after_end(host: &Host, contest_id: i32, on: bool, by: &str) -> Result<(), SdkError> {
    host.db.execute_with_args(
        "INSERT INTO studio_capture (contest_id, code, code_expires_at, paused, after_end, changed_at, changed_by) \
         VALUES ($1, NULL, NULL, false, $2, now(), $3) \
         ON CONFLICT (contest_id) DO UPDATE \
           SET after_end = EXCLUDED.after_end, changed_at = now(), changed_by = EXCLUDED.changed_by",
        &[Value::from(contest_id), Value::from(on), Value::from(by)],
    )?;
    Ok(())
}

/// Turns the small copies for the feed wall on or off on every machine of
/// contest `contest_id`.
pub fn set_thumbs(host: &Host, contest_id: i32, thumbs: bool, by: &str) -> Result<(), SdkError> {
    host.db.execute_with_args(
        "INSERT INTO studio_capture (contest_id, code, code_expires_at, paused, thumbs, changed_at, changed_by) \
         VALUES ($1, NULL, NULL, false, $2, now(), $3) \
         ON CONFLICT (contest_id) DO UPDATE \
           SET thumbs = EXCLUDED.thumbs, changed_at = now(), changed_by = EXCLUDED.changed_by",
        &[Value::from(contest_id), Value::from(thumbs), Value::from(by)],
    )?;
    Ok(())
}

/// Turns on-demand feeds on or off for contest `contest_id`: with it on,
/// machines send a feed at full rate only while studio's warm set orders it.
pub fn set_on_demand(host: &Host, contest_id: i32, on: bool, by: &str) -> Result<(), SdkError> {
    host.db.execute_with_args(
        "INSERT INTO studio_capture (contest_id, code, code_expires_at, paused, on_demand, changed_at, changed_by) \
         VALUES ($1, NULL, NULL, false, $2, now(), $3) \
         ON CONFLICT (contest_id) DO UPDATE \
           SET on_demand = EXCLUDED.on_demand, changed_at = now(), changed_by = EXCLUDED.changed_by",
        &[Value::from(contest_id), Value::from(on), Value::from(by)],
    )?;
    Ok(())
}

/// Turns the screen activity meter on or off on every machine of contest
/// `contest_id`.
pub fn set_activity(
    host: &Host,
    contest_id: i32,
    activity: bool,
    by: &str,
) -> Result<(), SdkError> {
    host.db.execute_with_args(
        "INSERT INTO studio_capture (contest_id, code, code_expires_at, paused, activity, changed_at, changed_by) \
         VALUES ($1, NULL, NULL, false, $2, now(), $3) \
         ON CONFLICT (contest_id) DO UPDATE \
           SET activity = EXCLUDED.activity, changed_at = now(), changed_by = EXCLUDED.changed_by",
        &[Value::from(contest_id), Value::from(activity), Value::from(by)],
    )?;
    Ok(())
}

/// Why an assignment is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignRefused {
    /// No such machine in the contest.
    NoAgent,
    /// No such team in the contest.
    NoTeam,
}

/// What staff set on one machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Assignment {
    /// The team it captures for; none to take its team away.
    pub user_id: Option<i32>,
    /// Whether it is stopped.
    #[serde(default)]
    pub stopped: bool,
}

fn team_exists(host: &Host, contest_id: i32, user_id: i32) -> Result<bool, SdkError> {
    let found: Option<Value> = host.db.query_one_with_args(
        "SELECT true AS ok FROM contest_user cu JOIN \"user\" u ON u.id = cu.user_id \
         WHERE cu.contest_id = $1 AND cu.user_id = $2 AND u.deleted_at IS NULL",
        &[Value::from(contest_id), Value::from(user_id)],
    )?;
    Ok(found.is_some())
}

/// Sets machine `agent_id`'s team and whether it is stopped. A team has one
/// machine: one assigned the team already loses it, so a spare machine
/// takes over a broken one in one step.
pub fn assign(
    host: &Host,
    contest_id: i32,
    agent_id: i64,
    assignment: Assignment,
) -> Result<Result<(), AssignRefused>, SdkError> {
    if let Some(user_id) = assignment.user_id
        && !team_exists(host, contest_id, user_id)?
    {
        return Ok(Err(AssignRefused::NoTeam));
    }
    let txn = host.db.begin()?;
    if let Some(user_id) = assignment.user_id {
        txn.execute_with_args(
            "UPDATE studio_capture_agent SET user_id = NULL \
             WHERE contest_id = $1 AND user_id = $2 AND id <> $3",
            &[
                Value::from(contest_id),
                Value::from(user_id),
                Value::from(agent_id),
            ],
        )?;
    }
    let changed = txn.execute_with_args(
        "UPDATE studio_capture_agent SET user_id = $3, stopped = $4 \
         WHERE contest_id = $1 AND id = $2",
        &[
            Value::from(contest_id),
            Value::from(agent_id),
            assignment.user_id.map_or(Value::Null, Value::from),
            Value::from(assignment.stopped),
        ],
    )?;
    if changed == 0 {
        // The team stays on the machine it has.
        txn.rollback()?;
        return Ok(Err(AssignRefused::NoAgent));
    }
    txn.commit()?;
    Ok(Ok(()))
}

/// Forgets machine `agent_id`: its secret stops working at once. It can
/// enrol again with a current code.
pub fn forget(host: &Host, contest_id: i32, agent_id: i64) -> Result<bool, SdkError> {
    let removed = host.db.execute_with_args(
        "DELETE FROM studio_capture_agent WHERE contest_id = $1 AND id = $2",
        &[Value::from(contest_id), Value::from(agent_id)],
    )?;
    Ok(removed > 0)
}

/// What a confirmed machine's row is set to: its next beat says which
/// machine it is from then on.
const CONFIRMED_SQL: &str = "reenrolled_at = NULL, identity = NULL, identity_changed = false";

/// Staff confirm a re-enrolled machine is the one at its seat.
pub fn confirm(host: &Host, contest_id: i32, agent_id: i64) -> Result<bool, SdkError> {
    let confirmed = host.db.execute_with_args(
        &format!(
            "UPDATE studio_capture_agent SET {CONFIRMED_SQL} WHERE contest_id = $1 AND id = $2"
        ),
        &[Value::from(contest_id), Value::from(agent_id)],
    )?;
    Ok(confirmed > 0)
}

/// Staff confirm the re-enrolled machines `agent_ids` at once: the ones
/// their page listed, so one that enrols meanwhile still waits for them.
pub fn confirm_all(host: &Host, contest_id: i32, agent_ids: &[i64]) -> Result<(), SdkError> {
    host.db.execute_with_args(
        &format!(
            "UPDATE studio_capture_agent SET {CONFIRMED_SQL} \
             WHERE contest_id = $1 AND reenrolled_at IS NOT NULL \
               AND id IN (SELECT v::bigint FROM jsonb_array_elements_text($2::jsonb) j(v))"
        ),
        &[
            Value::from(contest_id),
            Value::from(json!(agent_ids).to_string()),
        ],
    )?;
    Ok(())
}

/// What assigning machines from the seat plan did.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SeatsApplied {
    /// Machines now capturing for the team the seat plan seats at them.
    pub assigned: usize,
    /// Machines the seat plan names that have not enrolled, as it spells
    /// them.
    pub unknown_hosts: Vec<String>,
}

/// The seat plan's machines: each team's `machine` (the hostname the host's
/// seat plan gives it), trimmed and case-folded, with the team at it; two
/// teams named at one machine give it to the lower id. As SQL, a relation
/// of `(host, machine, user_id)` for the contest bound at `$1`.
const PLAN_SQL: &str = "SELECT DISTINCT ON (lower(btrim(cu.machine))) \
        lower(btrim(cu.machine)) AS host, btrim(cu.machine) AS machine, cu.user_id \
     FROM contest_user cu JOIN \"user\" u ON u.id = cu.user_id AND u.deleted_at IS NULL \
     WHERE cu.contest_id = $1 AND COALESCE(btrim(cu.machine), '') <> '' \
     ORDER BY lower(btrim(cu.machine)), cu.user_id";

#[derive(Debug, Deserialize)]
struct Machine {
    machine: String,
}

/// Assigns every enrolled machine the seat plan names the team seated at
/// it, and starts it. A team has one machine, so one that held the team
/// elsewhere loses it. Machines the plan does not name keep their team.
pub fn apply_seats(host: &Host, contest_id: i32) -> Result<SeatsApplied, SdkError> {
    let args = [Value::from(contest_id)];
    host.db.execute_with_args(
        &format!(
            "UPDATE studio_capture_agent a SET user_id = NULL \
             FROM ({PLAN_SQL}) p \
             WHERE a.contest_id = $1 AND a.user_id = p.user_id AND lower(a.hostname) <> p.host \
               AND EXISTS (SELECT 1 FROM studio_capture_agent b \
                           WHERE b.contest_id = $1 AND lower(b.hostname) = p.host)"
        ),
        &args,
    )?;
    host.db.execute_with_args(
        &format!(
            "UPDATE studio_capture_agent a SET user_id = p.user_id, stopped = false \
             FROM ({PLAN_SQL}) p \
             WHERE a.contest_id = $1 AND lower(a.hostname) = p.host \
               AND (a.user_id IS DISTINCT FROM p.user_id OR a.stopped)"
        ),
        &args,
    )?;
    let assigned: Option<Count> = host.db.query_one_with_args(
        &format!(
            "SELECT count(*) AS n FROM studio_capture_agent a JOIN ({PLAN_SQL}) p \
               ON lower(a.hostname) = p.host AND a.user_id = p.user_id \
             WHERE a.contest_id = $1"
        ),
        &args,
    )?;
    let unknown: Vec<Machine> = host.db.query_with_args(
        &format!(
            "SELECT p.machine FROM ({PLAN_SQL}) p \
             WHERE NOT EXISTS (SELECT 1 FROM studio_capture_agent a \
                               WHERE a.contest_id = $1 AND lower(a.hostname) = p.host) \
             ORDER BY p.host"
        ),
        &args,
    )?;
    Ok(SeatsApplied {
        assigned: assigned.map_or(0, |c| usize::try_from(c.n).unwrap_or(0)),
        unknown_hosts: unknown.into_iter().map(|m| m.machine).collect(),
    })
}

/// Gives the machine `hostname`, just enrolled in `contest_id` with no team,
/// the team the seat plan seats at it, unless another machine captures for
/// that team.
fn assign_from_plan(host: &Host, contest_id: i32, hostname: &str) -> Result<(), SdkError> {
    host.db.execute_with_args(
        &format!(
            "UPDATE studio_capture_agent a SET user_id = p.user_id \
             FROM ({PLAN_SQL}) p \
             WHERE a.contest_id = $1 AND a.hostname = $2 AND a.user_id IS NULL \
               AND p.host = lower($2) \
               AND NOT EXISTS (SELECT 1 FROM studio_capture_agent b \
                               WHERE b.contest_id = $1 AND b.user_id = p.user_id)"
        ),
        &[Value::from(contest_id), Value::from(hostname)],
    )?;
    Ok(())
}

/// A machine as the setup page lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AgentView {
    pub id: i64,
    pub hostname: String,
    pub user_id: Option<i32>,
    pub username: Option<String>,
    pub display_name: Option<String>,
    pub room: Option<String>,
    pub seat: Option<String>,
    pub stopped: bool,
    /// Seconds since it last beat; none before its first beat.
    pub seen_secs_ago: Option<f64>,
    pub report: Option<AgentReport>,
    /// It enrolled again under a name already enrolled, and staff have not
    /// yet confirmed it is the machine at that seat.
    pub reenrolled: bool,
    /// It counts as enrolled again because its beats now come from another
    /// machine, or from one renamed: a lab image copied after it enrolled
    /// makes many machines share one enrolment.
    pub identity_changed: bool,
    /// The team the seat plan seats at this machine, when it is not the
    /// machine's own: the feed carries another team's name. Staff may have
    /// assigned by hand, so nothing follows the plan until they apply it.
    pub plan_team: Option<String>,
    /// The machine the seat plan puts this machine's team at, when it is
    /// another one.
    pub plan_machine: Option<String>,
}

/// A team a machine can be assigned.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TeamChoice {
    pub user_id: i32,
    pub username: String,
    pub display_name: String,
    pub room: Option<String>,
    pub seat: Option<String>,
}

/// Capture for one contest, as the setup page shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CaptureView {
    /// The enrolment code; none when there is none or it expired.
    pub code: Option<String>,
    pub code_expires_in_secs: Option<f64>,
    pub paused: bool,
    /// Machines keep capturing after the contest is over.
    pub after_end: bool,
    /// The contest is over and machines do not keep capturing, so every
    /// machine sends nothing.
    pub over: bool,
    /// Machines send the small copies the feed wall plays.
    pub thumbs: bool,
    /// Machines measure screen activity on the screen's small copy.
    pub activity: bool,
    /// Machines send a feed at full rate only while it is recorded or may
    /// be shown soon (`warm`).
    pub on_demand: bool,
    /// The contest has started: a code still live lets anyone holding it
    /// enrol, so the page says to revoke it.
    pub started: bool,
    /// [`FAILURES_MAX`] wrong enrolment codes came in the last
    /// [`FAILURE_WINDOW_SECS`], from any contest: someone may be guessing.
    pub guessing: bool,
    /// Every machine: unassigned first, then by hostname.
    pub agents: Vec<AgentView>,
    /// Every team; the page orders them by room and seat as people read them.
    pub teams: Vec<TeamChoice>,
}

#[derive(Debug, Deserialize)]
struct CaptureRow {
    code: Option<String>,
    expires_in_secs: Option<f64>,
    paused: bool,
    after_end: bool,
    thumbs: bool,
    activity: bool,
    on_demand: bool,
}

#[derive(Debug, Deserialize)]
struct Progress {
    started: bool,
    closed: bool,
}

/// Contest `contest_id`'s capture: its code, its switch and every machine.
pub fn read(host: &Host, contest_id: i32) -> Result<CaptureView, SdkError> {
    let row: Option<CaptureRow> = host.db.query_one_with_args(
        "SELECT CASE WHEN code_expires_at > now() THEN code END AS code, \
                CASE WHEN code_expires_at > now() \
                  THEN extract(epoch FROM code_expires_at - now())::float8 END AS expires_in_secs, \
                paused, after_end, thumbs, activity, on_demand \
         FROM studio_capture WHERE contest_id = $1",
        &[Value::from(contest_id)],
    )?;
    let agents: Vec<AgentView> = host.db.query_with_args(
        &format!(
            "WITH plan AS ({PLAN_SQL}) \
             SELECT a.id, a.hostname, a.user_id, u.username, u.display_name, cu.room, cu.seat, \
                a.stopped, extract(epoch FROM now() - a.seen_at)::float8 AS seen_secs_ago, a.report, \
                a.reenrolled_at IS NOT NULL AS reenrolled, a.identity_changed, \
                CASE WHEN here.user_id IS DISTINCT FROM a.user_id \
                  THEN COALESCE(NULLIF(hu.display_name, ''), hu.username) END AS plan_team, \
                CASE WHEN lower(btrim(cu.machine)) <> lower(a.hostname) \
                  THEN NULLIF(btrim(cu.machine), '') END AS plan_machine \
             FROM studio_capture_agent a \
             LEFT JOIN contest_user cu ON cu.contest_id = a.contest_id AND cu.user_id = a.user_id \
             LEFT JOIN \"user\" u ON u.id = cu.user_id AND u.deleted_at IS NULL \
             LEFT JOIN plan here ON here.host = lower(a.hostname) \
             LEFT JOIN \"user\" hu ON hu.id = here.user_id \
             WHERE a.contest_id = $1 \
             ORDER BY (a.user_id IS NOT NULL), lower(a.hostname)"
        ),
        &[Value::from(contest_id)],
    )?;
    let teams: Vec<TeamChoice> = host.db.query_with_args(
        "SELECT cu.user_id, u.username, u.display_name, cu.room, cu.seat \
         FROM contest_user cu JOIN \"user\" u ON u.id = cu.user_id \
         WHERE cu.contest_id = $1 AND u.deleted_at IS NULL \
         ORDER BY u.username",
        &[Value::from(contest_id)],
    )?;
    let progress: Option<Progress> = host.db.query_one_with_args(
        &format!(
            "SELECT {} >= 0 AS started, {} AS closed FROM contest c WHERE c.id = $1",
            broccoli_server_sdk::contest::elapsed_ms_sql("c", "now()"),
            closed_sql("c")
        ),
        &[Value::from(contest_id)],
    )?;
    let (code, code_expires_in_secs, paused, after_end, thumbs, activity, on_demand) = match row {
        Some(row) => (
            row.code,
            row.expires_in_secs,
            row.paused,
            row.after_end,
            row.thumbs,
            row.activity,
            row.on_demand,
        ),
        None => (None, None, false, false, true, false, false),
    };
    Ok(CaptureView {
        code,
        code_expires_in_secs,
        paused,
        after_end,
        over: !after_end && progress.as_ref().is_some_and(|p| p.closed),
        thumbs,
        activity,
        on_demand,
        started: progress.is_some_and(|p| p.started),
        guessing: guessing(host)?,
        agents,
        teams,
    })
}

/// Screen activity over this reads as a team at work: the screen changes
/// this much more than over its own last 10 minutes.
pub const ACTIVITY_THRESHOLD: f64 = 1.1;

#[derive(Debug, Deserialize)]
struct Measuring {
    user_id: i32,
    activity: Option<f64>,
}

/// The teams of contest `contest_id` at work on their screens now, by
/// [`working_of`]; none while the contest does not measure screen activity
/// or sends no small copies.
pub fn working(host: &Host, contest_id: i32) -> Result<Vec<i32>, SdkError> {
    let rows: Vec<Measuring> = host.db.query_with_args(
        "SELECT a.user_id, (a.report->>'activity')::float8 AS activity \
         FROM studio_capture_agent a \
         JOIN studio_capture c ON c.contest_id = a.contest_id \
         WHERE a.contest_id = $1 AND c.activity AND c.thumbs \
           AND a.user_id IS NOT NULL AND NOT a.stopped AND a.reenrolled_at IS NULL \
           AND a.seen_at > now() - make_interval(secs => $2::float8) \
           AND jsonb_typeof(a.report->'activity') = 'number'",
        &[Value::from(contest_id), Value::from(SILENT_SECS)],
    )?;
    Ok(working_of(
        rows.into_iter().map(|row| (row.user_id, row.activity)),
    ))
}

/// The teams, in order, with a machine whose fresh value is over
/// [`ACTIVITY_THRESHOLD`]. A machine with no value counts for nothing,
/// never as zero, and neither does a value that is not a number.
pub fn working_of(values: impl IntoIterator<Item = (i32, Option<f64>)>) -> Vec<i32> {
    let mut teams: Vec<i32> = values
        .into_iter()
        .filter(|(_, value)| value.is_some_and(|v| v.is_finite() && v > ACTIVITY_THRESHOLD))
        .map(|(team, _)| team)
        .collect();
    teams.sort_unstable();
    teams.dedup();
    teams
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_hostname_is_letters_digits_dots_dashes_and_underscores() {
        assert!(valid_hostname("lab-a-01.local"));
        assert!(valid_hostname("PC_17"));
        assert!(!valid_hostname(""));
        assert!(!valid_hostname("lab a"));
        assert!(!valid_hostname("lab/a"));
        assert!(!valid_hostname(&"a".repeat(65)));
    }

    #[test]
    fn a_code_is_twelve_letters_in_three_groups() {
        assert_eq!(
            code_of("0000000000004000").as_deref(),
            Some("0000-0000-0000")
        );
        assert_eq!(
            code_of("ffffffffffff4fff").as_deref(),
            Some("ZZZZ-ZZZZ-ZZZZ")
        );
        assert_eq!(
            code_of("0123456789ab4cdef").as_deref(),
            Some("04HM-ASW9-NF6Y")
        );
        assert_eq!(code_of("0123456789ab"), None);
        assert_eq!(code_of("not hex at all!!!"), None);
    }

    #[test]
    fn a_typed_code_reads_in_any_case_with_or_without_dashes() {
        let stored = Some("7K3M-Q9TD-2XWB".to_string());
        assert_eq!(normalize_code("7K3M-Q9TD-2XWB"), stored);
        assert_eq!(normalize_code("7k3mq9td2xwb"), stored);
        assert_eq!(normalize_code(" 7k3m q9td 2xwb "), stored);
        assert_eq!(
            normalize_code("0O1I-L000-0000").as_deref(),
            Some("0011-1000-0000")
        );
        assert_eq!(normalize_code(""), None);
        assert_eq!(normalize_code("7K3M-Q9TD-2XW"), None);
        assert_eq!(normalize_code("7K3M-Q9TD-2XWU"), None);
        assert_eq!(normalize_code(&"f".repeat(64)), None);
    }

    fn row(
        user: Option<i32>,
        stopped: bool,
        paused: Option<bool>,
        relay: Option<&str>,
    ) -> AgentRow {
        AgentRow {
            contest_id: 7,
            hostname: "lab-01".into(),
            user_id: user,
            username: user.map(|id| format!("team{id}")),
            display_name: user.map(|_| "Team".into()),
            stopped,
            unconfirmed: false,
            over: false,
            paused,
            thumbs: None,
            activity: None,
            on_demand: None,
            relay_url: relay.map(String::from),
            relay_feeds: None,
            program: None,
            preview: None,
            recording_mode: None,
            now_ms: 0,
        }
    }

    fn stored(path: &str, ready: bool) -> StoredFeed {
        StoredFeed {
            path: path.into(),
            ready,
            readers: 0,
            kbps: None,
            up_since_ms: None,
        }
    }

    #[test]
    fn an_agent_captures_only_assigned_unstopped_unpaused_with_a_relay() {
        let relay = Some("http://10.0.0.5:8889");
        let capturing = orders(row(Some(3), false, None, relay), &[]);
        assert_eq!(capturing.idle, None);
        assert_eq!(capturing.cam_path.as_deref(), Some("c7/u3/cam"));
        assert_eq!(capturing.screen_path.as_deref(), Some("c7/u3/screen"));
        assert_eq!(capturing.cam_thumb_path.as_deref(), Some("c7/u3/cam-thumb"));
        assert_eq!(
            capturing.screen_thumb_path.as_deref(),
            Some("c7/u3/screen-thumb")
        );
        assert_eq!(
            capturing.publish_base.as_deref(),
            Some("rtsp://10.0.0.5:8554")
        );
        assert_eq!(capturing.webcam, WEBCAM);
        assert_eq!(capturing.screen, SCREEN);

        // With the small copies off, the feeds themselves still go.
        let plain = orders(
            AgentRow {
                thumbs: Some(false),
                ..row(Some(3), false, None, relay)
            },
            &[],
        );
        assert_eq!(plain.cam_path.as_deref(), Some("c7/u3/cam"));
        assert_eq!(
            (plain.cam_thumb_path, plain.screen_thumb_path),
            (None, None)
        );

        // Screen activity is off unless the contest turns it on, and needs
        // the small copies, since the meter reads the screen's.
        assert!(!capturing.activity);
        let measured = |thumbs, activity| {
            orders(
                AgentRow {
                    thumbs,
                    activity,
                    ..row(Some(3), false, None, relay)
                },
                &[],
            )
            .activity
        };
        assert!(measured(None, Some(true)));
        assert!(!measured(Some(false), Some(true)));
        assert!(!measured(None, Some(false)));

        for (row, idle) in [
            (row(None, false, None, relay), Idle::Unassigned),
            // Over first: nothing else about the machine matters by then.
            (
                AgentRow {
                    over: true,
                    ..row(None, true, Some(true), None)
                },
                Idle::Over,
            ),
            (row(Some(3), true, None, relay), Idle::Stopped),
            (
                AgentRow {
                    unconfirmed: true,
                    ..row(Some(3), false, None, relay)
                },
                Idle::Unconfirmed,
            ),
            (row(Some(3), false, Some(true), relay), Idle::Paused),
            (row(Some(3), false, Some(false), None), Idle::NoRelay),
        ] {
            let orders = orders(row, &[]);
            assert_eq!(orders.idle, Some(idle));
            // An idle agent is told no path and no relay, so it stops.
            assert_eq!((orders.cam_path, orders.screen_path), (None, None));
            assert_eq!(orders.publish_base, None);
        }
    }

    #[test]
    fn an_agent_hears_the_hub_only_with_on_demand_and_small_copies_on() {
        let relay = Some("http://10.0.0.5:8889");
        let hub = |on_demand, thumbs, user| {
            orders(
                AgentRow {
                    on_demand,
                    thumbs,
                    ..row(user, false, None, relay)
                },
                &[],
            )
            .hub
        };
        assert_eq!(
            hub(Some(true), None, Some(3)).as_deref(),
            Some("http://10.0.0.5:8890")
        );
        assert_eq!(hub(None, None, Some(3)), None);
        assert_eq!(hub(Some(false), None, Some(3)), None);
        // Without small copies a cold feed would show nothing: everything
        // goes full.
        assert_eq!(hub(Some(true), Some(false), Some(3)), None);
        // An idle machine sends nothing at all.
        assert_eq!(hub(Some(true), None, None), None);
    }

    #[test]
    fn a_lost_small_copy_comes_back_only_while_its_team_is_off_air() {
        let relay = Some("http://10.0.0.5:8889");
        let feeds = [
            stored("c7/u3/cam", true),
            stored("c7/u3/cam-thumb", false),
            stored("c7/u3/screen", true),
            stored("c7/u3/screen-thumb", true),
            // Another team's, and a feed that is down with its copy.
            stored("c7/u4/cam", true),
            stored("c7/u4/cam-thumb", false),
            stored("c7/u3/screen-thumb-x", false),
        ];
        assert_eq!(respawn_for(7, 3, &feeds, false), vec!["cam".to_string()]);
        assert!(respawn_for(7, 3, &feeds, true).is_empty());
        // A copy never published, or a feed itself down, is not "lost".
        assert!(respawn_for(7, 3, &[stored("c7/u3/cam", true)], false).is_empty());
        assert!(
            respawn_for(
                7,
                3,
                &[stored("c7/u3/cam", false), stored("c7/u3/cam-thumb", false)],
                false
            )
            .is_empty()
        );

        let off_air = orders(
            AgentRow {
                program: Some(json!({ "scene": "board", "params": {} })),
                preview: Some(json!({ "scene": "team", "params": { "team": 4 } })),
                ..row(Some(3), false, None, relay)
            },
            &feeds,
        );
        assert_eq!(off_air.respawn, vec!["cam".to_string()]);
        for shot in [
            json!({ "scene": "team", "params": { "team": 3 } }),
            json!({ "scene": "team", "params": { "team": "3" } }),
            json!({ "scene": "split", "params": { "teams": [5, 3] } }),
        ] {
            let on_air = orders(
                AgentRow {
                    program: Some(shot.clone()),
                    ..row(Some(3), false, None, relay)
                },
                &feeds,
            );
            assert!(on_air.respawn.is_empty(), "{shot}");
            let in_preview = orders(
                AgentRow {
                    preview: Some(shot),
                    ..row(Some(3), false, None, relay)
                },
                &feeds,
            );
            assert!(in_preview.respawn.is_empty());
        }
        // With the small copies off, nothing is brought back.
        let plain = orders(
            AgentRow {
                thumbs: Some(false),
                ..row(Some(3), false, None, relay)
            },
            &feeds,
        );
        assert!(plain.respawn.is_empty());
    }

    #[test]
    fn a_report_is_cut_to_what_is_kept() {
        let report = AgentReport {
            cameras: (0..20).map(|n| format!("{}{n}", "c".repeat(200))).collect(),
            last_error: Some(format!("  {}  ", "e".repeat(500))),
            version: "v".repeat(100),
            ..AgentReport::default()
        }
        .trimmed();
        assert_eq!(report.cameras.len(), CAMERAS_MAX);
        assert!(report.cameras.iter().all(|c| c.chars().count() == NAME_MAX));
        assert_eq!(report.last_error.unwrap().chars().count(), ERROR_MAX);
        assert_eq!(report.version.len(), VERSION_MAX);
        let blank = AgentReport {
            last_error: Some("   ".into()),
            ..AgentReport::default()
        };
        assert_eq!(blank.trimmed().last_error, None);
        let activity = |value: Option<f64>| {
            AgentReport {
                activity: value,
                ..AgentReport::default()
            }
            .trimmed()
            .activity
        };
        assert_eq!(activity(Some(2.5)), Some(2.5));
        assert_eq!(activity(Some(1e9)), Some(ACTIVITY_MAX));
        assert_eq!(activity(Some(-1.0)), Some(0.0));
        assert_eq!(activity(Some(f64::NAN)), None);
        assert_eq!(activity(None), None);
    }

    #[test]
    fn a_report_stored_before_rates_lists_with_none() {
        // A row as the list reads it, its report stored by an older agent.
        let row = json!({
            "id": 1, "hostname": "lab-a-01", "user_id": null, "username": null,
            "display_name": null, "room": null, "seat": null, "stopped": false,
            "seen_secs_ago": 900.0, "reenrolled": false, "identity_changed": false,
            "report": {"cameras": [], "screen": true, "cam_running": true,
                       "screen_running": true, "restarts": 0, "version": "0.1.0"},
        });
        let view: AgentView = serde_json::from_value(row).unwrap();
        let listed = serde_json::to_value(&view).unwrap();
        assert_eq!(listed["report"]["rates"], json!([]));
        assert_eq!(listed["report"]["cpu_busy"], Value::Null);
    }

    #[test]
    fn rates_keep_the_two_feeds_and_sane_numbers() {
        let rate = |feed: &str, fps: f64, want: u32| FeedRate {
            feed: feed.into(),
            fps,
            want,
        };
        let report = AgentReport {
            rates: vec![
                rate("cam", 9.9, 30),
                rate("mic", 1.0, 30),
                rate("screen", f64::NAN, 5),
                rate("screen", 1e9, 5),
                rate("cam", 30.0, 0),
                rate("cam", 1.0, 30),
            ],
            cpu_busy: Some(1.7),
            ..AgentReport::default()
        }
        .trimmed();
        assert_eq!(
            report.rates,
            vec![rate("cam", 9.9, 30), rate("screen", f64::from(FPS_MAX), 5)]
        );
        assert_eq!(report.cpu_busy, Some(1.0));
        let busy = |value| {
            AgentReport {
                cpu_busy: Some(value),
                ..AgentReport::default()
            }
            .trimmed()
            .cpu_busy
        };
        assert_eq!(busy(f64::INFINITY), None);
        assert_eq!(busy(-0.5), Some(0.0));
    }

    #[test]
    fn a_team_is_at_work_only_over_the_threshold_on_some_machine() {
        assert_eq!(
            working_of([
                (12, Some(0.4)),
                (12, Some(1.8)),
                (11, Some(2.5)),
                (13, Some(ACTIVITY_THRESHOLD)),
                (14, None),
                (15, Some(f64::NAN)),
                (16, Some(f64::INFINITY)),
                (17, Some(0.0)),
                (11, Some(9.0)),
            ]),
            vec![11, 12]
        );
        assert!(working_of([]).is_empty());
    }
}
