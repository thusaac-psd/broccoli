//! The director: studio's broadcast engine run against the contest's public
//! board and run feeds, its ranked list of suggestions posted to studio for
//! the console, the MC's tablet and Auto to read.
//!
//! It reads with a `director` broadcast key, as an overlay does: the board,
//! then every run once by paging the run feed (`after`) and the latest runs
//! after that ([`Source`]). It reads every [`READ_EVERY`], since a broadcast
//! key hears no event when a run is judged, and posts the whole list when it
//! changes, and the same list again every [`HEARTBEAT`] when it does not, so
//! studio can tell a quiet contest from an engine that stopped. A read or a
//! post that fails is tried again with backoff; a key the server refuses
//! ends the run ([`Refused`]), since no retry helps until it is replaced.
//! While the contest hides its standings or runs from the public it has
//! nothing to tell, so it posts an empty list and its heartbeat says why.
//!
//! It runs inside the relay when the relay finds a director key beside its
//! own, and on its own (`broccoli-feeds director run`) where there is no
//! relay. Either way it reports to Operations as a watched source of kind
//! [`KIND`].

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::Context;
use broccoli_server_sdk::board_feed::BoardFeed;
use broccoli_server_sdk::run_feed::RunFeed;
use broccoli_studio_engine::{Engine, HEARTBEAT_MS, Suggestion};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};

use crate::clics::model::Reading;
use crate::clics::source::{FeedHidden, KeyRefused, Reader, Source};
use crate::operations::{Conditions, Operations};
use crate::relay::Refused;

/// How often the contest is read and the list made again.
pub const READ_EVERY: Duration = Duration::from_secs(1);

/// The longest the director goes without posting: the engine's heartbeat.
pub const HEARTBEAT: Duration = Duration::from_millis(HEARTBEAT_MS as u64);

/// How often the director tells Operations it is up.
pub const BEAT_EVERY: Duration = Duration::from_secs(2);

/// The kind of source the director reports as.
pub const KIND: &str = "director";

/// The name it reports under unless told.
pub const DEFAULT_SOURCE: &str = "director";

const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// The waits after each failure in a row, then the last, repeated.
const BACKOFF: [Duration; 4] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
];

/// The engine's name and version as a post carries them, for studio's log.
pub const ENGINE: &str = concat!("broccoli-feeds/", env!("CARGO_PKG_VERSION"));

pub struct DirectorOptions {
    /// The server's address, such as `http://10.0.0.2:3000`.
    pub server: String,
    pub contest_id: i32,
    /// A director key of the contest.
    pub key: String,
    /// The name it reports to Operations under.
    pub source: String,
}

/// Contest time at the moment of `reading`, in whole seconds, as the engine
/// counts it: from the server's own clock, every pause counted. It goes on
/// past the end, as studio's own does, so the last stories grow old.
pub fn contest_seconds(reading: &Reading) -> i64 {
    (reading.at_ms - reading.contest.start_ms()).div_euclid(1000)
}

/// Whether the list asks for teams' screens: while the board this key reads
/// shows every team and holds nothing back. Studio decides whether a screen
/// goes on air; this only says the engine's reading would allow it.
pub fn screens(board: &BoardFeed) -> bool {
    board.full && !board.held_back
}

/// How many teams of the board a post names as its top: studio keeps their
/// feeds warm.
pub const TOP: usize = 10;

/// The first [`TOP`] teams of `board`, leader first; none from a board that
/// does not show every team.
pub fn top(board: &BoardFeed) -> Vec<i32> {
    if !board.full {
        return Vec::new();
    }
    board.rows.iter().take(TOP).map(|row| row.user_id).collect()
}

/// The body of a post: the whole list, best first, and the board's top.
pub fn post_body(list: &[Suggestion], screens: bool, top: &[i32], made_at_ms: i64) -> Value {
    json!({
        "engine": ENGINE,
        "made_at_ms": made_at_ms,
        "screens": screens,
        "list": list,
        "top": top,
    })
}

/// What was last posted, and when: whether the next list is due.
#[derive(Debug, Default)]
pub struct Posting {
    last: Option<(Vec<Suggestion>, bool)>,
    at: Option<Instant>,
}

impl Posting {
    /// Whether a list is due at `now`: it differs from the last posted, or
    /// a heartbeat has passed since.
    pub fn due(&self, list: &[Suggestion], screens: bool, now: Instant) -> bool {
        let same = self
            .last
            .as_ref()
            .is_some_and(|(last, was)| last.as_slice() == list && *was == screens);
        !same
            || self
                .at
                .is_none_or(|at| now.saturating_duration_since(at) >= HEARTBEAT)
    }

    /// Notes `list` posted at `now`.
    pub fn posted(&mut self, list: Vec<Suggestion>, screens: bool, now: Instant) {
        self.last = Some((list, screens));
        self.at = Some(now);
    }

    /// When a list was last posted.
    pub fn at(&self) -> Option<Instant> {
        self.at
    }
}

/// How studio answered a post.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    Taken,
    /// The list was refused as malformed or naming what the contest has
    /// not: an engine fault, reported and posted again at the next change.
    Invalid(String),
    /// Over the rate cap.
    Busy,
}

/// Studio's answer to a post with `status` and `body`; an error for a key
/// refused ([`Refused`]) or anything a retry may change.
pub fn answer(status: reqwest::StatusCode, body: &str) -> anyhow::Result<Answer> {
    let body: String = body.chars().take(300).collect();
    match status {
        s if s.is_success() => Ok(Answer::Taken),
        reqwest::StatusCode::TOO_MANY_REQUESTS => Ok(Answer::Busy),
        reqwest::StatusCode::BAD_REQUEST | reqwest::StatusCode::UNPROCESSABLE_ENTITY => {
            Ok(Answer::Invalid(body))
        }
        reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN => {
            Err(anyhow::anyhow!(Refused(format!(
                "studio answered {status} to the director key: {body}"
            ))))
        }
        _ => anyhow::bail!("studio answered {status} to the suggestions: {body}"),
    }
}

/// Why studio refused a list of `posted` suggestions, in words Operations
/// can act on: a server that takes fewer suggestions a list than this
/// program posts is older than it, and is updated with it.
pub fn plain_refusal(why: &str, posted: usize) -> String {
    let takes = why
        .split("at most ")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .and_then(|count| count.parse::<usize>().ok())
        .filter(|_| why.contains(" suggestions"));
    match takes {
        Some(takes) if takes < posted => format!(
            "Too many suggestions: the server takes {takes} a list and this relay posts \
             {posted}. Update the server to the relay's version."
        ),
        _ => why.to_owned(),
    }
}

/// Where contest `contest_id`'s suggestions are posted on `server`.
pub fn suggestions_url(server: &str, contest_id: i32) -> String {
    format!(
        "{}/api/v1/p/studio/api/plugins/studio/contests/{contest_id}/suggestions",
        server.trim_end_matches('/')
    )
}

/// How the director stands, as its heartbeat tells Operations.
#[derive(Debug, Default)]
struct Health {
    /// How many suggestions the last list held.
    suggestions: usize,
    /// The contest hides what the suggestions are made from.
    hidden: bool,
    /// The latest failure, cleared by the next read and post that work.
    error: Option<String>,
}

impl Health {
    fn showing(&self) -> String {
        if self.hidden {
            return "no suggestions: the standings are hidden from the public".to_owned();
        }
        match self.suggestions {
            0 => "no suggestions".to_owned(),
            1 => "1 suggestion".to_owned(),
            n => format!("{n} suggestions"),
        }
    }
}

/// Runs the director until `stop`. Ends with [`Refused`] when the server
/// refuses the key.
pub async fn run(options: DirectorOptions, stop: CancellationToken) -> anyhow::Result<()> {
    let client = reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .build()
        .context("the HTTP client")?;
    let mut source = Source::new(
        client.clone(),
        &options.server,
        options.contest_id,
        Reader::Key(options.key.clone()),
    );
    let url = suggestions_url(&options.server, options.contest_id);
    let ops = Operations::new(
        client.clone(),
        &options.server,
        options.contest_id,
        &options.key,
        &options.source,
    );
    let mut engine = Engine::new();
    let mut posting = Posting::default();
    let mut health = Health::default();
    let mut raised = Conditions::default();
    let mut failures = 0usize;
    let mut beat_at: Option<Instant> = None;
    info!(contest = options.contest_id, "the director is running");
    loop {
        let now = Instant::now();
        let step = step(
            &client,
            &url,
            &options.key,
            &mut source,
            &mut engine,
            &mut posting,
            now,
        )
        .await;
        match step {
            Ok(Step {
                suggestions,
                hidden,
                invalid,
            }) => {
                if let Some(why) = hidden.as_ref().filter(|_| !health.hidden) {
                    info!("no suggestions for now: {why}");
                }
                health.hidden = hidden.is_some();
                if failures > 0 {
                    info!("the director reads and posts again");
                }
                failures = 0;
                health.suggestions = suggestions;
                health.error = invalid.clone();
                if let Some(why) = invalid {
                    warn!("studio refused the suggestions: {why}");
                    if raised.due("suggestions-refused", now) {
                        let ops = ops.clone();
                        let summary = format!("Studio refused the director's suggestions: {why}");
                        tokio::spawn(
                            async move { ops.issue("suggestions-refused", &summary).await },
                        );
                    }
                }
            }
            Err(e) if e.downcast_ref::<Refused>().is_some() => return Err(e),
            Err(e) if e.downcast_ref::<KeyRefused>().is_some() => {
                return Err(anyhow::anyhow!(Refused(format!("{e:#}"))));
            }
            Err(e) => {
                failures += 1;
                let error = format!("{e:#}");
                warn!("the director: {error}");
                if raised.due("director", now) {
                    let ops = ops.clone();
                    let summary = error.clone();
                    tokio::spawn(async move { ops.issue("director", &summary).await });
                }
                health.error = Some(error);
            }
        }
        if beat_at.is_none_or(|at| now.saturating_duration_since(at) >= BEAT_EVERY) {
            beat_at = Some(now);
            let ops = ops.clone();
            let showing = health.showing();
            let degraded = health.error.is_some();
            let age = posting.at().map(|at| at.elapsed());
            tokio::spawn(async move { ops.heartbeat(KIND, &showing, degraded, age).await });
        }
        let wait = match failures {
            0 => READ_EVERY,
            n => BACKOFF[(n - 1).min(BACKOFF.len() - 1)],
        };
        tokio::select! {
            () = stop.cancelled() => return Ok(()),
            () = tokio::time::sleep(wait) => {}
        }
    }
}

/// How often the relay looks at its director key file.
pub const KEY_CHECK: Duration = Duration::from_secs(5);

/// The director key in `file`: none while the file is missing or empty.
pub fn read_key(file: &Path) -> anyhow::Result<Option<String>> {
    match std::fs::read_to_string(file) {
        Ok(key) => Ok(Some(key.trim().to_owned()).filter(|key| !key.is_empty())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => {
            Err(e).with_context(|| format!("reading the director key from {}", file.display()))
        }
    }
}

/// Runs the director inside the relay while `file` holds a director key,
/// until `stop`: a key put there starts it, a new one restarts it with that
/// key, and a key removed stops it, all without restarting the relay. A key
/// the server refused is not tried again until the file holds another.
pub async fn run_from_file(
    file: PathBuf,
    server: String,
    contest_id: i32,
    stop: CancellationToken,
) {
    let mut current: Option<(String, CancellationToken)> = None;
    let mut unreadable = false;
    loop {
        let key = match read_key(&file) {
            Ok(key) => {
                unreadable = false;
                key
            }
            Err(e) => {
                if !unreadable {
                    warn!("{e:#}");
                }
                unreadable = true;
                current.as_ref().map(|(key, _)| key.clone())
            }
        };
        if key.as_deref() != current.as_ref().map(|(key, _)| key.as_str()) {
            if let Some((_, running)) = current.take() {
                running.cancel();
                info!("the director key changed or went: the director inside the relay stops");
            }
            if let Some(key) = key {
                let running = stop.child_token();
                let options = DirectorOptions {
                    server: server.clone(),
                    contest_id,
                    key: key.clone(),
                    source: DEFAULT_SOURCE.to_owned(),
                };
                info!(file = %file.display(), "found a director key: the director runs inside the relay");
                let ended = running.clone();
                tokio::spawn(async move {
                    if let Err(e) = run(options, ended).await {
                        error!(
                            "the director inside the relay stopped until its key is replaced: {e:#}"
                        );
                    }
                });
                current = Some((key, running));
            }
        }
        tokio::select! {
            () = stop.cancelled() => return,
            () = tokio::time::sleep(KEY_CHECK) => {}
        }
    }
}

/// What one read and post came to.
struct Step {
    suggestions: usize,
    /// Why the contest gives nothing to make suggestions from, when it hides
    /// its standings or runs from the public.
    hidden: Option<String>,
    /// Why studio refused the list, when it did.
    invalid: Option<String>,
}

/// The list one read makes, and what its post says with it.
#[derive(Default)]
struct Made {
    list: Vec<Suggestion>,
    screens: bool,
    top: Vec<i32>,
    at_ms: i64,
}

/// Reads the contest once and makes the list. A contest that hides its
/// standings or runs makes an empty one, and an engine that starts afresh once
/// they show, since it has seen nothing in between.
async fn make(
    source: &mut Source,
    engine: &mut Engine,
    now: Instant,
) -> anyhow::Result<(Made, Option<String>)> {
    let reading = match source.read(now).await {
        Ok(reading) => reading,
        Err(e) => {
            let Some(hidden) = e.downcast_ref::<FeedHidden>() else {
                return Err(e);
            };
            let why = hidden.to_string();
            *engine = Engine::new();
            let made = Made {
                at_ms: hidden.at_ms,
                ..Made::default()
            };
            return Ok((made, Some(why)));
        }
    };
    let seconds = contest_seconds(&reading);
    let feed = RunFeed {
        held_back: reading.board.held_back,
        runs: reading.runs,
        more: false,
    };
    let made = Made {
        list: engine.read(&reading.board, &feed, seconds),
        screens: screens(&reading.board),
        top: top(&reading.board),
        at_ms: reading.at_ms,
    };
    Ok((made, None))
}

/// Reads the contest once, makes the list and posts it when it is due.
async fn step(
    client: &reqwest::Client,
    url: &str,
    key: &str,
    source: &mut Source,
    engine: &mut Engine,
    posting: &mut Posting,
    now: Instant,
) -> anyhow::Result<Step> {
    let (made, hidden) = make(source, engine, now).await?;
    let Made {
        list,
        screens,
        top,
        at_ms,
    } = made;
    let suggestions = list.len();
    if !posting.due(&list, screens, now) {
        return Ok(Step {
            suggestions,
            hidden,
            invalid: None,
        });
    }
    let response = client
        .post(url)
        .header("X-Broadcast-Key", key)
        .json(&post_body(&list, screens, &top, at_ms))
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("posting the suggestions: {}", e.without_url()))?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    let invalid = match answer(status, &body)? {
        Answer::Taken => None,
        Answer::Busy => {
            return Ok(Step {
                suggestions,
                hidden,
                invalid: None,
            });
        }
        Answer::Invalid(why) => Some(plain_refusal(&why, list.len())),
    };
    posting.posted(list, screens, now);
    Ok(Step {
        suggestions,
        hidden,
        invalid,
    })
}

#[cfg(test)]
mod tests {
    use broccoli_studio_engine::{Reason, Shot, Stakes};
    use reqwest::StatusCode;

    use super::*;
    use crate::clics::model::HostContest;

    fn suggestion(id: &str) -> Suggestion {
        Suggestion {
            id: id.to_owned(),
            shot: Shot {
                scene: "board",
                params: serde_json::Map::new(),
            },
            reason: Reason::FreezeSoon { minutes: 5 },
            stakes: Stakes::Normal,
            expires_at_seconds: 600,
            verdict_at_ms: None,
        }
    }

    #[test]
    fn a_list_is_posted_when_it_changes_and_again_every_heartbeat() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let list = vec![suggestion("a")];
        let mut posting = Posting::default();
        assert!(posting.due(&list, true, at(0)), "the first list");
        posting.posted(list.clone(), true, at(0));
        assert!(!posting.due(&list, true, at(1_000)), "the same list");
        assert!(posting.due(&[], true, at(1_000)), "a changed list");
        assert!(posting.due(&list, false, at(1_000)), "screens changed");
        assert!(
            posting.due(&list, true, at(HEARTBEAT_MS as u64)),
            "a heartbeat"
        );
    }

    #[test]
    fn contest_time_comes_from_the_servers_clock_with_every_pause_counted() {
        let reading = |at_ms| Reading {
            contest: HostContest {
                id: 4,
                title: String::new(),
                contest_type: "t".into(),
                length_ms: 3_600_000,
                // Started at 1_000_000, paused for a minute so far.
                ends_at_ms: 1_000_000 + 3_600_000 + 60_000,
            },
            board: empty_board(),
            runs: Vec::new(),
            at_ms,
        };
        assert_eq!(contest_seconds(&reading(1_000_000 + 60_000 + 90_500)), 90);
        assert_eq!(
            contest_seconds(&reading(1_000_000)),
            -60,
            "before the start"
        );
        assert_eq!(
            contest_seconds(&reading(1_000_000 + 3_600_000 + 60_000 + 600_000)),
            4_200,
            "ten minutes after the end"
        );
    }

    fn empty_board() -> BoardFeed {
        BoardFeed {
            held_back: false,
            holds_from_seconds: None,
            full: true,
            problem_results_hidden: false,
            problems: Vec::new(),
            rows: Vec::new(),
            penalty: None,
        }
    }

    #[test]
    fn screens_are_asked_for_only_while_the_board_shows_everything() {
        let open = empty_board();
        assert!(screens(&open));
        assert!(!screens(&BoardFeed {
            held_back: true,
            ..empty_board()
        }));
        assert!(!screens(&BoardFeed {
            full: false,
            ..empty_board()
        }));
    }

    #[test]
    fn a_board_that_hides_teams_names_no_top() {
        assert!(top(&empty_board()).is_empty());
        assert!(
            top(&BoardFeed {
                full: false,
                ..empty_board()
            })
            .is_empty()
        );
    }

    #[test]
    fn a_post_carries_the_list_in_the_shape_studio_reads() {
        let body = post_body(&[suggestion("a")], true, &[3, 1], 1_234);
        assert_eq!(body["engine"], ENGINE);
        assert_eq!(body["made_at_ms"], 1_234);
        assert_eq!(body["screens"], true);
        assert_eq!(body["list"][0]["id"], "a");
        assert_eq!(body["top"], json!([3, 1]));
        assert_eq!(body["list"][0]["shot"]["scene"], "board");
        assert!(
            ENGINE.len() <= 32,
            "studio takes an engine name of 32 at most"
        );
    }

    #[test]
    fn a_server_older_than_the_relay_is_named_as_the_refusal() {
        let old = r#"{"code":"studio.INVALID_SUGGESTIONS","message":"A list holds at most 5 suggestions"}"#;
        assert_eq!(
            plain_refusal(old, 12),
            "Too many suggestions: the server takes 5 a list and this relay posts 12. \
             Update the server to the relay's version."
        );
        // Within what the server takes, or any other refusal, reads as sent.
        assert_eq!(plain_refusal(old, 5), old);
        assert_eq!(
            plain_refusal("Team 9 is not in this contest", 12),
            "Team 9 is not in this contest"
        );
    }

    #[test]
    fn a_refused_key_ends_the_run_and_a_refused_list_does_not() {
        assert_eq!(answer(StatusCode::OK, "").unwrap(), Answer::Taken);
        assert_eq!(
            answer(StatusCode::TOO_MANY_REQUESTS, "").unwrap(),
            Answer::Busy
        );
        assert_eq!(
            answer(StatusCode::BAD_REQUEST, "no such team").unwrap(),
            Answer::Invalid("no such team".into())
        );
        for status in [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN] {
            let e = answer(status, "").unwrap_err();
            assert!(e.downcast_ref::<Refused>().is_some(), "{status}");
        }
        let e = answer(StatusCode::SERVICE_UNAVAILABLE, "").unwrap_err();
        assert!(e.downcast_ref::<Refused>().is_none());
    }

    #[test]
    fn the_relay_reads_a_director_key_only_from_a_file_that_holds_one() {
        let dir =
            std::env::temp_dir().join(format!("broccoli-director-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("director-c7.key");
        assert_eq!(read_key(&file).unwrap(), None, "no file");
        std::fs::write(&file, "  \n").unwrap();
        assert_eq!(read_key(&file).unwrap(), None, "an empty file");
        std::fs::write(&file, "bk_director\n").unwrap();
        assert_eq!(read_key(&file).unwrap().as_deref(), Some("bk_director"));
        assert!(read_key(&dir).is_err(), "a directory is not a key");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_suggestions_go_to_studios_route_for_the_contest() {
        assert_eq!(
            suggestions_url("http://10.0.0.2:3000/", 7),
            "http://10.0.0.2:3000/api/v1/p/studio/api/plugins/studio/contests/7/suggestions"
        );
    }
}
