//! The media relay's side of studio: the feed tokens a broadcast key trades
//! for the right to watch team feeds, the relay's own config, and the check
//! the relay asks before every publish and read.
//!
//! Plugins have no randomness or HMAC, so a token or secret is two random
//! UUIDs from the database, and only its SHA-256 is kept. A token is a row:
//! it expires on the database clock and is checked by one lookup.

use broccoli_server_sdk::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use crate::recording::Keep;

/// How long a feed token reads team feeds; the overlay asks for a new one
/// well before.
pub const READ_TOKEN_SECS: i64 = 600;

/// How long a playback token plays one team's recordings: a token is
/// checked when each request starts, so a long play runs past it, and a
/// seek after it asks for a new one.
pub const PLAYBACK_TOKEN_SECS: i64 = 600;

/// How long a replay token plays: the replay on air asks for its clip at
/// once.
pub const REPLAY_TOKEN_SECS: i64 = 60;

/// The longest clip a replay token plays, in seconds.
pub const REPLAY_MAX_SECS: f64 = 15.0;

/// How far back a replay token's clip may start, in seconds, by the relay's
/// clock as its last report placed it against the database's: the replays
/// recording keeps ten minutes, and a minute covers the report's travel and
/// drift.
pub const REPLAY_BACK_SECS: i64 = 11 * 60;

/// The viewer a replay is logged under among who opened which team's
/// recordings.
pub const REPLAY_VIEWER: &str = "replay";

/// SQL for a new random secret: the hex digits of two random UUIDs.
pub(crate) const NEW_SECRET_SQL: &str =
    "replace(gen_random_uuid()::text || gen_random_uuid()::text, '-', '')";

/// The SQL hash of a secret held in parameter `$n`.
pub(crate) fn hash_of(n: usize) -> String {
    format!("encode(sha256(convert_to(${n}, 'UTF8')), 'hex')")
}

#[derive(Deserialize)]
struct Issued {
    token: String,
}

/// A new random secret. Read apart from the write that keeps its hash,
/// since the host runs a query as a `SELECT` and a write cannot answer one.
pub(crate) fn new_secret(host: &Host) -> Result<String, SdkError> {
    let issued: Option<Issued> = host
        .db
        .query_one(&format!("SELECT {NEW_SECRET_SQL} AS token"))?;
    issued
        .map(|i| i.token)
        .ok_or_else(|| SdkError::Other("the database made no secret".into()))
}

/// A new feed token for contest `contest_id`'s team feeds, valid for
/// [`READ_TOKEN_SECS`]. Tokens past their time are cleared as it is made.
pub fn issue_read_token(host: &Host, contest_id: i32) -> Result<String, SdkError> {
    issue_token(host, contest_id, "read")
}

/// A new feed token for contest `contest_id`'s webcams only, valid for
/// [`READ_TOKEN_SECS`]: what a screen in public view is given while teams'
/// screens may not be shown there.
pub fn issue_cams_token(host: &Host, contest_id: i32) -> Result<String, SdkError> {
    issue_token(host, contest_id, "cams")
}

fn issue_token(host: &Host, contest_id: i32, kind: &str) -> Result<String, SdkError> {
    host.db
        .execute("DELETE FROM studio_feed_token WHERE expires_at < now()")?;
    let token = new_secret(host)?;
    host.db.execute_with_args(
        &format!(
            "INSERT INTO studio_feed_token (token_hash, contest_id, kind, expires_at) \
             VALUES ({}, $2, $4, now() + make_interval(secs => $3::double precision))",
            hash_of(1)
        ),
        &[
            Value::from(token.as_str()),
            Value::from(contest_id),
            Value::from(READ_TOKEN_SECS),
            Value::from(kind),
        ],
    )?;
    Ok(token)
}

/// A new playback token for team `user_id`'s recordings in contest
/// `contest_id`, valid for [`PLAYBACK_TOKEN_SECS`], logged with `viewer`
/// for staff to see who opened which team's footage.
pub fn issue_playback_token(
    host: &Host,
    contest_id: i32,
    user_id: i32,
    viewer: &str,
) -> Result<String, SdkError> {
    host.db
        .execute("DELETE FROM studio_feed_token WHERE expires_at < now()")?;
    let token = new_secret(host)?;
    host.db.execute_with_args(
        &format!(
            "INSERT INTO studio_feed_token (token_hash, contest_id, kind, user_id, expires_at) \
             VALUES ({}, $2, 'playback', $3, now() + make_interval(secs => $4::double precision))",
            hash_of(1)
        ),
        &[
            Value::from(token.as_str()),
            Value::from(contest_id),
            Value::from(user_id),
            Value::from(PLAYBACK_TOKEN_SECS),
        ],
    )?;
    host.db.execute_with_args(
        "INSERT INTO studio_playback_log (contest_id, user_id, viewer, issued_at) \
         VALUES ($1, $2, $3, now())",
        &[
            Value::from(contest_id),
            Value::from(user_id),
            Value::from(viewer),
        ],
    )?;
    Ok(token)
}

/// A new replay token for team `user_id`'s webcam recording in contest
/// `contest_id`, valid for [`REPLAY_TOKEN_SECS`]: the relay lets it play at
/// most [`REPLAY_MAX_SECS`] from the last [`REPLAY_BACK_SECS`], and nothing
/// else (`allows`). Logged as a [`REPLAY_VIEWER`] playback.
pub fn issue_replay_token(host: &Host, contest_id: i32, user_id: i32) -> Result<String, SdkError> {
    host.db
        .execute("DELETE FROM studio_feed_token WHERE expires_at < now()")?;
    let token = new_secret(host)?;
    host.db.execute_with_args(
        &format!(
            "INSERT INTO studio_feed_token (token_hash, contest_id, kind, user_id, expires_at) \
             VALUES ({}, $2, 'replay', $3, now() + make_interval(secs => $4::double precision))",
            hash_of(1)
        ),
        &[
            Value::from(token.as_str()),
            Value::from(contest_id),
            Value::from(user_id),
            Value::from(REPLAY_TOKEN_SECS),
        ],
    )?;
    host.db.execute_with_args(
        "INSERT INTO studio_playback_log (contest_id, user_id, viewer, issued_at) \
         VALUES ($1, $2, $3, now())",
        &[
            Value::from(contest_id),
            Value::from(user_id),
            Value::from(REPLAY_VIEWER),
        ],
    )?;
    Ok(token)
}

/// What a playback request asks for, from its query: a listing of the
/// recording (`/list`, no start), or a clip from `start_ms` (epoch
/// milliseconds, from the RFC 3339 time the relay's clock reads) for
/// `duration` seconds (`/get`). None for a query that names one without the
/// other, a start that is no RFC 3339 time, or a duration that is no number.
#[derive(Debug, PartialEq)]
pub enum PlaybackAsk {
    List,
    Clip { start_ms: i64, duration: f64 },
}

pub fn playback_ask(query: &str) -> Option<PlaybackAsk> {
    let field = |name: &str| {
        query.split('&').find_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            (key == name).then(|| percent_decode(value))
        })
    };
    match (field("start"), field("duration")) {
        (None, None) => Some(PlaybackAsk::List),
        (Some(Some(start)), Some(Some(duration))) => {
            let duration: f64 = duration.trim_end_matches('s').parse().ok()?;
            let start_ms = rfc3339_ms(&start)?;
            Some(PlaybackAsk::Clip { start_ms, duration })
        }
        _ => None,
    }
}

/// The RFC 3339 time `text` (`2026-12-18T20:00:01.5Z`, `...+08:00`) in
/// epoch milliseconds; none for anything else, a day the month lacks
/// included, so no such text reaches the database.
pub fn rfc3339_ms(text: &str) -> Option<i64> {
    let digits = |part: &str| -> Option<i64> {
        (!part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.parse().ok())
            .flatten()
    };
    let (date, rest) = text.split_once(['T', 't', ' '])?;
    let mut ymd = date.split('-');
    let (year, month, day) = (ymd.next()?, ymd.next()?, ymd.next()?);
    if ymd.next().is_some() || year.len() != 4 || month.len() != 2 || day.len() != 2 {
        return None;
    }
    let (year, month, day) = (digits(year)?, digits(month)?, digits(day)?);
    let (clock, offset_ms) = if let Some(clock) = rest.strip_suffix(['Z', 'z']) {
        (clock, 0)
    } else {
        let at = rest.rfind(['+', '-'])?;
        let (clock, offset) = rest.split_at(at);
        let (sign, offset) = offset.split_at(1);
        let (hours, minutes) = offset.split_once(':')?;
        if hours.len() != 2 || minutes.len() != 2 {
            return None;
        }
        let (hours, minutes) = (digits(hours)?, digits(minutes)?);
        if hours > 23 || minutes > 59 {
            return None;
        }
        let ms = (hours * 60 + minutes) * 60_000;
        (clock, if sign == "-" { -ms } else { ms })
    };
    let (whole, fraction) = clock.split_once('.').unwrap_or((clock, ""));
    let mut hms = whole.split(':');
    let (hour, minute, second) = (hms.next()?, hms.next()?, hms.next()?);
    if hms.next().is_some() || [hour, minute, second].iter().any(|part| part.len() != 2) {
        return None;
    }
    let (hour, minute, second) = (digits(hour)?, digits(minute)?, digits(second)?);
    let millis = match fraction {
        "" if !clock.contains('.') => 0,
        _ => {
            let fraction = fraction.get(..fraction.len().min(3))?;
            digits(fraction)? * 10_i64.pow(3 - fraction.len() as u32)
        }
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days_in = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1..=12).contains(&month)
        || day < 1
        || day > days_in[(month - 1) as usize]
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    // Days from 1970-01-01 to the date, by the proleptic Gregorian calendar.
    let (y, m) = if month <= 2 {
        (year - 1, month + 9)
    } else {
        (year, month - 3)
    };
    let era = y.div_euclid(400);
    let of_era = y - era * 400;
    let of_year = (153 * m + 2) / 5 + day - 1;
    let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    let days = era * 146_097 + of_cycle - 719_468;
    Some(((days * 24 + hour) * 60 + minute) * 60_000 + second * 1000 + millis - offset_ms)
}

/// `text` with `%XX` escapes and `+` decoded; none when an escape is not
/// one or the bytes are not UTF-8.
fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// Whether a replay token's playback asks within its limits: a listing of
/// the team's webcam, or a clip of it no longer than [`REPLAY_MAX_SECS`].
/// The clip's start is checked against [`REPLAY_BACK_SECS`] by the
/// database, which reads the time.
fn replay_asks_within(kind: &str, ask: &PlaybackAsk) -> bool {
    kind == "cam"
        && match ask {
            PlaybackAsk::List => true,
            PlaybackAsk::Clip { duration, .. } => *duration > 0.0 && *duration <= REPLAY_MAX_SECS,
        }
}

/// How long after a relay's last report another relay starting for the
/// same contest is refused, unless it takes over: the relay reports every
/// 2 seconds, so a relay silent this long is gone.
pub const RELAY_QUIET_SECS: i64 = 10;

/// A new secret for contest `contest_id`'s relay, replacing any before it:
/// the relay's sign-in check answers only for the newest. `None` while
/// another relay of the contest was heard in the last [`RELAY_QUIET_SECS`],
/// unless `take_over`, so a second relay never silently locks out the
/// first.
pub fn rotate_relay_secret(
    host: &Host,
    contest_id: i32,
    take_over: bool,
    instance: Option<&str>,
) -> Result<Option<String>, SdkError> {
    let secret = new_secret(host)?;
    // The running relay's own instance, restarted, comes back at once.
    let rotated = host.db.execute_with_args(
        &format!(
            "INSERT INTO studio_feed (contest_id, relay_url, changed_at, changed_by, \
                                      relay_secret_hash, relay_seen_at, relay_instance) \
             VALUES ($2, NULL, now(), 'relay', {}, now(), $5) \
             ON CONFLICT (contest_id) DO UPDATE \
               SET relay_secret_hash = EXCLUDED.relay_secret_hash, \
                   relay_seen_at = EXCLUDED.relay_seen_at, \
                   relay_instance = EXCLUDED.relay_instance \
             WHERE $3 OR studio_feed.relay_secret_hash IS NULL \
                OR studio_feed.relay_seen_at IS NULL \
                OR studio_feed.relay_seen_at < now() - make_interval(secs => $4::double precision) \
                OR studio_feed.relay_instance = $5",
            hash_of(1)
        ),
        &[
            Value::from(secret.as_str()),
            Value::from(contest_id),
            Value::from(take_over),
            Value::from(RELAY_QUIET_SECS),
            instance.map_or(Value::Null, Value::from),
        ],
    )?;
    Ok((rotated > 0).then_some(secret))
}

/// The longest relay instance id kept.
pub const INSTANCE_MAX: usize = 64;

/// A relay's instance id, the same across its restarts on one machine:
/// 16 to [`INSTANCE_MAX`] lowercase letters and digits, else none.
pub fn instance_of(value: Option<&str>) -> Option<&str> {
    value.filter(|v| {
        (16..=INSTANCE_MAX).contains(&v.len())
            && v.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    })
}

/// One feed as the relay last saw it.
#[derive(Debug, Deserialize, Serialize, PartialEq)]
pub struct FeedReport {
    /// The feed's path on the relay.
    pub path: String,
    /// Whether a team publishes it now.
    pub ready: bool,
    /// How many clients read it.
    pub readers: u32,
    /// Bytes received since it was published.
    pub bytes_received: u64,
    /// How long it has been up without a break, in seconds by the relay's
    /// clock; none from a relay older than replays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_secs: Option<f64>,
}

/// What the relay reports every 2 seconds.
#[derive(Debug, Deserialize)]
pub struct RelayReport {
    /// The relay's clock as it sent the report, epoch milliseconds. Only its
    /// distance from the server's is kept, which places a moment the server
    /// timed in what the relay recorded.
    pub now_ms: i64,
    pub feeds: Vec<FeedReport>,
    /// The relay machine's own IPv4 addresses on the lab network, which
    /// the setup page offers as the relay's address.
    #[serde(default)]
    pub addresses: Vec<String>,
    /// The relay machine's name, for staff to find it by.
    #[serde(default)]
    pub hostname: String,
    /// The disk the recordings are on; none from a relay that cannot read
    /// it.
    #[serde(default)]
    pub disk: Option<crate::recording::DiskReport>,
    /// The delete studio asked for, once the relay carried it out.
    #[serde(default)]
    pub deleted: Option<String>,
    /// The replay clips the team machines sent it.
    #[serde(default)]
    pub clips: Vec<ClipReport>,
}

impl RelayReport {
    /// What staff find the relay machine by: its name, else its address.
    pub fn name(&self) -> String {
        let hostname = self.hostname.trim();
        let name = if hostname.is_empty() {
            self.addresses.first().map_or("", String::as_str)
        } else {
            hostname
        };
        name.chars().take(crate::capture::HOSTNAME_MAX).collect()
    }
}

/// What came of a clip the relay asked a team's machine for.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct ClipReport {
    pub user_id: i32,
    /// The verdict it shows, epoch milliseconds: its name.
    pub verdict_at_ms: i64,
    /// The machine had it; false when it did not.
    pub ready: bool,
}

/// The most clips one report keeps: a set names three at most, the replay
/// on air, the one in preview and the one offered.
pub const REPORT_CLIPS_MAX: usize = 16;

/// Keeps the clips contest `contest_id`'s relay reports, and says whether
/// they changed.
pub fn record_clips(host: &Host, contest_id: i32, clips: &[ClipReport]) -> Result<bool, SdkError> {
    let clips = serde_json::to_string(&clips[..clips.len().min(REPORT_CLIPS_MAX)])
        .map_err(|e| SdkError::Other(format!("the relay's clips: {e}")))?;
    let changed = host.db.execute_with_args(
        "UPDATE studio_feed SET relay_clips = $2::jsonb \
         WHERE contest_id = $1 AND COALESCE(relay_clips, '[]'::jsonb) <> $2::jsonb",
        &[Value::from(contest_id), Value::from(clips)],
    )?;
    Ok(changed > 0)
}

/// The port the relay serves WHEP on.
pub const WHEP_PORT: u16 = 8889;

/// The port capture agents publish to over RTSP.
pub const RTSP_PORT: u16 = 8554;

/// The port the relay serves its recordings on.
pub const PLAYBACK_PORT: u16 = 9996;

/// Where capture agents publish on the relay at `relay_url` (its WHEP
/// address): the same machine's RTSP port, such as `rtsp://10.0.0.5:8554`.
pub fn rtsp_base(relay_url: &str) -> Option<String> {
    Some(format!("rtsp://{}:{RTSP_PORT}", relay_host(relay_url)?))
}

/// Where staff play recordings from the relay at `relay_url` (its WHEP
/// address): the same machine's playback port, such as
/// `http://10.0.0.5:9996`.
pub fn playback_base(relay_url: &str) -> Option<String> {
    Some(format!("http://{}:{PLAYBACK_PORT}", relay_host(relay_url)?))
}

/// The port the relay's order hub listens on: capture agents hold a long
/// poll there for which feeds to send at full rate.
pub const HUB_PORT: u16 = 8890;

/// Where capture agents hear their orders on the relay at `relay_url` (its
/// WHEP address): the same machine's hub port, such as
/// `http://10.0.0.5:8890`.
pub fn hub_base(relay_url: &str) -> Option<String> {
    Some(format!("http://{}:{HUB_PORT}", relay_host(relay_url)?))
}

/// The host of `relay_url`, an IPv6 address in brackets.
fn relay_host(relay_url: &str) -> Option<String> {
    let rest = relay_url
        .strip_prefix("http://")
        .or_else(|| relay_url.strip_prefix("https://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = if let Some(v6) = authority.strip_prefix('[') {
        format!("[{}]", v6.split(']').next()?)
    } else {
        authority.split(':').next()?.to_string()
    };
    if host.is_empty() || host == "[]" {
        return None;
    }
    Some(host)
}

/// The most addresses kept from one report.
pub const REPORT_ADDRESSES_MAX: usize = 8;

/// The relay's WHEP addresses from the IPv4 addresses it reported, such as
/// `http://10.0.0.5:8889`. What is not an IPv4 address is dropped.
pub fn relay_urls(addresses: &[String]) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    for address in addresses {
        let Ok(ip) = address.trim().parse::<std::net::Ipv4Addr>() else {
            continue;
        };
        let url = format!("http://{ip}:{WHEP_PORT}");
        if !urls.contains(&url) {
            urls.push(url);
        }
        if urls.len() == REPORT_ADDRESSES_MAX {
            break;
        }
    }
    urls
}

/// The most feeds one report holds: every kind of feed from every machine a
/// contest enrols. Such a report is about 600 kB, well within the 2 MiB the
/// server takes of a JSON body.
pub const REPORT_FEEDS_MAX: usize = crate::capture::AGENTS_MAX as usize * FEED_KINDS.len();

#[derive(Deserialize)]
struct ContestRow {
    contest_id: i32,
}

/// Records `report` from the relay holding `secret`, answering its
/// contest. None when `secret` is not the current one: another relay took
/// over, and this one stops.
pub fn record_report(
    host: &Host,
    secret: &str,
    report: &RelayReport,
) -> Result<Option<i32>, SdkError> {
    if secret.is_empty() {
        return Ok(None);
    }
    let feeds = serde_json::to_value(&report.feeds)
        .map_err(|e| SdkError::Other(format!("the relay report: {e}")))?;
    let addresses = Value::from(relay_urls(&report.addresses)).to_string();
    // Each feed keeps its bitrate since the last report, from the bytes it
    // received in between, on the database clock, and since when it has
    // been up: the relay's word for how long, or else since the first
    // report that found it up after one that did not. A feed published once
    // stays listed, as down, after the relay stops listing it: MediaMTX
    // forgets a path its publisher left, and a restarted relay never knew
    // it, yet staff must still see that it went down.
    let recorded = host.db.execute_with_args(
        &format!(
            "UPDATE studio_feed f SET relay_seen_at = now(), relay_addresses = $3::jsonb, \
             relay_ahead_ms = $5::bigint - (extract(epoch FROM now()) * 1000)::bigint, \
             relay_feeds = COALESCE(( \
               SELECT jsonb_agg(feed) FROM ( \
                 SELECT n.v || jsonb_build_object('kbps', \
                   CASE WHEN o.v IS NOT NULL AND f.relay_seen_at < now() \
                         AND (n.v->>'bytes_received')::numeric >= (o.v->>'bytes_received')::numeric \
                   THEN round(((n.v->>'bytes_received')::numeric - (o.v->>'bytes_received')::numeric) \
                              * 8 / 1000 / extract(epoch FROM now() - f.relay_seen_at)) END, \
                   'up_since_ms', CASE WHEN (n.v->>'ready')::boolean THEN \
                     CASE WHEN n.v->>'ready_secs' IS NOT NULL \
                          THEN round(extract(epoch FROM now()) * 1000 \
                                     - (n.v->>'ready_secs')::float8 * 1000)::bigint \
                          WHEN (o.v->>'ready')::boolean AND o.v->>'up_since_ms' IS NOT NULL \
                          THEN (o.v->>'up_since_ms')::bigint \
                          ELSE round(extract(epoch FROM now()) * 1000)::bigint END \
                   END) AS feed \
                 FROM jsonb_array_elements($2::jsonb) n(v) \
                 LEFT JOIN jsonb_array_elements(COALESCE(f.relay_feeds, '[]'::jsonb)) o(v) \
                   ON o.v->>'path' = n.v->>'path' \
                 UNION ALL \
                 SELECT o.v || jsonb_build_object('ready', false, 'readers', 0, 'kbps', NULL, \
                                                  'up_since_ms', NULL) \
                 FROM jsonb_array_elements(COALESCE(f.relay_feeds, '[]'::jsonb)) o(v) \
                 WHERE NOT EXISTS (SELECT 1 FROM jsonb_array_elements($2::jsonb) n(v) \
                                   WHERE n.v->>'path' = o.v->>'path') \
                 LIMIT $4) kept), '[]'::jsonb) \
             WHERE f.relay_secret_hash = {}",
            hash_of(1)
        ),
        &[
            Value::from(secret),
            Value::from(feeds.to_string()),
            Value::from(addresses),
            Value::from(REPORT_FEEDS_MAX as i64),
            Value::from(report.now_ms),
        ],
    )?;
    if recorded == 0 {
        return Ok(None);
    }
    let row: Option<ContestRow> = host.db.query_one_with_args(
        &format!(
            "SELECT contest_id FROM studio_feed WHERE relay_secret_hash = {}",
            hash_of(1)
        ),
        &[Value::from(secret)],
    )?;
    Ok(row.map(|row| row.contest_id))
}

/// The contest of the relay holding `secret`; none when it is not the
/// current one.
pub fn contest_of(host: &Host, secret: &str) -> Result<Option<i32>, SdkError> {
    if secret.is_empty() {
        return Ok(None);
    }
    let row: Option<ContestRow> = host.db.query_one_with_args(
        &format!(
            "SELECT contest_id FROM studio_feed WHERE relay_secret_hash = {}",
            hash_of(1)
        ),
        &[Value::from(secret)],
    )?;
    Ok(row.map(|row| row.contest_id))
}

/// How one team feed stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, PartialOrd, Ord)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum FeedState {
    /// Published once and not now.
    Down,
    /// Never published.
    Never,
    /// Not sent at full rate now, while its small copy is: with on-demand
    /// feeds on, a feed nobody may show soon goes cold, and warms when asked.
    Cold,
    /// Published now.
    Up,
}

/// One team feed, as the setup page shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FeedStatus {
    pub state: FeedState,
    pub readers: u32,
    /// Kilobits a second since the relay's last report.
    pub kbps: Option<u64>,
}

impl FeedStatus {
    const NEVER: Self = Self {
        state: FeedState::Never,
        readers: 0,
        kbps: None,
    };
}

/// A team and its two feeds.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TeamFeedStatus {
    pub user_id: i32,
    pub username: String,
    pub display_name: String,
    pub room: Option<String>,
    pub seat: Option<String>,
    pub cam: FeedStatus,
    pub screen: FeedStatus,
    /// The small copies the console's feed wall plays.
    pub cam_thumb: FeedStatus,
    pub screen_thumb: FeedStatus,
}

impl TeamFeedStatus {
    /// The worse of its two feeds: a team with a feed down sorts first.
    fn worst(&self) -> FeedState {
        self.cam.state.min(self.screen.state)
    }
}

/// The relay as the setup page shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct RelayStatus {
    /// Seconds since the relay last reported; `None` before its first.
    pub heard_secs_ago: Option<f64>,
    /// The WHEP addresses the relay machine reported for itself.
    pub addresses: Vec<String>,
    /// Feeds up, out of a webcam and a screen for each team.
    pub up: usize,
    pub expected: usize,
    /// Every team, the ones with a feed down first, then those never seen,
    /// then by room, seat and username.
    pub teams: Vec<TeamFeedStatus>,
}

/// What studio answers a relay's report: how its feeds stand against the
/// teams registered, so its heartbeat says so.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReportAnswer {
    pub up: usize,
    pub expected: usize,
    /// More than a tenth of the expected feeds dropped: published once and
    /// not now. Feeds never published do not count, so a relay waiting for
    /// teams to start is not degraded.
    pub degraded: bool,
    /// Feeds published now that no machine may publish: its machine was
    /// stopped, paused, given another team or forgotten. The relay drops
    /// their publishers, so staff stopping a machine takes its feeds off at
    /// once, not at its next beat, even from an agent that does not obey.
    pub drop: Vec<String>,
    /// What it records now, and what it deletes.
    pub record: Option<crate::recording::RecordAnswer>,
    /// Which feeds each machine sends at full rate, for the order hub; none
    /// when the set could not be read, and the relay keeps the one it has.
    pub warm: Option<crate::warm::WarmSet>,
}

/// The paths among `feeds` that are published now but whose team in
/// contest `contest_id` is not in `allowed`, the teams a machine may
/// currently publish for.
pub fn to_drop(feeds: &[FeedReport], contest_id: i32, allowed: &[i32]) -> Vec<String> {
    feeds
        .iter()
        .filter(|feed| feed.ready)
        .filter(|feed| {
            feed_path(&feed.path).is_some_and(|path| {
                path.contest_id == contest_id && !allowed.contains(&path.user_id)
            })
        })
        .map(|feed| feed.path.clone())
        .collect()
}

impl RelayStatus {
    pub fn answer(&self) -> ReportAnswer {
        let down = self
            .teams
            .iter()
            .flat_map(|team| [team.cam.state, team.screen.state])
            .filter(|state| *state == FeedState::Down)
            .count();
        ReportAnswer {
            up: self.up,
            expected: self.expected,
            degraded: down * 10 > self.expected,
            drop: Vec::new(),
            record: None,
            warm: None,
        }
    }
}

/// A team as the contest registers it.
#[derive(Debug, Clone, Deserialize)]
pub struct Team {
    pub user_id: i32,
    pub username: String,
    pub display_name: String,
    pub room: Option<String>,
    pub seat: Option<String>,
}

/// One feed as studio stored the relay's last report of it.
#[derive(Debug, Clone, Deserialize)]
pub struct StoredFeed {
    pub path: String,
    pub ready: bool,
    pub readers: u32,
    #[serde(default)]
    pub kbps: Option<u64>,
    /// Since when it has been up without a break, epoch milliseconds on
    /// the server's clock, while it is up.
    #[serde(default)]
    pub up_since_ms: Option<i64>,
}

/// Contest `contest_id`'s teams with their feeds as `feeds` last reported
/// them. A feed stored but not ready is down; one never stored was never
/// published. With `on_demand`, a webcam or screen not up while its small
/// copy is up is cold, not down: its machine sends it when it may be shown.
pub fn relay_status(
    contest_id: i32,
    teams: Vec<Team>,
    feeds: &[StoredFeed],
    heard_secs_ago: Option<f64>,
    addresses: Vec<String>,
    ordered: Option<&BTreeMap<i32, crate::warm::OrderedFor>>,
) -> RelayStatus {
    let status = |user_id: i32, kind: &str| {
        feeds
            .iter()
            .find(|feed| {
                feed_path(&feed.path).is_some_and(|path| {
                    path.contest_id == contest_id && path.user_id == user_id && path.kind == kind
                })
            })
            .map_or(FeedStatus::NEVER, |feed| FeedStatus {
                state: if feed.ready {
                    FeedState::Up
                } else {
                    FeedState::Down
                },
                readers: feed.readers,
                kbps: feed.kbps.filter(|_| feed.ready),
            })
    };
    // With on-demand on, a full feed that is not up while its small copy
    // is reads as cold when the set does not order it full, or ordered it
    // full less than [`crate::warm::WARMING_SECS`] ago; past that it failed
    // and reads as down, whether or not it ever came up.
    let full = |user_id: i32, kind: &str| {
        let feed = status(user_id, kind);
        let Some(ordered) = ordered else {
            return feed;
        };
        if feed.state == FeedState::Up
            || status(user_id, &format!("{kind}-thumb")).state != FeedState::Up
        {
            return feed;
        }
        let since = ordered.get(&user_id).and_then(|o| match kind {
            "cam" => o.cam,
            _ => o.screen,
        });
        let state = if since.is_none_or(|secs| secs < crate::warm::WARMING_SECS) {
            FeedState::Cold
        } else {
            FeedState::Down
        };
        FeedStatus { state, ..feed }
    };
    let mut teams: Vec<TeamFeedStatus> = teams
        .into_iter()
        .map(|team| TeamFeedStatus {
            cam: full(team.user_id, "cam"),
            screen: full(team.user_id, "screen"),
            cam_thumb: status(team.user_id, "cam-thumb"),
            screen_thumb: status(team.user_id, "screen-thumb"),
            user_id: team.user_id,
            username: team.username,
            display_name: team.display_name,
            room: team.room,
            seat: team.seat,
        })
        .collect();
    teams.sort_by(|a, b| {
        (a.worst(), &a.room, &a.seat, &a.username).cmp(&(b.worst(), &b.room, &b.seat, &b.username))
    });
    let up = teams
        .iter()
        .flat_map(|team| [team.cam.state, team.screen.state])
        .filter(|state| *state == FeedState::Up)
        .count();
    RelayStatus {
        heard_secs_ago,
        addresses,
        up,
        expected: teams.len() * 2,
        teams,
    }
}

#[derive(Deserialize)]
struct RelayRow {
    heard_secs_ago: Option<f64>,
    feeds: Option<Value>,
    addresses: Option<Vec<String>>,
}

/// Contest `contest_id`'s relay and every registered team's feeds.
pub fn read_relay_status(host: &Host, contest_id: i32) -> Result<RelayStatus, SdkError> {
    let row: Option<RelayRow> = host.db.query_one_with_args(
        "SELECT extract(epoch FROM now() - relay_seen_at)::float8 AS heard_secs_ago, \
                relay_feeds AS feeds, relay_addresses AS addresses \
         FROM studio_feed WHERE contest_id = $1 AND relay_secret_hash IS NOT NULL",
        &[Value::from(contest_id)],
    )?;
    let (heard_secs_ago, feeds, addresses) = match row {
        Some(row) => (row.heard_secs_ago, row.feeds, row.addresses),
        None => (None, None, None),
    };
    let feeds: Vec<StoredFeed> = match feeds {
        Some(feeds) => serde_json::from_value(feeds)
            .map_err(|e| SdkError::Other(format!("the stored relay report: {e}")))?,
        None => Vec::new(),
    };
    let teams: Vec<Team> = host.db.query_with_args(
        "SELECT cu.user_id, u.username, u.display_name, cu.room, cu.seat \
         FROM contest_user cu JOIN \"user\" u ON u.id = cu.user_id \
         WHERE cu.contest_id = $1 AND u.deleted_at IS NULL",
        &[Value::from(contest_id)],
    )?;
    // What the warm set ordered, with on-demand on. One that cannot be read
    // is logged and every feed not up reads as down, the safe side: the
    // warm set never fails the relay's report.
    let ordered = match crate::warm::is_on(host, contest_id).and_then(|on| {
        on.then(|| crate::warm::ordered_full(host, contest_id))
            .transpose()
    }) {
        Ok(ordered) => ordered,
        Err(error) => {
            let _ = host.log.info(&format!(
                "Could not read which feeds are ordered full: {error}"
            ));
            None
        }
    };
    Ok(relay_status(
        contest_id,
        teams,
        &feeds,
        heard_secs_ago,
        addresses.unwrap_or_default(),
        ordered.as_ref(),
    ))
}

/// What the relay asks before letting a client publish or read: MediaMTX's
/// `authMethod: http` request body.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct AuthRequest {
    pub action: String,
    pub path: String,
    pub token: String,
    pub password: String,
    /// The request's query: playback in a browser's video element sends
    /// its token as `token=`, since an element sets no header.
    pub query: String,
}

impl AuthRequest {
    /// The token the client sent: WHEP and playback as a bearer token, RTSP
    /// as the password, a video element in the query.
    fn sent_token(&self) -> &str {
        if !self.token.is_empty() {
            return &self.token;
        }
        if !self.password.is_empty() {
            return &self.password;
        }
        self.query
            .split('&')
            .find_map(|pair| pair.strip_prefix("token="))
            .unwrap_or("")
    }
}

/// A team feed's path on the relay: `c{contest}/u{user}/{cam|screen}`, by
/// the team's user id, which never changes and is safe in any path.
#[derive(Debug, PartialEq, Eq)]
pub struct FeedPath<'a> {
    pub contest_id: i32,
    pub user_id: i32,
    pub kind: &'a str,
}

/// The positive id `digits` spells, with no sign, space or leading zero.
fn id_of(digits: &str) -> Option<i32> {
    if digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|id: &i32| *id > 0)
}

/// The feeds a team sends: its webcam and screen, and the small copy of
/// each that the console's feed wall plays. Only the first two are counted
/// for health or recorded.
pub const FEED_KINDS: [&str; 4] = ["cam", "screen", "cam-thumb", "screen-thumb"];

/// The feed `path` names, if it is a team feed's path.
pub fn feed_path(path: &str) -> Option<FeedPath<'_>> {
    let mut parts = path.split('/');
    let contest_id = id_of(parts.next()?.strip_prefix('c')?)?;
    let user_id = id_of(parts.next()?.strip_prefix('u')?)?;
    let kind = parts.next()?;
    if parts.next().is_some() || !FEED_KINDS.contains(&kind) {
        return None;
    }
    Some(FeedPath {
        contest_id,
        user_id,
        kind,
    })
}

/// Whether the relay holding `secret` may let `request` through, for the
/// relay's own contest's team feeds only: a read with a feed token of that
/// contest still in its time, a playback of one team's recordings with a
/// playback token for that team, or a publish by the capture agent assigned
/// the path's team (`capture::may_publish`). A feed token never publishes
/// or plays back, a playback token reads nothing live, and a capture token
/// never reads; every other action is refused. A replay token plays one
/// team's webcam only, a clip of at most [`REPLAY_MAX_SECS`] starting in the
/// last [`REPLAY_BACK_SECS`] (`issue_replay_token`).
pub fn allows(host: &Host, secret: &str, request: &AuthRequest) -> Result<bool, SdkError> {
    if !matches!(request.action.as_str(), "read" | "publish" | "playback") {
        return Ok(false);
    }
    let Some(path) = feed_path(&request.path) else {
        return Ok(false);
    };
    let token = request.sent_token();
    if token.is_empty() || secret.is_empty() {
        return Ok(false);
    }
    if request.action == "publish" {
        // Only a capture agent publishes, and only its own team's paths.
        let relay: Option<RelayContest> = host.db.query_one_with_args(
            &format!(
                "SELECT contest_id FROM studio_feed WHERE relay_secret_hash = {}",
                hash_of(1)
            ),
            &[Value::from(secret)],
        )?;
        return match relay {
            Some(relay) => crate::capture::may_publish(host, relay.contest_id, token, &path),
            None => Ok(false),
        };
    }
    if request.action == "playback" {
        return playback_allowed(host, secret, token, request, &path);
    }
    // A read token reads any team live; a cams token only their webcams.
    let (kinds, user_id) = if path.kind.starts_with("cam") {
        (["read", "cams"], Value::Null)
    } else {
        (["read", "read"], Value::Null)
    };
    let found: Option<Value> = host.db.query_one_with_args(
        &format!(
            "SELECT true AS ok FROM studio_feed f \
             JOIN studio_feed_token t ON t.contest_id = f.contest_id \
             WHERE f.relay_secret_hash = {} AND f.contest_id = $3 \
               AND t.token_hash = {} AND t.kind IN ($4, $6) AND t.expires_at > now() \
               AND ($5::integer IS NULL OR t.user_id = $5::integer)",
            hash_of(1),
            hash_of(2)
        ),
        &[
            Value::from(secret),
            Value::from(token),
            Value::from(path.contest_id),
            Value::from(kinds[0]),
            user_id,
            Value::from(kinds[1]),
        ],
    )?;
    Ok(found.is_some())
}

#[derive(Deserialize)]
struct RelayContest {
    contest_id: i32,
}

#[derive(Deserialize)]
struct PlaybackToken {
    kind: String,
    /// For a clip: whether its start is within the last
    /// [`REPLAY_BACK_SECS`] by the relay's clock.
    recent: Option<bool>,
}

/// A playback of team `path`'s recordings: a playback token for the team
/// plays any of them; a replay token only within its limits.
fn playback_allowed(
    host: &Host,
    secret: &str,
    token: &str,
    request: &AuthRequest,
    path: &FeedPath<'_>,
) -> Result<bool, SdkError> {
    let ask = playback_ask(&request.query);
    let start = match &ask {
        Some(PlaybackAsk::Clip { start_ms, .. }) => Value::from(*start_ms),
        _ => Value::Null,
    };
    let found: Option<PlaybackToken> = host.db.query_one_with_args(
        &format!(
            "SELECT t.kind, \
               $5::bigint >= extract(epoch FROM now()) * 1000 \
                 + COALESCE(f.relay_ahead_ms, 0) - $6::bigint * 1000 AS recent \
             FROM studio_feed f \
             JOIN studio_feed_token t ON t.contest_id = f.contest_id \
             WHERE f.relay_secret_hash = {} AND f.contest_id = $3 \
               AND t.token_hash = {} AND t.kind IN ('playback', 'replay') \
               AND t.expires_at > now() AND t.user_id = $4",
            hash_of(1),
            hash_of(2)
        ),
        &[
            Value::from(secret),
            Value::from(token),
            Value::from(path.contest_id),
            Value::from(path.user_id),
            start,
            Value::from(REPLAY_BACK_SECS),
        ],
    )?;
    Ok(match (found, ask) {
        (None, _) => false,
        (Some(t), _) if t.kind == "playback" => true,
        (Some(_), Some(PlaybackAsk::List)) => path.kind == "cam",
        (Some(t), Some(ask)) => replay_asks_within(path.kind, &ask) && t.recent == Some(true),
        (Some(_), None) => false,
    })
}

/// Where the relay asks its sign-in check, under the server's address. The
/// secret rides in the query, which the server never logs, not in the path,
/// which it logs for every request.
pub fn auth_path(secret: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/relay/auth?secret={secret}")
}

/// Where the relay reads which feeds go at full rate, under the server's
/// address.
pub fn warm_path(secret: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/relay/warm?secret={secret}")
}

/// Where the relay reports its feeds, under the server's address.
pub fn report_path(secret: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/relay/report?secret={secret}")
}

/// MediaMTX's config for contest `contest_id`'s relay. The sign-in check's
/// address is the one setting the relay supplies itself
/// (`MTX_AUTHHTTPADDRESS`, the server's address and [`auth_path`]), since
/// only it knows how it reaches the server. Only team feed paths of this
/// contest exist, and each keeps its publisher: a second publish is refused
/// while one runs, so a capture token seen on a contestant machine cannot
/// replace that machine's feed. The API, for the relay's own health report,
/// listens on loopback alone.
///
/// The webcams and the screens are separate paths, so the relay turns
/// recording on for either through MediaMTX's API without touching a feed.
/// Their small copies for the feed wall have paths of their own, which
/// recording never names.
/// Files are deleted after `keep`, which also sets how often MediaMTX looks
/// for old ones, so it is right from the start. Recording starts off; the
/// relay sets where segments go
/// (`MTX_PATHDEFAULTS_RECORDPATH`, under its own directory) and turns it on
/// as studio's report answer says. Staff play recordings back from the
/// playback server, one team at a time, with a playback token.
pub fn mediamtx_config(contest_id: i32, keep: Keep) -> String {
    format!(
        "# Generated by Broccoli studio for contest {contest_id}. Do not edit:\n\
         # the relay fetches it again each time it starts MediaMTX.\n\
         logLevel: info\n\
         api: yes\n\
         apiAddress: 127.0.0.1:9997\n\
         metrics: no\n\
         pprof: no\n\
         rtmp: no\n\
         hls: no\n\
         srt: no\n\
         moq: no\n\
         rtsp: yes\n\
         rtspAddress: :{RTSP_PORT}\n\
         rtspTransports: [tcp]\n\
         webrtc: yes\n\
         webrtcAddress: :{WHEP_PORT}\n\
         webrtcAllowOrigins: ['*']\n\
         authMethod: http\n\
         authHTTPExclude:\n\
         - action: api\n\
         playback: yes\n\
         playbackAddress: :{PLAYBACK_PORT}\n\
         playbackAllowOrigins: ['*']\n\
         pathDefaults:\n\
         \x20 overridePublisher: no\n\
         \x20 record: no\n\
         \x20 recordFormat: fmp4\n\
         \x20 recordSegmentDuration: 60s\n\
         \x20 recordDeleteAfter: {keep}\n\
         paths:\n\
         \x20 '{cam}': {{}}\n\
         \x20 '{screen}': {{}}\n\
         \x20 '{cam_thumb}': {{}}\n\
         \x20 '{screen_thumb}': {{}}\n",
        keep = match keep {
            Keep::Minutes(minutes) => format!("{minutes}m"),
            Keep::Days(days) => format!("{}h", i64::from(days) * 24),
        },
        cam = record_path_name(contest_id, "cam"),
        screen = record_path_name(contest_id, "screen"),
        cam_thumb = record_path_name(contest_id, "cam-thumb"),
        screen_thumb = record_path_name(contest_id, "screen-thumb"),
    )
}

/// The name of the MediaMTX path entry that holds contest `contest_id`'s
/// feeds of `kind` (one of [`FEED_KINDS`]): the relay patches the `cam` and
/// `screen` entries by this name to record.
pub fn record_path_name(contest_id: i32, kind: &str) -> String {
    format!("~^c{contest_id}/u[1-9][0-9]*/{kind}$")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_relay_drops_publishers_no_machine_may_publish_for() {
        let feed = |path: &str, ready: bool| FeedReport {
            path: path.into(),
            ready,
            readers: 0,
            bytes_received: 0,
            ready_secs: None,
        };
        let feeds = [
            feed("c7/u3/cam", true),
            feed("c7/u3/screen", true),
            feed("c7/u4/cam", true),
            feed("c7/u5/cam", false),
            feed("c8/u9/cam", true),
        ];
        assert_eq!(to_drop(&feeds, 7, &[3]), vec!["c7/u4/cam".to_string()]);
        assert_eq!(
            to_drop(&feeds, 7, &[]),
            vec!["c7/u3/cam", "c7/u3/screen", "c7/u4/cam"]
        );
    }

    #[test]
    fn agents_publish_over_rtsp_to_the_relays_own_host() {
        assert_eq!(
            rtsp_base("http://10.0.0.5:8889").as_deref(),
            Some("rtsp://10.0.0.5:8554")
        );
        assert_eq!(
            rtsp_base("https://relay.lab:443/whep").as_deref(),
            Some("rtsp://relay.lab:8554")
        );
        assert_eq!(
            rtsp_base("http://[fd00::5]:8889").as_deref(),
            Some("rtsp://[fd00::5]:8554")
        );
        assert_eq!(rtsp_base("ftp://10.0.0.5"), None);
        assert_eq!(rtsp_base("http://"), None);
    }

    #[test]
    fn recordings_play_from_the_relays_own_host() {
        assert_eq!(
            playback_base("http://10.0.0.5:8889").as_deref(),
            Some("http://10.0.0.5:9996")
        );
        assert_eq!(
            playback_base("https://relay.lab/whep").as_deref(),
            Some("http://relay.lab:9996")
        );
        assert_eq!(playback_base("http://"), None);
    }

    #[test]
    fn the_token_comes_from_the_header_the_password_or_the_query() {
        let request = |token: &str, password: &str, query: &str| AuthRequest {
            token: token.into(),
            password: password.into(),
            query: query.into(),
            ..AuthRequest::default()
        };
        assert_eq!(request("abc", "", "token=x").sent_token(), "abc");
        assert_eq!(request("", "pw", "").sent_token(), "pw");
        assert_eq!(
            request("", "", "path=c1/u2/cam&start=x&token=f00d").sent_token(),
            "f00d"
        );
        assert_eq!(request("", "", "path=c1/u2/cam").sent_token(), "");
        assert_eq!(request("", "", "xtoken=1").sent_token(), "");
    }

    #[test]
    fn a_playback_asks_for_a_listing_or_a_clip() {
        assert_eq!(playback_ask("path=c1%2Fu2%2Fcam"), Some(PlaybackAsk::List));
        assert_eq!(
            playback_ask("path=c1/u2/cam&start=2026-12-18T20%3A00%3A01.5Z&duration=10&format=fmp4"),
            Some(PlaybackAsk::Clip {
                start_ms: 1_797_624_001_500,
                duration: 10.0
            })
        );
        assert_eq!(
            playback_ask("start=2026-12-18T20:00:00%2B08:00&duration=9.5s"),
            Some(PlaybackAsk::Clip {
                start_ms: 1_797_624_000_000 - 8 * 3_600_000,
                duration: 9.5
            })
        );
        // One without the other, a duration that is no number, a broken
        // escape: nothing.
        assert_eq!(playback_ask("start=2026-12-18T20:00:00Z"), None);
        assert_eq!(playback_ask("duration=10"), None);
        assert_eq!(playback_ask("start=x&duration=ten"), None);
        assert_eq!(playback_ask("start=%ZZ&duration=10"), None);
        // A start that is no time asks for nothing the database would read.
        assert_eq!(playback_ask("start=yesterday&duration=10"), None);
        assert_eq!(playback_ask("start=2026-02-30T20:00:00Z&duration=10"), None);
    }

    #[test]
    fn an_rfc_3339_time_reads_as_epoch_milliseconds_and_nothing_else_does() {
        assert_eq!(rfc3339_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(rfc3339_ms("2026-12-18T20:00:00Z"), Some(1_797_624_000_000));
        assert_eq!(
            rfc3339_ms("2026-12-18T20:00:00.25Z"),
            Some(1_797_624_000_250)
        );
        assert_eq!(
            rfc3339_ms("2026-12-18T20:00:00.123456789Z"),
            Some(1_797_624_000_123)
        );
        assert_eq!(
            rfc3339_ms("2026-12-19T04:00:00+08:00"),
            Some(1_797_624_000_000)
        );
        assert_eq!(
            rfc3339_ms("2026-12-18T15:30:00-04:30"),
            Some(1_797_624_000_000)
        );
        assert_eq!(rfc3339_ms("2024-02-29T00:00:00Z"), Some(1_709_164_800_000));
        for odd in [
            "",
            "now",
            "2026-12-18",
            "2026-12-18T20:00:00",
            "2025-02-29T00:00:00Z",
            "2026-13-01T00:00:00Z",
            "2026-12-18T24:00:00Z",
            "2026-12-18T20:60:00Z",
            "2026-12-18T20:00:00.Z",
            "2026-12-18T20:00:00+8:00",
            "26-12-18T20:00:00Z",
            "2026-12-18T20:00:00Z'; DROP TABLE x; --",
        ] {
            assert_eq!(rfc3339_ms(odd), None, "{odd}");
        }
    }

    #[test]
    fn a_replay_token_plays_a_short_clip_of_a_webcam_only() {
        let clip = |duration: f64| PlaybackAsk::Clip {
            start_ms: 1_797_624_000_000,
            duration,
        };
        assert!(replay_asks_within("cam", &PlaybackAsk::List));
        assert!(replay_asks_within("cam", &clip(10.0)));
        assert!(replay_asks_within("cam", &clip(REPLAY_MAX_SECS)));
        assert!(!replay_asks_within("cam", &clip(15.5)));
        assert!(!replay_asks_within("cam", &clip(0.0)));
        assert!(!replay_asks_within("screen", &clip(10.0)));
        assert!(!replay_asks_within("screen", &PlaybackAsk::List));
    }

    #[test]
    fn a_feed_path_names_a_contest_a_team_and_a_feed_kind() {
        assert_eq!(
            feed_path("c12/u345/cam"),
            Some(FeedPath {
                contest_id: 12,
                user_id: 345,
                kind: "cam"
            })
        );
        for kind in ["screen", "cam-thumb", "screen-thumb"] {
            assert_eq!(feed_path(&format!("c12/u345/{kind}")).unwrap().kind, kind);
        }
        for path in [
            "c12/u345/audio",
            "c12/u345/thumb",
            "c12/u345/cam-thumb-x",
            "c12/u345",
            "c12//cam",
            "c12/u/cam",
            "c12/team001/cam",
            "c12/u0/cam",
            "c12/u012/cam",
            "c12/u-3/cam",
            "c12/u3x/cam",
            "c12/u345/cam/x",
            "12/u345/cam",
            "c0/u345/cam",
            "c012/u345/cam",
            "c-1/u345/cam",
            "c1x/u345/cam",
            "",
        ] {
            assert_eq!(feed_path(path), None, "{path}");
        }
    }

    fn team(user_id: i32, username: &str, seat: &str) -> Team {
        Team {
            user_id,
            username: username.into(),
            display_name: username.to_uppercase(),
            room: Some("A".into()),
            seat: Some(seat.into()),
        }
    }

    fn feed(path: &str, ready: bool, kbps: Option<u64>) -> StoredFeed {
        StoredFeed {
            path: path.into(),
            ready,
            readers: 1,
            kbps,
            up_since_ms: None,
        }
    }

    #[test]
    fn the_relay_status_lists_every_team_with_failures_first() {
        let teams = vec![
            team(1, "alpha", "01"),
            team(2, "bravo", "02"),
            team(3, "charlie", "03"),
        ];
        let feeds = [
            feed("c7/u1/cam", true, Some(1800)),
            feed("c7/u1/screen", true, Some(900)),
            feed("c7/u3/cam", true, Some(1700)),
            feed("c7/u3/screen", false, Some(5)),
            // Another contest's feed counts for nothing here.
            feed("c8/u2/cam", true, Some(1)),
            // Nor does a small copy for the feed wall, up or down.
            feed("c7/u2/cam-thumb", true, Some(60)),
            feed("c7/u1/screen-thumb", false, None),
        ];
        let status = relay_status(7, teams, &feeds, Some(1.5), Vec::new(), None);
        let order: Vec<_> = status.teams.iter().map(|t| t.user_id).collect();
        assert_eq!(order, [3, 2, 1]);
        assert_eq!(status.up, 3);
        assert_eq!(status.expected, 6);
        let charlie = &status.teams[0];
        assert_eq!(charlie.screen.state, FeedState::Down);
        assert_eq!(charlie.screen.kbps, None, "a feed that is down has no rate");
        assert_eq!(charlie.cam.kbps, Some(1700));
        assert_eq!(status.teams[1].cam, FeedStatus::NEVER);
        // The small copies are listed on their own, for the feed wall.
        assert_eq!(status.teams[1].cam_thumb.state, FeedState::Up);
        assert_eq!(status.teams[2].screen_thumb.state, FeedState::Down);
        assert_eq!(status.teams[2].cam_thumb, FeedStatus::NEVER);
    }

    #[test]
    fn with_on_demand_a_feed_not_up_is_cold_only_until_it_should_have_warmed() {
        use crate::warm::OrderedFor;
        let feeds = [
            feed("c7/u1/cam", false, None),
            feed("c7/u1/cam-thumb", true, Some(60)),
            feed("c7/u1/screen-thumb", true, Some(60)),
            // Its small copy down too: the machine is down, not cold.
            feed("c7/u2/cam", false, None),
            feed("c7/u2/cam-thumb", false, None),
            feed("c7/u3/cam-thumb", true, Some(60)),
            feed("c7/u3/screen-thumb", true, Some(60)),
        ];
        let teams = || {
            vec![
                team(1, "alpha", "01"),
                team(2, "bravo", "02"),
                team(3, "charlie", "03"),
            ]
        };
        // Alpha's webcam is not ordered full, its screen was ordered a
        // second ago; charlie's webcam was ordered ten seconds ago and
        // never came up.
        let ordered: BTreeMap<i32, OrderedFor> = [
            (
                1,
                OrderedFor {
                    cam: None,
                    screen: Some(1.0),
                },
            ),
            (
                3,
                OrderedFor {
                    cam: Some(10.0),
                    screen: None,
                },
            ),
        ]
        .into_iter()
        .collect();
        let on = relay_status(7, teams(), &feeds, Some(1.0), Vec::new(), Some(&ordered));
        let of = |id: i32| on.teams.iter().find(|t| t.user_id == id).unwrap();
        assert_eq!(of(1).cam.state, FeedState::Cold, "not ordered");
        assert_eq!(of(1).screen.state, FeedState::Cold, "warming");
        assert_eq!(of(2).cam.state, FeedState::Down);
        assert_eq!(of(3).cam.state, FeedState::Down, "ordered and never up");
        assert_eq!(of(3).screen.state, FeedState::Cold);
        assert!(on.answer().degraded);
        let alpha_only = relay_status(
            7,
            vec![team(1, "alpha", "01")],
            &feeds,
            Some(1.0),
            Vec::new(),
            Some(&ordered),
        );
        assert!(!alpha_only.answer().degraded, "a cold feed is no failure");
        let off = relay_status(7, teams(), &feeds, Some(1.0), Vec::new(), None);
        let alpha = off.teams.iter().find(|t| t.user_id == 1).unwrap();
        assert_eq!(alpha.cam.state, FeedState::Down);
    }

    #[test]
    fn the_config_serves_only_this_contests_feeds_with_its_api_on_loopback() {
        let config = mediamtx_config(7, Keep::Days(30));
        assert!(mediamtx_config(7, Keep::Minutes(10)).contains("  recordDeleteAfter: 10m\n"));
        assert!(config.contains("authMethod: http\n"));
        assert!(config.contains("apiAddress: 127.0.0.1:9997\n"));
        assert!(config.contains("  overridePublisher: no\n"));
        assert!(config.contains("  '~^c7/u[1-9][0-9]*/cam$': {}\n"));
        assert!(config.contains("  '~^c7/u[1-9][0-9]*/screen$': {}\n"));
        assert!(config.contains("  '~^c7/u[1-9][0-9]*/cam-thumb$': {}\n"));
        assert!(config.contains("  '~^c7/u[1-9][0-9]*/screen-thumb$': {}\n"));
        // Recording starts off and keeps the retention; playback asks the
        // sign-in check like every read.
        assert!(config.contains("  record: no\n"));
        assert!(config.contains("  recordFormat: fmp4\n"));
        assert!(config.contains("  recordDeleteAfter: 720h\n"));
        assert!(config.contains("playback: yes\nplaybackAddress: :9996\n"));
        assert!(!config.contains("- action: playback"));
        assert!(!config.contains("recordPath"));
        assert!(!config.contains("all_others"));
        assert!(!config.contains("authHTTPAddress"));
    }

    #[test]
    fn the_relay_addresses_become_whep_addresses() {
        let reported: Vec<String> = [
            "10.0.0.5",
            " 192.168.1.9 ",
            "10.0.0.5",
            "fe80::1",
            "evil/x",
            "",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            relay_urls(&reported),
            ["http://10.0.0.5:8889", "http://192.168.1.9:8889"]
        );
        let many: Vec<String> = (1..=20).map(|n| format!("10.0.0.{n}")).collect();
        assert_eq!(relay_urls(&many).len(), REPORT_ADDRESSES_MAX);
    }

    #[test]
    fn a_relay_is_degraded_once_a_tenth_of_its_feeds_dropped() {
        let team = |user_id: i32, cam: FeedState, screen: FeedState| TeamFeedStatus {
            user_id,
            username: format!("team{user_id}"),
            display_name: String::new(),
            room: None,
            seat: None,
            cam: FeedStatus {
                state: cam,
                ..FeedStatus::NEVER
            },
            screen: FeedStatus {
                state: screen,
                ..FeedStatus::NEVER
            },
            cam_thumb: FeedStatus::NEVER,
            screen_thumb: FeedStatus::NEVER,
        };
        let status = |teams: Vec<TeamFeedStatus>| RelayStatus {
            heard_secs_ago: Some(1.0),
            addresses: Vec::new(),
            up: 0,
            expected: teams.len() * 2,
            teams,
        };
        use FeedState::{Down, Never, Up};
        // 10 teams, 20 feeds: two down is a tenth, not more.
        let mut teams: Vec<_> = (1..=10).map(|id| team(id, Up, Up)).collect();
        teams[0].cam.state = Down;
        teams[1].screen.state = Down;
        assert!(!status(teams.clone()).answer().degraded);
        teams[2].cam.state = Down;
        assert!(status(teams).answer().degraded);
        // Teams not yet publishing are not a degraded relay.
        let waiting: Vec<_> = (1..=10).map(|id| team(id, Never, Never)).collect();
        assert!(!status(waiting).answer().degraded);
        assert!(!status(Vec::new()).answer().degraded);
    }

    #[test]
    fn an_instance_id_is_lowercase_letters_and_digits() {
        assert_eq!(
            instance_of(Some("0123456789abcdef")),
            Some("0123456789abcdef")
        );
        assert_eq!(instance_of(Some("0123456789abcde")), None);
        assert_eq!(instance_of(Some("0123456789ABCDEF")), None);
        assert_eq!(instance_of(Some("0123456789abcde'")), None);
        assert_eq!(instance_of(Some(&"a".repeat(65))), None);
        assert_eq!(instance_of(None), None);
    }
}
