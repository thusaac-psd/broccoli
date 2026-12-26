//! A contest as the CLICS Contest API (2026-01) shows it, built from what
//! every contest plugin serves the same way: the host's contest, the board
//! feed and the run feed. Nothing here scores: ranks, counts and times come
//! from the board as the contest plugin computed them, so any contest type
//! exports as its own board reads.
//!
//! What the feeds do not carry is left out rather than guessed: submission
//! files, judging start times, a problem's test data count and limits, a
//! run's own score in a contest that scores problems (the feed gives the
//! problem's board score), clarifications, per-test runs and images. The
//! `access` endpoint ([`access`]) lists exactly what is served, which is how
//! a CLICS client learns it.
//!
//! A disqualified team is left out with its submissions. CLICS 2026-01 has no
//! mark for a team off the scoreboard, whose rows are every team it lists,
//! and a tool that ranks by itself (the resolver) would rank it.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Context;
use broccoli_cli_core::api::contest::ContestResponse;
use broccoli_server_sdk::board_feed::{BoardFeed, BoardRow, CellStatus, TryPenalty};
use broccoli_server_sdk::run_feed::{FeedRun, RunStatus};
use broccoli_server_sdk::types::Verdict;
use chrono::{SecondsFormat, TimeZone, Utc};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

/// The contest as the host answers it (`spectate`, or the contest itself
/// for staff), placed on its clock: an organizer may pause it, which stops
/// its clock and moves its end. The host's timeline gives where the end is
/// now, so the contest time of a moment is its length less the contest time
/// still to run from it: exact for the present moment, and for any moment no
/// pause has followed since.
#[derive(Debug, Clone, PartialEq)]
pub struct HostContest {
    pub id: i32,
    pub title: String,
    pub contest_type: String,
    /// Its length in contest time, which a pause does not change.
    pub length_ms: i64,
    /// Where its end is now, in epoch milliseconds, every pause so far
    /// counted.
    pub ends_at_ms: i64,
}

impl HostContest {
    pub fn from_response(contest: &ContestResponse) -> anyhow::Result<Self> {
        let contest_type = contest
            .contest_type
            .clone()
            .context("the contest has no contest type, so it has no board to serve")?;
        Ok(Self {
            id: contest.id,
            title: contest.title.clone(),
            contest_type,
            length_ms: (contest.end_time - contest.start_time).num_milliseconds(),
            ends_at_ms: contest.timeline.ends_at.timestamp_millis(),
        })
    }

    /// Where its contest time counts from now, in epoch milliseconds: its
    /// start moved later by every pause so far, so that it plus its length
    /// is its end. CLICS has no pause, and a tool reads the time left as
    /// this start plus the duration less the present, so this is the start
    /// it reports: while a pause goes on it moves with the end and the
    /// tool's clock stands still, as the contest's does.
    pub fn start_ms(&self) -> i64 {
        self.ends_at_ms - self.length_ms
    }

    /// The contest time of the moment `at_ms`, from its start (negative
    /// before it) to its length (after its end).
    pub fn contest_ms(&self, at_ms: i64) -> i64 {
        (self.length_ms - (self.ends_at_ms - at_ms)).min(self.length_ms)
    }
}

/// CLICS's name for an absolute start: the contest's, a judgement's.
// raw-contest-time: the CLICS property name, not a read of the contest's start.
pub const START_TIME: &str = "start_time";

/// CLICS's name for an absolute end: a judgement's.
// raw-contest-time: the CLICS property name, not a read of the contest's end.
pub const END_TIME: &str = "end_time";

/// One read of a contest: what the export is built from.
#[derive(Debug, Clone)]
pub struct Reading {
    pub contest: HostContest,
    pub board: BoardFeed,
    /// Every run the reader may see, in any order.
    pub runs: Vec<FeedRun>,
    /// When it was read, in epoch milliseconds.
    pub at_ms: i64,
}

/// When the contest passed each point of its life, as far as the bridge has
/// seen it: what the `state` endpoint shows. Kept across readings (and
/// restarts), since a board that has been revealed no longer says where its
/// freeze began.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, Deserialize)]
pub struct Milestones {
    pub started_ms: Option<i64>,
    pub frozen_ms: Option<i64>,
    pub ended_ms: Option<i64>,
    pub thawed_ms: Option<i64>,
    /// Where the board held results back from, in contest seconds, once
    /// seen.
    pub freeze_from_seconds: Option<i64>,
}

impl Milestones {
    /// The milestones after `reading`: each set once, when first passed. A
    /// contest extended after its end is running again: it has not ended nor
    /// thawed, and not frozen either while its freeze is still to come.
    pub fn after(&self, reading: &Reading) -> Self {
        let contest = &reading.contest;
        let start = contest.start_ms();
        let end = contest.ends_at_ms;
        let now = reading.at_ms;
        let elapsed = contest.contest_ms(now);
        let mut next = self.clone();
        if let Some(from) = reading.board.holds_from_seconds {
            next.freeze_from_seconds = Some(from);
        }
        if now < end {
            next.ended_ms = None;
            next.thawed_ms = None;
            if !reading.board.held_back
                && reading
                    .board
                    .holds_from_seconds
                    .is_some_and(|from| elapsed < from * 1000)
            {
                next.frozen_ms = None;
            }
        }
        // Seen as it starts, the start shown is the scheduled one: no pause
        // has moved it yet.
        if elapsed >= 0 && next.started_ms.is_none() {
            next.started_ms = Some(start);
        }
        // The freeze began where the contest time to run fell to what it
        // leaves: told by the end as it stands, so a pause before it counts.
        if let Some(from) = next.freeze_from_seconds
            && next.frozen_ms.is_none()
            && (reading.board.held_back || elapsed >= from * 1000)
        {
            next.frozen_ms = Some(end - (contest.length_ms - from * 1000));
        }
        if now >= end && next.ended_ms.is_none() {
            next.ended_ms = Some(end);
        }
        // The board shows every result again: the freeze is over.
        if next.frozen_ms.is_some()
            && next.ended_ms.is_some()
            && next.thawed_ms.is_none()
            && !reading.board.held_back
        {
            next.thawed_ms = Some(now.max(end));
        }
        next
    }
}

/// Every object of the export but the contest and its state, by endpoint
/// and id.
pub type Collections = BTreeMap<&'static str, BTreeMap<String, Value>>;

/// The whole export at one reading.
#[derive(Debug, Clone, PartialEq)]
pub struct Export {
    pub contest: Value,
    pub state: Value,
    pub collections: Collections,
    pub scoreboard: Value,
    /// What this export serves, as the `access` endpoint lists it.
    pub access: Value,
}

/// The endpoints with an object per id, in the order a new event feed sends
/// them, so a client never meets an id before what it refers to.
pub const COLLECTIONS: [&str; 7] = [
    "judgement-types",
    "languages",
    "problems",
    "organizations",
    "teams",
    "submissions",
    "judgements",
];

/// The endpoints and properties an export serves, as the `access` endpoint
/// lists them: a contest that scores problems has their maximum scores, and
/// one that ranks by time and penalty has its penalty. Endpoints left out
/// (clarifications, per-test runs, groups, accounts, awards) are not served.
pub fn access(scored: bool, penalty: bool) -> Value {
    let with = |base: &[&'static str], extra: &[&'static str], on: bool| -> Vec<&'static str> {
        let mut all = base.to_vec();
        if on {
            all.extend_from_slice(extra);
        }
        all
    };
    let endpoints: [(&str, Vec<&str>); 10] = [
        (
            "contest",
            with(
                &[
                    "id",
                    "name",
                    START_TIME,
                    "duration",
                    "scoreboard_freeze_duration",
                    "scoreboard_type",
                ],
                &["penalty_time"],
                penalty,
            ),
        ),
        (
            "state",
            vec![
                "started",
                "frozen",
                "ended",
                "thawed",
                "finalized",
                "end_of_updates",
            ],
        ),
        (
            "judgement-types",
            with(&["id", "name", "solved"], &["penalty"], penalty),
        ),
        (
            "languages",
            vec!["id", "name", "entry_point_required", "extensions"],
        ),
        (
            "problems",
            with(&["id", "label", "name", "ordinal"], &["max_score"], scored),
        ),
        ("organizations", vec!["id", "name"]),
        (
            "teams",
            vec!["id", "name", "label", "display_name", "organization_id"],
        ),
        (
            "submissions",
            vec![
                "id",
                "language_id",
                "problem_id",
                "team_id",
                "time",
                "contest_time",
            ],
        ),
        (
            "judgements",
            vec![
                "id",
                "submission_id",
                "judgement_type_id",
                END_TIME,
                "end_contest_time",
            ],
        ),
        ("scoreboard", vec!["time", "contest_time", "state", "rows"]),
    ];
    json!({
        "capabilities": [],
        "endpoints": endpoints
            .iter()
            .map(|(kind, properties)| json!({ "type": kind, "properties": properties }))
            .collect::<Vec<_>>(),
    })
}

/// The CLICS languages, by the id Broccoli names a language by: their names
/// and file extensions, from the spec's table of languages.
const LANGUAGES: [(&str, &str, &[&str]); 18] = [
    ("ada", "Ada", &["adb", "ads"]),
    ("c", "C", &["c"]),
    ("cpp", "C++", &["cc", "cpp", "cxx", "c++", "C"]),
    ("csharp", "C#", &["cs"]),
    ("go", "Go", &["go"]),
    ("haskell", "Haskell", &["hs"]),
    ("java", "Java", &["java"]),
    ("javascript", "JavaScript", &["js"]),
    ("kotlin", "Kotlin", &["kt"]),
    ("objectivec", "Objective-C", &["m"]),
    ("pascal", "Pascal", &["pas"]),
    ("php", "PHP", &["php"]),
    ("prolog", "Prolog", &["pl"]),
    ("python2", "Python 2", &["py"]),
    ("python3", "Python 3", &["py"]),
    ("ruby", "Ruby", &["rb"]),
    ("rust", "Rust", &["rs"]),
    ("scala", "Scala", &["scala"]),
];

/// A language a run names, as CLICS lists it: the spec's name and extensions
/// for a language it knows, the id alone for one it does not. Broccoli
/// judges with no entry point, so none is asked for.
pub fn language(id: &str) -> Value {
    let (name, extensions) = LANGUAGES
        .iter()
        .find(|(known, _, _)| *known == id)
        .map_or((id, &[][..]), |(_, name, ext)| (*name, *ext));
    json!({
        "id": id,
        "name": name,
        "entry_point_required": false,
        "extensions": extensions,
    })
}

/// The judgement types a run feed's verdicts map to: id, name, solved, and
/// whether a try judged so costs penalty time (a compile error's cost is the
/// contest's own, [`TryPenalty::compile_error_counts`]).
pub const JUDGEMENT_TYPES: [(&str, &str, bool, bool); 9] = [
    ("AC", "Accepted", true, false),
    ("WA", "Wrong Answer", false, true),
    ("TLE", "Time Limit Exceeded", false, true),
    ("MLE", "Memory Limit Exceeded", false, true),
    ("RTE", "Run-Time Error", false, true),
    ("CE", "Compile Error", false, false),
    ("JE", "Judging Error", false, false),
    ("CS", "Contact Staff", false, false),
    ("RE", "Rejected", false, true),
];

/// Whether a try judged as `id` costs penalty time under `penalty`.
fn costs_penalty(id: &str, base: bool, penalty: &TryPenalty) -> bool {
    if id == "CE" {
        penalty.compile_error_counts
    } else {
        base
    }
}

/// The CLICS judgement type of a verdict. A run that was skipped or
/// cancelled was never judged, and has no judgement.
pub fn judgement_type(verdict: &Verdict) -> Option<&'static str> {
    Some(match verdict {
        Verdict::Accepted => "AC",
        Verdict::WrongAnswer => "WA",
        Verdict::TimeLimitExceeded => "TLE",
        Verdict::MemoryLimitExceeded => "MLE",
        Verdict::RuntimeError => "RTE",
        Verdict::CompileError => "CE",
        Verdict::SystemError => "JE",
        Verdict::Other(_) => "CS",
        Verdict::Skipped | Verdict::Cancelled => return None,
    })
}

/// An absolute time, always with milliseconds and `Z`, as CLICS asks every
/// timestamp of one export to look alike.
pub fn time(ms: i64) -> String {
    Utc.timestamp_millis_opt(ms)
        .single()
        .unwrap_or_default()
        .to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// A duration as CLICS writes it: `h:mm:ss.uuu`, negative with a leading `-`.
pub fn reltime(ms: i64) -> String {
    let sign = if ms < 0 { "-" } else { "" };
    let ms = ms.unsigned_abs();
    format!(
        "{sign}{}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

/// An organization's id: stable for its name, whatever order teams arrive
/// in, and within CLICS's id rules.
pub fn organization_id(name: &str) -> String {
    let digest = Sha256::digest(name.as_bytes());
    let hex: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!("org-{hex}")
}

/// Whether the board scores problems rather than counting solves.
fn scores(board: &BoardFeed) -> bool {
    board.rows.iter().any(|row| row.score.is_some())
        || board.problems.iter().any(|p| p.max_score.is_some())
}

fn object(pairs: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::Object(
        pairs
            .into_iter()
            .filter(|(_, v)| !v.is_null())
            .map(|(k, v)| (k.to_owned(), v))
            .collect::<Map<_, _>>(),
    )
}

/// The export of `reading`, with the state `milestones` give.
pub fn export(reading: &Reading, milestones: &Milestones) -> Export {
    let contest = &reading.contest;
    let start = contest.start_ms();
    let duration = contest.length_ms;
    let scored = scores(&reading.board);
    let penalty = reading.board.penalty.as_ref();
    let freeze = milestones
        .freeze_from_seconds
        .map(|from| reltime(duration - from * 1000));
    let contest_obj = object([
        ("id", json!(contest.id.to_string())),
        ("name", json!(contest.title)),
        (START_TIME, json!(time(start))),
        ("duration", json!(reltime(duration))),
        ("scoreboard_freeze_duration", json!(freeze)),
        (
            "scoreboard_type",
            json!(if scored { "score" } else { "pass-fail" }),
        ),
        (
            "penalty_time",
            json!(penalty.map(|p| reltime(p.minutes_per_try * 60_000))),
        ),
    ]);
    let state = state_obj(milestones);

    let mut collections = Collections::new();
    collections.insert(
        "judgement-types",
        JUDGEMENT_TYPES
            .iter()
            .map(|(id, name, solved, base)| {
                let value = object([
                    ("id", json!(id)),
                    ("name", json!(name)),
                    ("solved", json!(solved)),
                    (
                        "penalty",
                        json!(penalty.map(|p| costs_penalty(id, *base, p))),
                    ),
                ]);
                ((*id).to_owned(), value)
            })
            .collect(),
    );
    collections.insert(
        "problems",
        reading
            .board
            .problems
            .iter()
            .enumerate()
            // A problem is shown once the board names it: from the start.
            .filter_map(|(ordinal, p)| {
                let id = p.id.to_string();
                let value = object([
                    ("id", json!(id)),
                    ("label", json!(p.label)),
                    ("name", json!(p.name.as_ref()?)),
                    ("ordinal", json!(ordinal)),
                    ("max_score", json!(p.max_score)),
                ]);
                Some((id, value))
            })
            .collect(),
    );
    let listed = || reading.board.rows.iter().filter(|row| !row.disqualified);
    let organizations: BTreeSet<&str> = listed()
        .filter_map(|row| row.organization.as_deref())
        .filter(|name| !name.trim().is_empty())
        .collect();
    collections.insert(
        "organizations",
        organizations
            .into_iter()
            .map(|name| {
                let id = organization_id(name);
                (id.clone(), json!({ "id": id, "name": name }))
            })
            .collect(),
    );
    collections.insert(
        "teams",
        listed()
            .map(|row| (row.user_id.to_string(), team(row)))
            .collect(),
    );
    let teams: BTreeSet<i32> = listed().map(|r| r.user_id).collect();
    let problems: BTreeSet<i32> = reading
        .board
        .problems
        .iter()
        .filter(|p| p.name.is_some())
        .map(|p| p.id)
        .collect();
    // A run of a team or problem the board does not show, or in no named
    // language, would break the export's references; the board decides who
    // and what is in it.
    let runs: Vec<&FeedRun> = reading
        .runs
        .iter()
        .filter(|run| {
            teams.contains(&run.user_id)
                && problems.contains(&run.problem_id)
                && run.language.is_some()
        })
        .collect();
    collections.insert(
        "languages",
        runs.iter()
            .filter_map(|run| run.language.as_deref())
            .collect::<BTreeSet<&str>>()
            .into_iter()
            .map(|id| (id.to_owned(), language(id)))
            .collect(),
    );
    collections.insert(
        "submissions",
        runs.iter()
            .map(|run| {
                let id = run.id.to_string();
                let value = json!({
                    "id": id,
                    "language_id": run.language,
                    "problem_id": run.problem_id.to_string(),
                    "team_id": run.user_id.to_string(),
                    "time": time(run.submitted_at_ms),
                    "contest_time": reltime(run.contest_seconds * 1000),
                });
                (id, value)
            })
            .collect(),
    );
    collections.insert(
        "judgements",
        runs.iter()
            .filter_map(|run| judgement(run).map(|j| (run.id.to_string(), j)))
            .collect(),
    );
    let scoreboard = scoreboard(reading, &state, scored);
    Export {
        contest: contest_obj,
        state,
        collections,
        scoreboard,
        access: access(scored, penalty.is_some()),
    }
}

fn state_obj(m: &Milestones) -> Value {
    let at = |ms: Option<i64>| ms.map(time);
    // Thawed is told only for a contest that froze, and finalized and the
    // end of updates never: Broccoli has no point where results are final.
    json!({
        "started": at(m.started_ms),
        "frozen": at(m.frozen_ms),
        "ended": at(m.ended_ms),
        "thawed": at(m.thawed_ms),
        "finalized": null,
        "end_of_updates": null,
    })
}

fn team(row: &BoardRow) -> Value {
    let display = row
        .short_name
        .as_deref()
        .filter(|s| !s.trim().is_empty() && *s != row.display_name);
    object([
        ("id", json!(row.user_id.to_string())),
        ("name", json!(row.display_name)),
        ("label", json!(row.username)),
        ("display_name", json!(display)),
        (
            "organization_id",
            json!(
                row.organization
                    .as_deref()
                    .filter(|name| !name.trim().is_empty())
                    .map(organization_id)
            ),
        ),
    ])
}

/// A judged run's judgement. A run the reader is not shown the result of
/// has none, as CLICS shows a frozen run.
fn judgement(run: &FeedRun) -> Option<Value> {
    if run.status != RunStatus::Judged {
        return None;
    }
    let kind = match (&run.verdict, run.accepted) {
        (Some(verdict), _) => Some(judgement_type(verdict)?),
        (None, Some(true)) => Some("AC"),
        (None, Some(false)) => Some("RE"),
        (None, None) => None,
    };
    let end = kind.and(run.judged_at_ms);
    Some(object([
        ("id", json!(run.id.to_string())),
        ("submission_id", json!(run.id.to_string())),
        ("judgement_type_id", json!(kind.filter(|_| end.is_some()))),
        (END_TIME, json!(end.map(time))),
        // On the run's own clock: its time, and the judging after it.
        (
            "end_contest_time",
            json!(
                end.map(|ms| reltime(
                    run.contest_seconds * 1000 + (ms - run.submitted_at_ms).max(0)
                ))
            ),
        ),
    ]))
}

fn scoreboard(reading: &Reading, state: &Value, scored: bool) -> Value {
    let rows: Vec<Value> = reading
        .board
        .rows
        .iter()
        .filter_map(|row| {
            let rank = row.rank?;
            let problems: Vec<Value> = reading
                .board
                .problems
                .iter()
                .zip(&row.cells)
                .map(|(p, cell)| {
                    let solved = cell.status == CellStatus::Solved;
                    object([
                        ("problem_id", json!(p.id.to_string())),
                        ("num_judged", json!(cell.rejected + u32::from(solved))),
                        ("num_pending", json!(cell.pending)),
                        ("solved", json!((!scored).then_some(solved))),
                        ("score", json!(cell.score.filter(|_| scored))),
                        (
                            "time",
                            json!(
                                cell.solved_minute
                                    .filter(|_| solved)
                                    .map(|m| reltime(m * 60_000))
                            ),
                        ),
                    ])
                })
                .collect();
            let score = if scored {
                object([("score", json!(row.score.unwrap_or(0.0)))])
            } else {
                let last = row
                    .cells
                    .iter()
                    .filter(|c| c.status == CellStatus::Solved)
                    .filter_map(|c| c.solved_minute)
                    .max();
                json!({
                    "num_solved": row.solved.unwrap_or(0),
                    "total_time": reltime(row.penalty_minutes.unwrap_or(0) * 60_000),
                    "time": last.map(|m| reltime(m * 60_000)),
                })
            };
            Some(json!({
                "rank": rank,
                "team_id": row.user_id.to_string(),
                "score": score,
                "problems": problems,
            }))
        })
        .collect();
    json!({
        "time": time(reading.at_ms),
        "contest_time": reltime(reading.contest.contest_ms(reading.at_ms)),
        "state": state,
        "rows": rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use broccoli_server_sdk::board_feed::{BoardCell, BoardProblem};

    const START: i64 = 1_765_000_000_000;

    fn contest() -> HostContest {
        HostContest {
            id: 4,
            title: "Spring Finals".into(),
            contest_type: "icpc".into(),
            length_ms: 5 * 3_600_000,
            ends_at_ms: START + 5 * 3_600_000,
        }
    }

    fn row(user_id: i32, rank: Option<u32>, cells: Vec<BoardCell>) -> BoardRow {
        BoardRow {
            rank,
            user_id,
            username: format!("team{user_id}"),
            display_name: format!("Team {user_id}"),
            members: vec![],
            organization: Some("Tsinghua University".into()),
            short_name: Some("THU".into()),
            logo_hash: None,
            photo_hash: None,
            solved: Some(1),
            penalty_minutes: Some(61),
            score: None,
            disqualified: rank.is_none(),
            cells,
        }
    }

    fn board(held_back: bool) -> BoardFeed {
        BoardFeed {
            held_back,
            holds_from_seconds: Some(4 * 3600),
            full: true,
            problem_results_hidden: false,
            problems: vec![
                BoardProblem {
                    id: 10,
                    label: "A".into(),
                    name: Some("Apples".into()),
                    max_score: None,
                },
                BoardProblem {
                    id: 11,
                    label: "B".into(),
                    name: Some("Bridges".into()),
                    max_score: None,
                },
            ],
            rows: vec![
                row(
                    1,
                    Some(1),
                    vec![
                        BoardCell {
                            status: CellStatus::Solved,
                            rejected: 2,
                            solved_minute: Some(21),
                            first_solve: true,
                            ..BoardCell::untried()
                        },
                        BoardCell {
                            status: CellStatus::Pending,
                            pending: 1,
                            ..BoardCell::untried()
                        },
                    ],
                ),
                row(2, None, vec![BoardCell::untried(), BoardCell::untried()]),
            ],
            penalty: Some(TryPenalty {
                minutes_per_try: 20,
                compile_error_counts: false,
            }),
        }
    }

    fn run(id: i32, status: RunStatus, verdict: Option<Verdict>) -> FeedRun {
        FeedRun {
            id,
            user_id: 1,
            username: "team1".into(),
            display_name: "Team 1".into(),
            problem_id: 10,
            label: "A".into(),
            language: Some("cpp".into()),
            contest_seconds: 1260,
            at_seconds: 1260,
            submitted_at_ms: START + 1_260_000,
            judged_at_ms: (status == RunStatus::Judged).then_some(START + 1_262_500),
            status,
            accepted: verdict.as_ref().map(Verdict::is_accepted),
            verdict,
            score: None,
            first_solve: false,
            disqualified: false,
        }
    }

    fn reading(held_back: bool, at_ms: i64, runs: Vec<FeedRun>) -> Reading {
        Reading {
            contest: contest(),
            board: board(held_back),
            runs,
            at_ms,
        }
    }

    #[test]
    fn a_pause_moves_the_end_and_not_the_contest_time() {
        // Paused ten minutes so far: the end moved, the length did not.
        let paused = HostContest {
            ends_at_ms: START + 5 * 3_600_000 + 600_000,
            ..contest()
        };
        assert_eq!(contest().contest_ms(START - 1000), -1000);
        assert_eq!(
            paused.contest_ms(START + 5 * 3_600_000 + 600_000),
            5 * 3_600_000
        );
        assert_eq!(
            paused.contest_ms(START + 4 * 3_600_000 + 600_000),
            4 * 3_600_000
        );
        assert_eq!(paused.contest_ms(START + 9 * 3_600_000), 5 * 3_600_000);
        // The freeze began where an hour was left, after the pause.
        let r = Reading {
            contest: paused,
            board: board(true),
            runs: vec![],
            at_ms: START + 4 * 3_600_000 + 700_000,
        };
        let m = Milestones::default().after(&r);
        assert_eq!(m.frozen_ms, Some(START + 4 * 3_600_000 + 600_000));
        let out = export(&r, &m);
        assert_eq!(out.contest["duration"], "5:00:00.000");
        assert_eq!(out.scoreboard["contest_time"], "4:01:40.000");
        // A tool reads the time left as the start plus the duration: the
        // start CLICS shows moved with the pause, so that is the end.
        assert_eq!(out.contest[START_TIME], time(START + 600_000));
        // While a pause goes on, the end moves with it and so does the start
        // shown: the tool's clock stands still, as the contest's does.
        let later = Reading {
            contest: HostContest {
                ends_at_ms: START + 5 * 3_600_000 + 660_000,
                ..r.contest.clone()
            },
            at_ms: r.at_ms + 60_000,
            ..r.clone()
        };
        let out = export(&later, &m);
        assert_eq!(out.contest[START_TIME], time(START + 660_000));
        assert_eq!(out.scoreboard["contest_time"], "4:01:40.000");
    }

    #[test]
    fn times_are_written_as_clics_asks() {
        assert_eq!(time(START), "2025-12-06T05:46:40.000Z");
        assert_eq!(reltime(0), "0:00:00.000");
        assert_eq!(reltime(18_000_000), "5:00:00.000");
        assert_eq!(reltime(1_262_500), "0:21:02.500");
        assert_eq!(reltime(-61_000), "-0:01:01.000");
        assert_eq!(reltime(100 * 3_600_000), "100:00:00.000");
    }

    #[test]
    fn an_organization_keeps_its_id_and_fits_clics_ids() {
        let id = organization_id("Tsinghua University");
        assert_eq!(id, organization_id("Tsinghua University"));
        assert_ne!(id, organization_id("Peking University"));
        assert!(id.len() <= 36);
        assert!(
            id.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        );
    }

    #[test]
    fn a_frozen_run_has_a_submission_and_no_judgement() {
        let r = reading(
            true,
            START + 4 * 3_600_000 + 60_000,
            vec![
                run(7, RunStatus::Judged, Some(Verdict::WrongAnswer)),
                run(8, RunStatus::Pending, None),
                run(9, RunStatus::Judged, Some(Verdict::Cancelled)),
            ],
        );
        let m = Milestones::default().after(&r);
        let out = export(&r, &m);
        let subs = &out.collections["submissions"];
        assert_eq!(subs.len(), 3);
        assert_eq!(subs["8"]["contest_time"], "0:21:00.000");
        assert_eq!(subs["8"]["team_id"], "1");
        let judgements = &out.collections["judgements"];
        assert_eq!(judgements.keys().collect::<Vec<_>>(), ["7"]);
        assert_eq!(judgements["7"]["judgement_type_id"], "WA");
        assert_eq!(judgements["7"]["end_contest_time"], "0:21:02.500");
    }

    #[test]
    fn the_state_follows_the_freeze_and_the_reveal() {
        let before = reading(false, START - 1000, vec![]);
        let m = Milestones::default().after(&before);
        assert_eq!(m.started_ms, None);
        // The freeze is known before it begins, and told once it does.
        let early = reading(false, START + 60_000, vec![]);
        let m = m.after(&early);
        assert_eq!(m.started_ms, Some(START));
        assert_eq!(m.frozen_ms, None);
        let frozen = reading(true, START + 4 * 3_600_000 + 5_000, vec![]);
        let m = m.after(&frozen);
        assert_eq!(m.frozen_ms, Some(START + 4 * 3_600_000));
        let ended = reading(true, START + 5 * 3_600_000 + 5_000, vec![]);
        let m = m.after(&ended);
        assert_eq!(m.ended_ms, Some(START + 5 * 3_600_000));
        assert_eq!(m.thawed_ms, None);
        // A revealed board no longer names its freeze; what was seen stays.
        let mut revealed = reading(false, START + 6 * 3_600_000, vec![]);
        revealed.board.holds_from_seconds = None;
        let m = m.after(&revealed);
        assert_eq!(m.thawed_ms, Some(START + 6 * 3_600_000));
        assert_eq!(m.frozen_ms, Some(START + 4 * 3_600_000));
        let out = export(&revealed, &m);
        assert_eq!(out.contest["scoreboard_freeze_duration"], "1:00:00.000");
        assert_eq!(out.state["thawed"], time(START + 6 * 3_600_000));
        assert_eq!(out.state["finalized"], Value::Null);
    }

    #[test]
    fn a_contest_extended_after_its_end_is_running_again() {
        let ended = reading(false, START + 5 * 3_600_000 + 5_000, vec![]);
        let m = Milestones::default().after(&ended);
        assert!(m.ended_ms.is_some() && m.thawed_ms.is_some() && m.frozen_ms.is_some());
        // Two hours more, the freeze again in the last one.
        let mut extended = reading(false, START + 5 * 3_600_000 + 60_000, vec![]);
        extended.contest.length_ms = 7 * 3_600_000;
        extended.contest.ends_at_ms = START + 7 * 3_600_000;
        extended.board.holds_from_seconds = Some(6 * 3600);
        let m = m.after(&extended);
        assert_eq!((m.ended_ms, m.thawed_ms, m.frozen_ms), (None, None, None));
        assert_eq!(m.started_ms, Some(START));
        let mut over = extended.clone();
        over.at_ms = START + 7 * 3_600_000 + 1_000;
        let m = m.after(&over);
        assert_eq!(m.frozen_ms, Some(START + 6 * 3_600_000));
        assert_eq!(m.ended_ms, Some(START + 7 * 3_600_000));
        assert_eq!(m.thawed_ms, Some(over.at_ms));
    }

    #[test]
    fn a_disqualified_team_is_left_out_with_its_submissions() {
        let mut theirs = run(8, RunStatus::Judged, Some(Verdict::Accepted));
        theirs.user_id = 2;
        theirs.disqualified = true;
        let ours = run(7, RunStatus::Judged, Some(Verdict::Accepted));
        let r = reading(false, START + 60_000, vec![ours, theirs]);
        let out = export(&r, &Milestones::default().after(&r));
        let ids = |kind: &str| -> Vec<&String> { out.collections[kind].keys().collect() };
        assert_eq!(ids("teams"), ["1"]);
        assert_eq!(ids("submissions"), ["7"]);
        assert_eq!(ids("judgements"), ["7"]);
    }

    #[test]
    fn the_scoreboard_is_the_boards_ranked_rows() {
        let r = reading(true, START + 4 * 3_600_000 + 60_000, vec![]);
        let out = export(&r, &Milestones::default().after(&r));
        assert_eq!(out.contest["scoreboard_type"], "pass-fail");
        let rows = out.scoreboard["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0],
            json!({
                "rank": 1, "team_id": "1",
                "score": {"num_solved": 1, "total_time": "1:01:00.000", "time": "0:21:00.000"},
                "problems": [
                    {"problem_id": "10", "num_judged": 3, "num_pending": 0, "solved": true, "time": "0:21:00.000"},
                    {"problem_id": "11", "num_judged": 0, "num_pending": 1, "solved": false},
                ],
            })
        );
        let team = &out.collections["teams"]["1"];
        assert_eq!(team["display_name"], "THU");
        assert_eq!(
            team["organization_id"],
            organization_id("Tsinghua University")
        );
    }

    #[test]
    fn a_scored_contest_exports_its_board_scores() {
        let mut r = reading(false, START + 60_000, vec![]);
        r.board.problems[0].max_score = Some(100.0);
        r.board.rows[0].score = Some(70.0);
        r.board.rows[0].cells[0] = BoardCell {
            status: CellStatus::Partial,
            score: Some(70.0),
            ..BoardCell::untried()
        };
        let mut partial = run(3, RunStatus::Judged, None);
        partial.accepted = Some(false);
        partial.score = Some(70.0);
        r.runs = vec![partial];
        let out = export(&r, &Milestones::default().after(&r));
        assert_eq!(out.contest["scoreboard_type"], "score");
        assert_eq!(out.collections["problems"]["10"]["max_score"], 100.0);
        let row = &out.scoreboard["rows"][0];
        assert_eq!(row["score"], json!({"score": 70.0}));
        assert_eq!(row["problems"][0]["score"], 70.0);
        assert!(row["problems"][0].get("solved").is_none());
        // The feed's score is the problem's on the board, not the run's:
        // it is not passed off as the judgement's.
        let judgement = &out.collections["judgements"]["3"];
        assert_eq!(judgement["judgement_type_id"], "RE");
        assert!(judgement.get("score").is_none());
    }

    #[test]
    fn a_contest_that_ranks_by_penalty_says_what_a_try_costs() {
        let r = reading(
            false,
            START + 60_000,
            vec![run(7, RunStatus::Judged, Some(Verdict::CompileError))],
        );
        let out = export(&r, &Milestones::default().after(&r));
        assert_eq!(out.contest["penalty_time"], "0:20:00.000");
        let types = &out.collections["judgement-types"];
        assert_eq!(types["WA"]["penalty"], true);
        assert_eq!(types["CE"]["penalty"], false);
        assert_eq!(types["AC"]["penalty"], false);
        assert_eq!(types["JE"]["penalty"], false);
        assert_eq!(out.collections["submissions"]["7"]["language_id"], "cpp");
        assert_eq!(
            out.collections["languages"]["cpp"],
            json!({"id": "cpp", "name": "C++", "entry_point_required": false,
                   "extensions": ["cc", "cpp", "cxx", "c++", "C"]})
        );
        assert_eq!(out.collections["problems"]["10"]["name"], "Apples");
        let declared = |kind: &str| -> Vec<Value> {
            out.access["endpoints"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["type"] == kind)
                .map(|e| e["properties"].as_array().unwrap().clone())
                .unwrap_or_default()
        };
        assert!(declared("contest").contains(&json!("penalty_time")));
        assert!(declared("judgement-types").contains(&json!("penalty")));
        assert!(!declared("problems").contains(&json!("max_score")));
        assert!(declared("clarifications").is_empty());

        // A contest that counts compile errors charges for them too.
        let mut counts = r.clone();
        counts.board.penalty = Some(TryPenalty {
            minutes_per_try: 20,
            compile_error_counts: true,
        });
        let out = export(&counts, &Milestones::default().after(&counts));
        assert_eq!(out.collections["judgement-types"]["CE"]["penalty"], true);

        // One with no penalty names none.
        let mut none = r;
        none.board.penalty = None;
        let out = export(&none, &Milestones::default().after(&none));
        assert!(out.contest.get("penalty_time").is_none());
        assert!(
            out.collections["judgement-types"]["WA"]
                .get("penalty")
                .is_none()
        );
    }

    #[test]
    fn a_problem_is_shown_once_the_board_names_it() {
        let mut r = reading(
            false,
            START - 60_000,
            vec![run(7, RunStatus::Pending, None)],
        );
        for p in &mut r.board.problems {
            p.name = None;
        }
        let out = export(&r, &Milestones::default().after(&r));
        assert!(out.collections["problems"].is_empty());
        assert!(out.collections["submissions"].is_empty());
    }

    #[test]
    fn a_language_the_spec_does_not_list_keeps_its_own_id() {
        assert_eq!(
            language("lua"),
            json!({"id": "lua", "name": "lua", "entry_point_required": false, "extensions": []})
        );
    }

    #[test]
    fn a_run_off_the_board_is_left_out() {
        let mut stray = run(5, RunStatus::Judged, Some(Verdict::Accepted));
        stray.user_id = 99;
        let r = reading(false, START + 60_000, vec![stray]);
        let out = export(&r, &Milestones::default().after(&r));
        assert!(out.collections["submissions"].is_empty());
        assert!(out.collections["judgements"].is_empty());
    }
}
