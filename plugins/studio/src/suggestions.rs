//! The director's suggestions: the ranked list a program holding a director
//! key posts (the engine `broccoli-feeds` runs), stored once per contest and
//! read by the console and the MC tablet.
//!
//! Nothing in a post is trusted. Each suggestion is checked for its shape and
//! bounds, is dropped when it names a team or problem the contest has not, and
//! is served only while the
//! team it shows may go on air by studio's own reading of the relay and the
//! machines, and only until its shot goes on air. The list goes stale by the
//! server's clock, never the engine's.

use std::collections::HashSet;

use broccoli_server_sdk::Host;
use broccoli_server_sdk::contest::elapsed_ms_sql;
use broccoli_server_sdk::error::SdkError;
use broccoli_server_sdk::types::ResultsHeld;
use broccoli_studio_engine::{ID_MAX, MAX_SUGGESTIONS, Reason, SERVED, Stakes, VERDICT_MAX_AGE_MS};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::capture::CaptureView;
use crate::relay::{FeedState, RelayStatus};
use crate::show::Shot;
use crate::warm::NextFeeds;

/// The most rows the suggestion log keeps for one contest; past it the
/// oldest go. A director re-ranking twice a second for five hours, with
/// every list changing, logs far fewer.
pub const LOG_MAX: i64 = 50_000;

pub use broccoli_studio_engine::{HEARTBEAT_MS, STALE_MS};

/// How old the relay's last report may be for its word on a feed to count:
/// three of its reports, which it sends every 2 seconds. Older, no feed is
/// known to be up, so no team is showable.
pub const RELAY_FRESH_SECS: f64 = 6.0;

/// The scenes a suggestion may put on air: the ones the engine proposes.
pub const SCENES: [&str; 3] = ["team", "first-solve", "board"];

const ENGINE_MAX: usize = 32;
/// Bounds every count a reason carries (places, tries, misses).
const COUNT_MAX: u32 = 100_000;
/// A contest lasts at most this long, in seconds: an expiry or a minute
/// count past it is not a contest's.
const CONTEST_MAX_SECONDS: i64 = 7 * 24 * 3600;
/// The latest epoch millisecond a verdict's time may name: the year 3000.
const VERDICT_AT_MAX_MS: i64 = 32_503_680_000_000;

/// One suggestion as the engine writes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct Suggestion {
    /// Stable while the story lasts.
    pub id: String,
    pub shot: Shot,
    pub reason: Reason,
    pub stakes: Stakes,
    /// Contest seconds after which the story is no news.
    pub expires_at_seconds: i64,
    /// When the verdict that made the story was given, epoch milliseconds
    /// on the server's clock, as the run feed told the engine. A replay is
    /// cut around it; an engine older than replays sends none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub verdict_at_ms: Option<i64>,
}

impl Suggestion {
    /// The team the suggestion shows, by its shot or its reason.
    pub fn team(&self) -> Option<i32> {
        shot_team(&self.shot).or_else(|| self.reason.team())
    }
}

/// A post: the whole ranked list, best first.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Post {
    /// The engine's name and version, for the log.
    pub engine: String,
    /// The engine's clock when it made the list, for the log only.
    pub made_at_ms: i64,
    /// Whether the engine's reading of the board lets screens on air: it
    /// says which of a team's feeds must be up.
    pub screens: bool,
    pub list: Vec<Suggestion>,
    /// The first [`crate::warm::TOP`] teams of the board the engine reads,
    /// leader first: their feeds are kept warm. None from an engine whose
    /// board hides teams.
    #[serde(default)]
    pub top: Vec<i32>,
}

/// The team a shot shows: a team scene's `team`.
pub fn shot_team(shot: &Shot) -> Option<i32> {
    if shot.scene != "team" {
        return None;
    }
    shot.params
        .get("team")
        .and_then(serde_json::Value::as_i64)
        .and_then(|team| i32::try_from(team).ok())
}

fn bad(message: impl Into<String>) -> Result<(), String> {
    Err(message.into())
}

fn word(text: &str, max: usize, what: &str) -> Result<(), String> {
    let ok = !text.is_empty()
        && text.chars().count() <= max
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | ':' | '.' | '_' | '/'));
    if ok {
        Ok(())
    } else {
        bad(format!("{what} is 1 to {max} letters, digits or - : . _ /"))
    }
}

/// An id: it carries a problem's label, so any letters, but no space or
/// control character.
fn id(text: &str) -> Result<(), String> {
    let ok = !text.is_empty()
        && text.chars().count() <= ID_MAX
        && !text.chars().any(|c| c.is_whitespace() || c.is_control());
    if ok {
        Ok(())
    } else {
        bad(format!(
            "A suggestion's id is 1 to {ID_MAX} characters with no space"
        ))
    }
}

fn count(value: u32, what: &str) -> Result<(), String> {
    if value <= COUNT_MAX {
        Ok(())
    } else {
        bad(format!("{what} is at most {COUNT_MAX}"))
    }
}

/// What a post may name: the contest's teams, by user id, and its problems,
/// by label.
#[derive(Debug, Clone, Default)]
pub struct Roster {
    pub teams: HashSet<i32>,
    pub labels: HashSet<String>,
}

impl Roster {
    /// Whether every team and problem `suggestion` names is the contest's.
    fn knows(&self, suggestion: &Suggestion) -> bool {
        let passes = match &suggestion.reason {
            Reason::AboutToPass { passes, .. } => Some(*passes),
            _ => None,
        };
        let shown = suggestion.shot.params.get("problem");
        shot_team(&suggestion.shot)
            .into_iter()
            .chain(suggestion.reason.team())
            .chain(passes)
            .all(|team| self.teams.contains(&team))
            && shown
                .and_then(Value::as_str)
                .into_iter()
                .chain(suggestion.reason.problem())
                .all(|label| self.labels.contains(label))
    }
}

/// Checks that a reason's counts are bounded.
fn check_reason(reason: &Reason) -> Result<(), String> {
    match reason {
        Reason::FirstSolve { .. }
        | Reason::Working { .. }
        | Reason::Waiting { .. }
        | Reason::AboutToPass { .. }
        | Reason::NewLeader { .. } => Ok(()),
        Reason::Overtake { place, from, .. } => {
            count(*place, "A place")?;
            count(*from, "A place")
        }
        Reason::SolveAfterMisses { misses, .. } | Reason::Solve { misses, .. } => {
            count(*misses, "A count of misses")
        }
        Reason::TopTen { place, .. } => count(*place, "A place"),
        Reason::FreezeSoon { minutes } => {
            if (0..=CONTEST_MAX_SECONDS / 60).contains(minutes) {
                Ok(())
            } else {
                bad("Minutes to the freeze are out of range")
            }
        }
        Reason::ManyTries { tries, .. } => count(*tries, "A count of tries"),
    }
}

/// Checks `post`'s shape: at most [`MAX_SUGGESTIONS`], unique ids, known
/// scenes with a well-formed shot, bounded counts and times. The message says
/// what is wrong. Whether what it names is the contest's is [`known`]'s.
pub fn check(post: &Post) -> Result<(), String> {
    word(&post.engine, ENGINE_MAX, "The engine's name")?;
    if post.list.len() > MAX_SUGGESTIONS {
        return bad(format!(
            "A list holds at most {MAX_SUGGESTIONS} suggestions"
        ));
    }
    if post.top.len() > crate::warm::TOP {
        return bad(format!(
            "The top of the board holds at most {} teams",
            crate::warm::TOP
        ));
    }
    let mut top = HashSet::new();
    for team in &post.top {
        if !top.insert(*team) {
            return bad(format!("Team {team} is in the top twice"));
        }
    }
    let mut ids = HashSet::new();
    for suggestion in &post.list {
        id(&suggestion.id)?;
        if !ids.insert(suggestion.id.as_str()) {
            return bad(format!("The id {} is used twice", suggestion.id));
        }
        if !SCENES.contains(&suggestion.shot.scene.as_str()) {
            return bad(format!(
                "A suggestion puts on air one of {}",
                SCENES.join(", ")
            ));
        }
        if let Err((_, message)) = suggestion.shot.clone().checked() {
            return bad(message);
        }
        if suggestion.shot.scene == "team" {
            let Some(team) = shot_team(&suggestion.shot) else {
                return bad("A team shot names its team");
            };
            if suggestion.reason.team().is_some_and(|other| other != team) {
                return bad("A team shot shows the team its reason names");
            }
        }
        if suggestion
            .shot
            .params
            .get("problem")
            .is_some_and(|label| !label.is_string())
        {
            return bad("A shot names a problem by its label");
        }
        check_reason(&suggestion.reason)?;
        if !(0..=CONTEST_MAX_SECONDS).contains(&suggestion.expires_at_seconds) {
            return bad("An expiry is out of range");
        }
        if suggestion
            .verdict_at_ms
            .is_some_and(|at| !(0..=VERDICT_AT_MAX_MS).contains(&at))
        {
            return bad("A verdict's time is out of range");
        }
    }
    Ok(())
}

/// `post` without the suggestions, and the teams of its top, that are not of
/// the contest's `roster`. A problem withdrawn or a team removed since the
/// engine's read takes its own stories with it, not the others.
pub fn known(mut post: Post, roster: &Roster) -> Post {
    post.list.retain(|suggestion| roster.knows(suggestion));
    post.top.retain(|team| roster.teams.contains(team));
    post
}

/// How far ahead of the server's clock a verdict's time may be: none was
/// given in the future, and the engine reads it off the server's own feed.
pub const VERDICT_AHEAD_MS: i64 = 2_000;

/// `post` with each suggestion's verdict time read against the server's
/// clock at `now_ms`: it places a replay's clip, so one in the future refuses
/// the post. One older than a replay is ever cut around
/// ([`VERDICT_MAX_AGE_MS`]) is left out and its story kept, since a story ages
/// in contest time, which stands still while the contest is paused.
pub fn timed(mut post: Post, now_ms: i64) -> Result<Post, String> {
    for suggestion in &mut post.list {
        if suggestion
            .verdict_at_ms
            .is_some_and(|at| at > now_ms + VERDICT_AHEAD_MS)
        {
            return Err(format!("The verdict of {} is in the future", suggestion.id));
        }
        suggestion
            .verdict_at_ms
            .take_if(|at| *at < now_ms - VERDICT_MAX_AGE_MS);
    }
    Ok(post)
}

/// Whether `team` may go on air now, by studio's own reading.
///
/// With no relay set, a team shot draws the team's card alone, so every
/// team is. Otherwise the relay must have reported within
/// [`RELAY_FRESH_SECS`] (older, no feed is known to be up), the feed the
/// shot plays must be up (its screen while `screens`, else its webcam), or
/// cold unless `warm_only` (a cut to it plays its small copy until it
/// warms; Auto asks `warm_only`, so it never cuts to one), and its machine
/// must be neither paused, stopped nor awaiting confirmation, with capture
/// not over.
pub fn showable(
    team: i32,
    relay: Option<&RelayStatus>,
    capture: Option<&CaptureView>,
    screens: bool,
    warm_only: bool,
) -> bool {
    let Some(relay) = relay else {
        return true;
    };
    if !relay
        .heard_secs_ago
        .is_some_and(|ago| ago <= RELAY_FRESH_SECS)
    {
        return false;
    }
    let Some(feeds) = relay.teams.iter().find(|each| each.user_id == team) else {
        return false;
    };
    let feed = if screens { &feeds.screen } else { &feeds.cam };
    let shown = match feed.state {
        FeedState::Up => true,
        FeedState::Cold => !warm_only,
        FeedState::Down | FeedState::Never => false,
    };
    if !shown {
        return false;
    }
    let Some(capture) = capture else {
        return true;
    };
    if capture.paused || capture.over {
        return false;
    }
    capture
        .agents
        .iter()
        .filter(|agent| agent.user_id == Some(team))
        .all(|agent| !agent.stopped && !agent.reenrolled)
}

/// The list as readers get it: empty and `stale` once no post came for
/// [`STALE_MS`], or before the first.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Served {
    pub version: i64,
    pub stale: bool,
    /// Milliseconds since the last post, by the server's clock; none before
    /// the first.
    pub heard_ms_ago: Option<i64>,
    pub engine: Option<String>,
    pub list: Vec<Suggestion>,
}

/// What a reader is served from the stored list: nothing when stale, else
/// the first [`SERVED`] suggestions that have not expired, whose team is
/// showable now and that were not `taken` already.
pub fn serve(
    stored: Option<(i64, i64, String, Vec<Suggestion>)>,
    contest_seconds: i64,
    showable: impl Fn(i32) -> bool,
    taken: &HashSet<String>,
) -> Served {
    let Some((version, heard_ms_ago, engine, list)) = stored else {
        return Served {
            version: 0,
            stale: true,
            heard_ms_ago: None,
            engine: None,
            list: Vec::new(),
        };
    };
    let stale = heard_ms_ago > STALE_MS;
    let list = if stale {
        Vec::new()
    } else {
        list.into_iter()
            .filter(|each| each.expires_at_seconds > contest_seconds)
            .filter(|each| each.team().is_none_or(&showable))
            .filter(|each| !taken.contains(&each.id))
            .take(SERVED)
            .collect()
    };
    Served {
        version,
        stale,
        heard_ms_ago: Some(heard_ms_ago),
        engine: Some(engine),
        list,
    }
}

/// What changed between two lists, for the log: the ids first shown, and
/// the suggestions gone (expired by `contest_seconds`, or dropped).
pub fn changes<'a>(
    before: &'a [Suggestion],
    after: &'a [Suggestion],
    contest_seconds: i64,
) -> (Vec<&'a Suggestion>, Vec<(&'a Suggestion, bool)>) {
    let had: HashSet<&str> = before.iter().map(|each| each.id.as_str()).collect();
    let has: HashSet<&str> = after.iter().map(|each| each.id.as_str()).collect();
    let shown = after
        .iter()
        .filter(|each| !had.contains(each.id.as_str()))
        .collect();
    let gone = before
        .iter()
        .filter(|each| !has.contains(each.id.as_str()))
        .map(|each| (each, each.expires_at_seconds <= contest_seconds))
        .collect();
    (shown, gone)
}

/// What a post did: `changed` when the list differs from the last, which
/// then takes the next version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Taken {
    pub version: i64,
    pub changed: bool,
}

#[derive(Deserialize)]
struct StoredRow {
    version: i64,
    list: Value,
    screens: bool,
    contest_seconds: Option<f64>,
}

/// Contest `contest_id`'s teams and problem labels.
pub fn contest_roster(host: &Host, contest_id: i32) -> Result<Roster, SdkError> {
    #[derive(Deserialize)]
    struct Team {
        user_id: i32,
    }
    #[derive(Deserialize)]
    struct Problem {
        label: String,
    }
    let teams: Vec<Team> = host.db.query_with_args(
        "SELECT user_id FROM contest_user WHERE contest_id = $1",
        &[Value::from(contest_id)],
    )?;
    let problems: Vec<Problem> = host.db.query_with_args(
        "SELECT label FROM contest_problem WHERE contest_id = $1",
        &[Value::from(contest_id)],
    )?;
    Ok(Roster {
        teams: teams.into_iter().map(|row| row.user_id).collect(),
        labels: problems.into_iter().map(|row| row.label).collect(),
    })
}

pub fn parse_list(list: Value) -> Result<Vec<Suggestion>, SdkError> {
    serde_json::from_value(list)
        .map_err(|e| SdkError::Other(format!("the stored suggestions: {e}")))
}

/// Stores a checked `post` for contest `contest_id`: it marks the list heard
/// now, and when the list differs from the last it takes the next version
/// and logs each suggestion first shown and each one gone (expired or
/// dropped), with the engine that made the list. A post of the same list
/// logs nothing. The host caps each key's posts (the route's `limits`).
/// How often the platform log tells of refused posts, at most: a director
/// program that keeps sending a bad list writes one line a minute, not one
/// a post.
pub const REFUSAL_LOG_SECS: i64 = 60;

/// The longest a refusal's reason runs in the platform log.
const REFUSAL_REASON_MAX: usize = 200;

/// Counts a refused post. Some, with how many were refused since the last
/// line without one, when the platform log is due a line for it.
pub fn note_refusal(host: &Host, contest_id: i32) -> Result<Option<i64>, SdkError> {
    #[derive(Deserialize)]
    struct Due {
        held: i64,
        due: bool,
    }
    let txn = host.db.begin()?;
    // A contest's first refusal is due a line at once.
    txn.execute_with_args(
        "INSERT INTO studio_suggestion_refusal (contest_id, logged_at, held) \
         VALUES ($1, now() - make_interval(secs => $2::float8), 0) \
         ON CONFLICT (contest_id) DO NOTHING",
        &[Value::from(contest_id), Value::from(REFUSAL_LOG_SECS)],
    )?;
    let row: Due = txn
        .query_one_with_args(
            "SELECT held, logged_at <= now() - make_interval(secs => $2::float8) AS due \
           FROM studio_suggestion_refusal WHERE contest_id = $1 FOR UPDATE",
            &[Value::from(contest_id), Value::from(REFUSAL_LOG_SECS)],
        )?
        .ok_or_else(|| SdkError::Other("the refusal count is gone".into()))?;
    let sql = if row.due {
        "UPDATE studio_suggestion_refusal SET logged_at = now(), held = 0 WHERE contest_id = $1"
    } else {
        "UPDATE studio_suggestion_refusal SET held = held + 1 WHERE contest_id = $1"
    };
    txn.execute_with_args(sql, &[Value::from(contest_id)])?;
    txn.commit()?;
    Ok(row.due.then_some(row.held))
}

/// The platform log's line for a refused post: the contest, the reason cut
/// to `REFUSAL_REASON_MAX` characters, and how many went without a line.
pub fn refusal_line(contest_id: i32, reason: &str, held: i64) -> String {
    let mut reason: String = reason
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(REFUSAL_REASON_MAX)
        .collect();
    if reason.chars().count() == REFUSAL_REASON_MAX {
        reason.push('…');
    }
    let since = if held > 0 {
        format!(" ({held} more refused since the last line)")
    } else {
        String::new()
    };
    format!("Refused the director's suggestions for contest {contest_id}: {reason}{since}")
}

/// Notes what a post read of contest `contest_id`'s results, as
/// `show::ResultsSeen::noted` does: a known `Held`, and the first `Open`
/// after one, mark every verdict given before now as never replayed; an
/// `Unknown` marks nothing, keeps the last known answer and stops replays
/// until a post knows again.
pub fn note_results(host: &Host, contest_id: i32, answer: ResultsHeld) -> Result<(), SdkError> {
    let answer = match answer {
        ResultsHeld::Held => "held",
        ResultsHeld::Open => "open",
        ResultsHeld::Unknown => "unknown",
    };
    // Every right-hand side reads the row as it was before this update.
    host.db.execute_with_args(
        "UPDATE studio_suggestion \
         SET results_held_at = CASE \
               WHEN $2 = 'held' OR ($2 = 'open' AND results_was_held) THEN now() \
               ELSE results_held_at END, \
             results_was_held = CASE \
               WHEN $2 = 'unknown' THEN results_was_held ELSE $2 = 'held' END, \
             results_unknown = ($2 = 'unknown') \
         WHERE contest_id = $1",
        &[Value::from(contest_id), Value::from(answer)],
    )?;
    Ok(())
}

pub fn store(host: &Host, contest_id: i32, post: &Post) -> Result<Taken, SdkError> {
    let txn = host.db.begin()?;
    txn.execute_with_args(
        "INSERT INTO studio_suggestion \
           (contest_id, version, list, screens, engine, made_at_ms) \
         VALUES ($1, 0, '[]'::jsonb, false, '', 0) ON CONFLICT (contest_id) DO NOTHING",
        &[Value::from(contest_id)],
    )?;
    let row: StoredRow = txn
        .query_one_with_args(
            &format!(
                "SELECT s.version, s.list, s.screens, \
                        ({}) / 1000.0 AS contest_seconds \
                 FROM studio_suggestion s \
                 JOIN contest c ON c.id = s.contest_id \
                 WHERE s.contest_id = $1 FOR UPDATE OF s",
                elapsed_ms_sql("c", "now()")
            ),
            &[Value::from(contest_id)],
        )?
        .ok_or_else(|| SdkError::Other("the suggestions row is gone".into()))?;
    let before = parse_list(row.list)?;
    let changed = before != post.list || row.screens != post.screens;
    let version = if changed {
        row.version + 1
    } else {
        row.version
    };
    let list = serde_json::to_value(&post.list).map_err(|e| SdkError::Other(e.to_string()))?;
    txn.execute_with_args(
        "UPDATE studio_suggestion SET version = $2, list = $3::jsonb, screens = $4, \
           engine = $5, made_at_ms = $6, top = $7::jsonb, received_at = now() \
         WHERE contest_id = $1",
        &[
            Value::from(contest_id),
            Value::from(version),
            Value::from(list.to_string()),
            Value::from(post.screens),
            Value::from(post.engine.as_str()),
            Value::from(post.made_at_ms),
            Value::from(
                serde_json::to_string(&post.top).map_err(|e| SdkError::Other(e.to_string()))?,
            ),
        ],
    )?;
    let seconds = row.contest_seconds.unwrap_or(0.0).floor() as i64;
    let (shown, gone) = changes(&before, &post.list, seconds);
    let entries = shown.into_iter().map(|each| ("shown", each)).chain(
        gone.into_iter()
            .map(|(each, expired)| (if expired { "expired" } else { "dropped" }, each)),
    );
    for (action, each) in entries {
        let json = |value: Result<Value, serde_json::Error>| {
            value
                .map(|value| value.to_string())
                .map_err(|e| SdkError::Other(e.to_string()))
        };
        txn.execute_with_args(
            "INSERT INTO studio_suggestion_log \
               (contest_id, action, suggestion_id, shot, reason, stakes, engine, at) \
             VALUES ($1, $2, $3, $4::jsonb, $5::jsonb, $6, $7, now())",
            &[
                Value::from(contest_id),
                Value::from(action),
                Value::from(each.id.as_str()),
                Value::from(json(serde_json::to_value(&each.shot))?),
                Value::from(json(serde_json::to_value(&each.reason))?),
                serde_json::to_value(each.stakes).map_err(|e| SdkError::Other(e.to_string()))?,
                Value::from(post.engine.as_str()),
            ],
        )?;
    }
    if changed {
        txn.execute_with_args(
            "DELETE FROM studio_suggestion_log WHERE contest_id = $1 AND id <= \
               (SELECT id FROM studio_suggestion_log WHERE contest_id = $1 \
                ORDER BY id DESC OFFSET $2 LIMIT 1)",
            &[Value::from(contest_id), Value::from(LOG_MAX)],
        )?;
    }
    txn.commit()?;
    Ok(Taken { version, changed })
}

/// One logged suggestion: `shown` when it first appeared, `expired` or
/// `dropped` when it went, at UTC text `at`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LoggedSuggestion {
    pub action: String,
    pub id: String,
    #[cfg_attr(test, ts(type = "unknown"))]
    pub shot: Value,
    #[cfg_attr(test, ts(type = "unknown"))]
    pub reason: Value,
    pub stakes: String,
    pub engine: String,
    pub at: String,
}

/// The first `limit` logged suggestions of `contest_id`, oldest first, for
/// the log's export.
pub fn export_log(
    host: &Host,
    contest_id: i32,
    limit: i64,
) -> Result<Vec<LoggedSuggestion>, SdkError> {
    host.db.query_with_args(
        &format!(
            "SELECT action, suggestion_id AS id, shot, reason, stakes, \
                    engine, {} AS at \
             FROM studio_suggestion_log WHERE contest_id = $1 ORDER BY id LIMIT $2",
            crate::store::utc_text("at")
        ),
        &[Value::from(contest_id), Value::from(limit)],
    )
}

#[derive(Deserialize)]
struct ReadRow {
    version: i64,
    list: Value,
    screens: bool,
    engine: String,
    heard_ms_ago: Option<f64>,
    contest_seconds: Option<f64>,
}

/// Contest `contest_id`'s list as readers get it ([`serve`]), each team
/// judged by `showable` with the screens the list was made for.
pub fn read(
    host: &Host,
    contest_id: i32,
    showable: impl Fn(i32, bool) -> bool,
) -> Result<Served, SdkError> {
    let row: Option<ReadRow> = host.db.query_one_with_args(
        &format!(
            "SELECT s.version, s.list, s.screens, s.engine, \
                    extract(epoch FROM now() - s.received_at)::float8 * 1000 AS heard_ms_ago, \
                    ({}) / 1000.0 AS contest_seconds \
             FROM studio_suggestion s JOIN contest c ON c.id = s.contest_id \
             WHERE s.contest_id = $1",
            elapsed_ms_sql("c", "now()")
        ),
        &[Value::from(contest_id)],
    )?;
    let Some(row) = row else {
        return Ok(serve(None, 0, |_| true, &HashSet::new()));
    };
    let Some(heard) = row.heard_ms_ago else {
        return Ok(serve(None, 0, |_| true, &HashSet::new()));
    };
    let screens = row.screens;
    let list = parse_list(row.list)?;
    let taken = taken(host, contest_id, &list)?;
    Ok(serve(
        Some((row.version, heard.round() as i64, row.engine, list)),
        row.contest_seconds.unwrap_or(0.0).floor() as i64,
        |team| showable(team, screens),
        &taken,
    ))
}

/// Keeps `next` as the feeds Auto is likely to cut to next; true when they
/// changed.
pub fn note_next(host: &Host, contest_id: i32, next: Option<&NextFeeds>) -> Result<bool, SdkError> {
    let next = next
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| SdkError::Other(e.to_string()))?;
    let changed = host.db.execute_with_args(
        "UPDATE studio_suggestion SET next_feeds = $2::jsonb \
         WHERE contest_id = $1 AND next_feeds IS DISTINCT FROM $2::jsonb",
        &[Value::from(contest_id), Value::from(next)],
    )?;
    Ok(changed > 0)
}

/// The ids in `list` whose shot went on air, taken by hand or by Auto,
/// since the story was first shown: the director has told it, so it is not
/// offered again. A shot taken with more params (a view of the team) counts.
fn taken(host: &Host, contest_id: i32, list: &[Suggestion]) -> Result<HashSet<String>, SdkError> {
    #[derive(Deserialize)]
    struct Id {
        id: String,
    }
    if list.is_empty() {
        return Ok(HashSet::new());
    }
    let ids: Vec<&str> = list.iter().map(|each| each.id.as_str()).collect();
    let rows: Vec<Id> = host.db.query_with_args(
        "SELECT s.suggestion_id AS id \
         FROM (SELECT suggestion_id, shot, min(at) AS began FROM studio_suggestion_log \
               WHERE contest_id = $1 AND action = 'shown' \
                 AND suggestion_id IN (SELECT jsonb_array_elements_text($2::jsonb)) \
               GROUP BY suggestion_id, shot) s \
         WHERE EXISTS (SELECT 1 FROM studio_show_log m \
                       WHERE m.contest_id = $1 AND m.action IN ('take', 'auto-cut') \
                         AND m.at >= s.began \
                         AND m.shot->>'scene' = s.shot->>'scene' \
                         AND COALESCE(m.shot->'params', '{}'::jsonb) \
                             @> COALESCE(s.shot->'params', '{}'::jsonb))",
        &[
            Value::from(contest_id),
            Value::from(serde_json::to_string(&ids).map_err(|e| SdkError::Other(e.to_string()))?),
        ],
    )?;
    Ok(rows.into_iter().map(|row| row.id).collect())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::capture::AgentView;
    use crate::relay::{FeedStatus, TeamFeedStatus};

    fn teams() -> Roster {
        Roster {
            teams: [7, 8, 9].into_iter().collect(),
            labels: ["A", "C", "甲"].into_iter().map(String::from).collect(),
        }
    }

    fn post(list: serde_json::Value) -> Result<Post, serde_json::Error> {
        serde_json::from_value(json!({
            "engine": "broccoli-studio-engine/0.1.0",
            "made_at_ms": 1,
            "screens": true,
            "list": list,
            "top": [8, 7],
        }))
    }

    fn first_solve(id: &str, team: i32) -> serde_json::Value {
        json!({
            "id": id,
            "shot": { "scene": "team", "params": { "team": team } },
            "reason": { "key": "first-solve", "team": team, "problem": "C" },
            "stakes": "high",
            "expires_at_seconds": 600,
        })
    }

    #[test]
    fn a_post_of_the_engine_shape_is_taken() {
        let post = post(json!([first_solve("first-solve:7:C", 7), {
            "id": "freeze-soon",
            "shot": { "scene": "board", "params": {} },
            "reason": { "key": "freeze-soon", "minutes": 4 },
            "stakes": "filler",
            "expires_at_seconds": 3600,
        }]))
        .unwrap();
        assert_eq!(check(&post), Ok(()));
        assert_eq!(post.list[0].team(), Some(7));
        // A label is the contest's own, whatever its letters.
        let named = super::Post {
            list: vec![
                serde_json::from_value(json!({
                    "id": "first-solve:7:甲",
                    "shot": { "scene": "team", "params": { "team": 7 } },
                    "reason": { "key": "first-solve", "team": 7, "problem": "甲" },
                    "stakes": "high",
                    "expires_at_seconds": 600,
                }))
                .unwrap(),
            ],
            ..post.clone()
        };
        assert_eq!(check(&named), Ok(()));
        assert_eq!(known(named.clone(), &teams()), named);
        assert_eq!(post.list[1].team(), None);
    }

    #[test]
    fn a_refusal_line_names_the_contest_the_reason_and_what_went_unsaid() {
        assert_eq!(
            refusal_line(4, "A suggestion names team 9, not in the contest", 0),
            "Refused the director's suggestions for contest 4: \
             A suggestion names team 9, not in the contest"
        );
        assert!(refusal_line(4, "bad", 12).ends_with("bad (12 more refused since the last line)"));
        // A reason that quotes the post stays one line, and short.
        let long = refusal_line(4, &format!("line\nbreak{}", "x".repeat(500)), 0);
        assert!(!long.contains('\n'));
        assert!(long.ends_with('…'));
        assert!(long.chars().count() < 300);
    }

    #[test]
    fn a_label_with_a_space_is_taken_in_the_engines_escaped_id() {
        let roster = Roster {
            labels: ["B 2"].into_iter().map(String::from).collect(),
            ..teams()
        };
        let waiting = |id: &str| {
            post(json!([{
                "id": id,
                "shot": { "scene": "team", "params": { "team": 8 } },
                "reason": { "key": "waiting", "team": 8, "problem": "B 2" },
                "stakes": "high",
                "expires_at_seconds": 600,
            }]))
            .unwrap()
        };
        let escaped = waiting("waiting:8:B%202");
        assert_eq!(check(&escaped), Ok(()));
        assert_eq!(known(escaped.clone(), &roster), escaped);
        assert!(check(&waiting("waiting:8:B 2")).is_err());
    }

    #[test]
    fn unknown_reasons_fields_and_values_are_refused_by_shape() {
        let unknown_key = json!([{
            "id": "x", "shot": { "scene": "board" },
            "reason": { "key": "free-text", "text": "anything" },
            "stakes": "high", "expires_at_seconds": 1,
        }]);
        assert!(post(unknown_key).is_err());
        let extra_field = json!([{
            "id": "x", "shot": { "scene": "board" },
            "reason": { "key": "new-leader", "team": 7, "note": "hi" },
            "stakes": "high", "expires_at_seconds": 1,
        }]);
        assert!(post(extra_field).is_err());
        let score = json!([{
            "id": "x", "shot": { "scene": "board" },
            "reason": { "key": "new-leader", "team": 7 },
            "stakes": "high", "expires_at_seconds": 1, "weight": 9,
        }]);
        assert!(post(score).is_err());
        let stakes = json!([{
            "id": "x", "shot": { "scene": "board" },
            "reason": { "key": "new-leader", "team": 7 },
            "stakes": "urgent", "expires_at_seconds": 1,
        }]);
        assert!(post(stakes).is_err());
    }

    #[test]
    fn a_post_is_checked_against_its_bounds() {
        let refused = |list: serde_json::Value| check(&post(list).unwrap()).is_err();
        // One suggestion past the most a list holds.
        let over: Vec<_> = (0..=MAX_SUGGESTIONS)
            .map(|i| first_solve(&format!("s{i}"), 7))
            .collect();
        assert!(refused(json!(over)));
        assert!(!refused(json!(over[..MAX_SUGGESTIONS])));
        // An id used twice.
        assert!(refused(json!([first_solve("a", 7), first_solve("a", 8)])));
        // A shot that shows another team than its reason names.
        assert!(refused(json!([{
            "id": "a", "shot": { "scene": "team", "params": { "team": 8 } },
            "reason": { "key": "new-leader", "team": 7 },
            "stakes": "high", "expires_at_seconds": 1,
        }])));
        // A scene the engine never proposes.
        assert!(refused(json!([{
            "id": "a", "shot": { "scene": "slate", "params": { "slate": 1 } },
            "reason": { "key": "new-leader", "team": 7 },
            "stakes": "high", "expires_at_seconds": 1,
        }])));
        // A shot's problem that is no label.
        assert!(refused(json!([{
            "id": "a", "shot": { "scene": "first-solve", "params": { "problem": 3 } },
            "reason": { "key": "first-solve", "team": 7, "problem": "C" },
            "stakes": "high", "expires_at_seconds": 1,
        }])));
        // An id with spaces, and an expiry past any contest.
        assert!(refused(json!([first_solve("two words", 7)])));
        let mut late = first_solve("a", 7);
        late["expires_at_seconds"] = json!(CONTEST_MAX_SECONDS + 1);
        assert!(refused(json!([late])));
        // A verdict's time before the epoch or past the year 3000; one in
        // range is taken.
        for at in [-1, VERDICT_AT_MAX_MS + 1] {
            let mut odd = first_solve("a", 7);
            odd["verdict_at_ms"] = json!(at);
            assert!(refused(json!([odd])), "{at}");
        }
        let mut timed = first_solve("a", 7);
        timed["verdict_at_ms"] = json!(1_800_000_000_000_i64);
        assert!(!refused(json!([timed])));
    }

    #[test]
    fn a_suggestion_naming_what_the_contest_has_not_goes_alone() {
        let board = |id: &str, reason: serde_json::Value| {
            json!({
                "id": id, "shot": { "scene": "board" }, "reason": reason,
                "stakes": "normal", "expires_at_seconds": 1,
            })
        };
        let mut mixed = post(json!([
            first_solve("no-team", 99),
            board("no-passed", json!({ "key": "about-to-pass", "team": 7, "problem": "C", "passes": 99 })),
            board("no-problem", json!({ "key": "waiting", "team": 7, "problem": "Z" })),
            {
                "id": "no-shown-problem",
                "shot": { "scene": "first-solve", "params": { "problem": "Z" } },
                "reason": { "key": "first-solve", "team": 7, "problem": "C" },
                "stakes": "high", "expires_at_seconds": 1,
            },
            first_solve("kept", 7),
            board("freeze-soon", json!({ "key": "freeze-soon", "minutes": 4 })),
        ]))
        .unwrap();
        mixed.top = vec![8, 99, 7];
        assert_eq!(check(&mixed), Ok(()));
        let kept = known(mixed, &teams());
        let ids: Vec<&str> = kept.list.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["kept", "freeze-soon"]);
        assert_eq!(kept.top, [8, 7]);
    }

    #[test]
    fn a_verdict_ahead_of_the_server_refuses_the_post_and_an_old_one_goes_untimed() {
        let now = 1_800_000_000_000_i64;
        let at = |verdict: i64| {
            let mut one = first_solve("a", 7);
            one["verdict_at_ms"] = json!(verdict);
            timed(post(json!([one])).unwrap(), now).map(|post| post.list[0].verdict_at_ms)
        };
        assert_eq!(at(now), Ok(Some(now)));
        assert!(at(now + VERDICT_AHEAD_MS).is_ok());
        assert!(at(now + VERDICT_AHEAD_MS + 1).is_err());
        let oldest = now - VERDICT_MAX_AGE_MS;
        assert_eq!(at(oldest), Ok(Some(oldest)));
        // Forty minutes into a pause, the story is still news.
        assert_eq!(at(oldest - 1), Ok(None));
    }

    fn relay(heard: Option<f64>, cam: FeedState, screen: FeedState) -> RelayStatus {
        let feed = |state| FeedStatus {
            state,
            readers: 0,
            kbps: None,
        };
        RelayStatus {
            heard_secs_ago: heard,
            addresses: Vec::new(),
            up: 0,
            expected: 2,
            teams: vec![TeamFeedStatus {
                user_id: 7,
                username: "t7".into(),
                display_name: "T7".into(),
                room: None,
                seat: None,
                cam: feed(cam),
                screen: feed(screen),
                cam_thumb: feed(FeedState::Never),
                screen_thumb: feed(FeedState::Never),
            }],
        }
    }

    #[test]
    fn a_team_is_showable_only_on_a_fresh_report_of_the_feed_it_plays() {
        use FeedState::{Down, Up};
        // No relay: the card alone goes on air.
        assert!(showable(7, None, None, true, false));
        let up = relay(Some(2.0), Up, Up);
        assert!(showable(7, Some(&up), None, true, false));
        // A report older than three of the relay's is no word at all, and
        // none yet is none.
        assert!(showable(
            7,
            Some(&relay(Some(RELAY_FRESH_SECS), Up, Up)),
            None,
            true,
            false
        ));
        assert!(!showable(
            7,
            Some(&relay(Some(RELAY_FRESH_SECS + 0.1), Up, Up)),
            None,
            true,
            false
        ));
        assert!(!showable(7, Some(&relay(None, Up, Up)), None, true, false));
        // The feed the shot plays: the screen while screens may go on air.
        let no_screen = relay(Some(1.0), Up, Down);
        assert!(!showable(7, Some(&no_screen), None, true, false));
        assert!(showable(7, Some(&no_screen), None, false, false));
        // A team the relay does not list.
        assert!(!showable(8, Some(&up), None, true, false));
    }

    #[test]
    fn a_cold_feed_is_shown_by_hand_but_never_cut_to_by_auto() {
        use FeedState::{Cold, Up};
        let cold = relay(Some(1.0), Cold, Up);
        assert!(showable(7, Some(&cold), None, false, false));
        assert!(!showable(7, Some(&cold), None, false, true));
        assert!(showable(7, Some(&cold), None, true, true));
    }

    #[test]
    fn a_paused_stopped_or_unconfirmed_machine_keeps_its_team_off_air() {
        let up = relay(Some(1.0), FeedState::Up, FeedState::Up);
        let agent = |stopped, reenrolled| AgentView {
            id: 1,
            hostname: "lab-1".into(),
            user_id: Some(7),
            username: None,
            display_name: None,
            room: None,
            seat: None,
            stopped,
            seen_secs_ago: Some(1.0),
            report: None,
            reenrolled,
            identity_changed: false,
            plan_team: None,
            plan_machine: None,
        };
        let capture = |paused, agents| CaptureView {
            after_end: false,
            over: false,
            code: None,
            code_expires_in_secs: None,
            paused,
            thumbs: false,
            activity: false,
            on_demand: false,
            started: true,
            guessing: false,
            agents,
            teams: Vec::new(),
        };
        assert!(showable(
            7,
            Some(&up),
            Some(&capture(false, vec![agent(false, false)])),
            true,
            false
        ));
        assert!(!showable(
            7,
            Some(&up),
            Some(&capture(true, vec![agent(false, false)])),
            true,
            false
        ));
        assert!(!showable(
            7,
            Some(&up),
            Some(&capture(false, vec![agent(true, false)])),
            true,
            false
        ));
        assert!(!showable(
            7,
            Some(&up),
            Some(&capture(false, vec![agent(false, true)])),
            true,
            false
        ));
        let over = CaptureView {
            over: true,
            ..capture(false, vec![agent(false, false)])
        };
        assert!(!showable(7, Some(&up), Some(&over), true, false));
    }

    fn listed(ids: &[(&str, i32, i64)]) -> Vec<Suggestion> {
        ids.iter()
            .map(|(id, team, expires)| {
                let mut value = first_solve(id, *team);
                value["expires_at_seconds"] = json!(expires);
                serde_json::from_value(value).unwrap()
            })
            .collect()
    }

    #[test]
    fn readers_get_nothing_once_the_list_is_stale_and_only_showable_news() {
        let list = listed(&[("a", 7, 100), ("b", 8, 50), ("c", 9, 100)]);
        let none = HashSet::new();
        let fresh = serve(
            Some((3, STALE_MS, "e".into(), list.clone())),
            60,
            |team| team != 9,
            &none,
        );
        assert!(!fresh.stale);
        // b expired at 50; c's team may not go on air.
        assert_eq!(
            fresh.list.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            ["a"]
        );
        let stale = serve(
            Some((3, STALE_MS + 1, "e".into(), list)),
            60,
            |_| true,
            &none,
        );
        assert!(stale.stale);
        assert!(stale.list.is_empty());
        assert_eq!(stale.heard_ms_ago, Some(STALE_MS + 1));
        // A heartbeat a second late, or one lost, leaves the list standing.
        for late in [HEARTBEAT_MS + 1_000, 2 * HEARTBEAT_MS + 500] {
            assert!(!serve(Some((3, late, "e".into(), Vec::new())), 60, |_| true, &none).stale);
        }
        let never = serve(None, 60, |_| true, &none);
        assert!(never.stale && never.heard_ms_ago.is_none() && never.list.is_empty());
    }

    #[test]
    fn readers_get_the_first_five_not_yet_taken() {
        let list = listed(&[
            ("a", 1, 100),
            ("b", 2, 100),
            ("c", 3, 100),
            ("d", 4, 100),
            ("e", 5, 100),
            ("f", 6, 100),
            ("g", 7, 100),
        ]);
        let taken: HashSet<String> = ["b".to_string()].into();
        let served = serve(Some((3, 0, "e".into(), list)), 60, |_| true, &taken);
        assert_eq!(
            served
                .list
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>(),
            ["a", "c", "d", "e", "f"]
        );
    }

    #[test]
    fn the_log_hears_what_was_first_shown_and_what_went_and_why() {
        let before = listed(&[("a", 7, 100), ("b", 8, 50)]);
        let after = listed(&[("a", 7, 100), ("c", 9, 100)]);
        let (shown, gone) = changes(&before, &after, 60);
        assert_eq!(
            shown.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            ["c"]
        );
        // b went because it expired at 50, by contest second 60.
        assert_eq!(gone.len(), 1);
        assert_eq!((gone[0].0.id.as_str(), gone[0].1), ("b", true));
        let (_, dropped) = changes(&after, &before, 60);
        // c went before it expired: the engine dropped it.
        assert!(dropped.iter().any(|(s, expired)| s.id == "c" && !expired));
    }
}
