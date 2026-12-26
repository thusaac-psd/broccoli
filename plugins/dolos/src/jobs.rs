//! One timer delivery computes one problem's contestant pairs or advances
//! a reference pass by one batch. The sweep recovers lost calls and enqueues
//! checks of contests that just ended.

use broccoli_server_sdk::Host;
use broccoli_server_sdk::db::Params;
use broccoli_server_sdk::error::SdkError;
use broccoli_server_sdk::types::SourceFile;
use serde::{Deserialize, Serialize};

use crate::config;
use crate::engine::{self, Document, Grammar};

/// The timer key that runs queued checks.
pub const WORK_KEY: &str = "work";
/// The timer key of the periodic sweep.
pub const SWEEP_KEY: &str = "sweep";
/// How often the sweep runs.
pub const SWEEP_INTERVAL_MS: i64 = 5 * 60 * 1000;
/// A run still `running` this long after it started lost its call.
pub const STALE_RUN_MINUTES: i64 = 15;
/// What a check or comparison whose call was lost records as its error. The
/// page says it in the reader's language; any other error is a detail for
/// whoever looks after the server.
pub const TIMED_OUT: &str = "timed_out";
/// Contests that ended longer ago than this are not checked automatically,
/// so installing the plugin does not check a deployment's whole history.
pub const AUTO_CHECK_WINDOW_HOURS: i64 = 48;
/// The automatic check waits this long for the contest's last submissions to
/// be judged: which versions it compares depends on their verdicts.
pub const JUDGING_WAIT_HOURS: i64 = 2;

/// Whether the submission `s` is a contestant's. Staff submit to a contest
/// without taking part in it, to try its problems, and their model solutions
/// must neither pair up nor count as code the contestants share.
pub const BY_CONTESTANT: &str = "EXISTS (SELECT 1 FROM contest_user cu \
     WHERE cu.contest_id = s.contest_id AND cu.user_id = s.user_id)";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    Manual,
    Auto,
}

impl Trigger {
    fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Auto => "auto",
        }
    }
}

#[derive(Deserialize)]
struct NowRow {
    ms: i64,
}

/// The database clock, epoch ms: the one clock every replica agrees on.
pub fn now_ms(host: &Host) -> Result<i64, SdkError> {
    let row: Option<NowRow> = host
        .db
        .query_one("SELECT (EXTRACT(EPOCH FROM clock_timestamp()) * 1000)::bigint AS ms")?;
    row.map(|r| r.ms)
        .ok_or_else(|| SdkError::Other("now() returned no row".into()))
}

/// Queue a run for each of `problem_ids` in the contest that has none queued
/// or running already, and wake the worker. Returns how many were queued.
pub fn queue_runs(
    host: &Host,
    contest_id: i32,
    problem_ids: &[i32],
    trigger: Trigger,
    requested_by: Option<i32>,
) -> Result<u64, SdkError> {
    if problem_ids.is_empty() {
        return Ok(0);
    }
    let mut p = Params::new();
    let sql = format!(
        "INSERT INTO dolos_run (contest_id, problem_id, trigger, requested_by) \
         SELECT {c}, x.pid, {t}, {r}::int \
         FROM (SELECT DISTINCT jsonb_array_elements_text({ids}::jsonb)::int AS pid) x \
         ON CONFLICT (contest_id, problem_id) WHERE status IN ('queued', 'running') DO NOTHING",
        c = p.bind(contest_id),
        t = p.bind(trigger.as_str()),
        r = p.bind(requested_by),
        ids = p.bind(serde_json::json!(problem_ids)),
    );
    let queued = host.db.execute_with_args(&sql, &p.into_args())?;
    wake(host)?;
    Ok(queued)
}

/// Run the queue as soon as the timer can deliver.
pub fn wake(host: &Host) -> Result<(), SdkError> {
    host.timer.schedule(now_ms(host)?, WORK_KEY, "")
}

/// Schedule the next sweep.
pub fn schedule_sweep(host: &Host, at_ms: i64) -> Result<(), SdkError> {
    host.timer.schedule(at_ms, SWEEP_KEY, "")
}

/// A timer delivery.
pub fn on_timer(host: &Host, key: &str) -> Result<(), SdkError> {
    match key {
        WORK_KEY => {
            if run_next(host)? {
                wake(host)?;
            }
            Ok(())
        }
        SWEEP_KEY => {
            let now = now_ms(host)?;
            // The next sweep is booked first, so a failing sweep still comes
            // back.
            schedule_sweep(host, now + SWEEP_INTERVAL_MS)?;
            sweep(host)
        }
        other => {
            host.log
                .info(&format!("dolos: ignoring unknown timer {other}"))?;
            Ok(())
        }
    }
}

#[derive(Debug, Deserialize)]
struct ClaimedRun {
    id: i64,
    contest_id: i32,
    problem_id: i32,
}

#[derive(Debug, Deserialize)]
pub(crate) struct SubmissionRow {
    pub id: i32,
    pub user_id: i32,
    pub language: String,
    pub files: serde_json::Value,
}

/// Claim and run the oldest queued run. Returns whether more remain queued.
pub fn run_next(host: &Host) -> Result<bool, SdkError> {
    // The host wraps a query in a SELECT, so a claim can't use RETURNING:
    // lock the oldest queued run and mark it in one transaction instead.
    let tx = host.db.begin()?;
    let claimed: Option<ClaimedRun> = tx.query_one(
        "SELECT id, contest_id, problem_id FROM dolos_run WHERE status = 'queued' \
         ORDER BY id LIMIT 1 FOR UPDATE SKIP LOCKED",
    )?;
    let Some(run) = claimed else {
        tx.rollback()?;
        crate::reference_pass::run_next(host)?;
        return queued(host);
    };
    let mut p = Params::new();
    let mark = format!(
        "UPDATE dolos_run SET status = 'running', started_at = NOW() WHERE id = {}",
        p.bind(run.id)
    );
    tx.execute_with_args(&mark, &p.into_args())?;
    tx.commit()?;
    // A failure is recorded on the run and the queue moves on: the
    // delivery itself succeeds, so the dispatcher does not redeliver a
    // check that would fail the same way again.
    if let Err(error) = analyse_run(host, &run) {
        let mut p = Params::new();
        let sql = format!(
            "UPDATE dolos_run SET status = 'failed', error = {}, finished_at = NOW() \
             WHERE id = {} AND status = 'running'",
            p.bind(error.to_string()),
            p.bind(run.id),
        );
        host.db.execute_with_args(&sql, &p.into_args())?;
        host.log
            .info(&format!("dolos: run {} failed: {error}", run.id))?;
    }
    queued(host)
}

fn queued(host: &Host) -> Result<bool, SdkError> {
    #[derive(Deserialize)]
    struct Remaining {
        remaining: bool,
    }
    let remaining: Option<Remaining> = host.db.query_one(
        "SELECT EXISTS (SELECT 1 FROM dolos_run WHERE status = 'queued') AS remaining",
    )?;
    Ok(remaining.is_some_and(|r| r.remaining) || crate::reference_pass::startable(host)?)
}

/// Keep the first AC, the first submission earning the highest score and
/// the latest AC (or latest judged attempt when nothing passed). Every other
/// version still gets a reference check. Only fetch source in batches.
#[derive(Deserialize)]
struct Attempt {
    id: i32,
    last_submission: i32,
}

fn attempts(host: &Host, run: &ClaimedRun) -> Result<Vec<Attempt>, SdkError> {
    let sql = format!(
        "WITH ranked AS (
           SELECT id, user_id, verdict, score, max(id) OVER () AS last_submission,
             row_number() OVER (PARTITION BY user_id
               ORDER BY (verdict = 'Accepted') DESC NULLS LAST, created_at DESC, id DESC) AS latest,
             row_number() OVER (PARTITION BY user_id
               ORDER BY (verdict = 'Accepted') DESC NULLS LAST, created_at, id) AS earliest,
             row_number() OVER (PARTITION BY user_id ORDER BY score DESC NULLS LAST, created_at, id) AS best
           FROM submission s WHERE contest_id = $1 AND problem_id = $2 AND {BY_CONTESTANT}
         )
         SELECT id, last_submission FROM ranked
         WHERE latest = 1 OR (earliest = 1 AND verdict = 'Accepted') OR (best = 1 AND score > 0)
         ORDER BY user_id, id"
    );
    host.db
        .query_with_args(&sql, &[run.contest_id, run.problem_id])
}

#[derive(Serialize)]
struct Sample {
    submission_id: i32,
    first_line: u32,
    last_line: u32,
    holders: u32,
    shared_by: Vec<i32>,
    length: u32,
}

/// A submission's files as one text, in the order they were submitted. The
/// pair view shows the same text, so fragment lines line up.
pub fn joined_source(files: &serde_json::Value) -> Result<String, SdkError> {
    let files: Vec<SourceFile> = serde_json::from_value(files.clone())?;
    Ok(files
        .iter()
        .map(|f| f.content.as_str())
        .collect::<Vec<_>>()
        .join("\n"))
}

#[derive(Debug, Serialize)]
struct PairInsert {
    grammar: &'static str,
    left_submission: i32,
    right_submission: i32,
    left_user: i32,
    right_user: i32,
    similarity: f64,
    longest: u32,
    overlap: u32,
    left_total: u32,
    right_total: u32,
    fragments: Vec<engine::Fragment>,
}

/// Orient a pair so its lower user id is on the left, the key its review is
/// stored under.
fn oriented(pair: &engine::PairResult, subs: &[SubmissionRow], grammar: Grammar) -> PairInsert {
    let (l, r) = (&subs[pair.left], &subs[pair.right]);
    if l.user_id <= r.user_id {
        PairInsert {
            grammar: grammar.as_str(),
            left_submission: l.id,
            right_submission: r.id,
            left_user: l.user_id,
            right_user: r.user_id,
            similarity: pair.similarity,
            longest: pair.longest,
            overlap: pair.overlap,
            left_total: pair.left_total,
            right_total: pair.right_total,
            fragments: pair.fragments.clone(),
        }
    } else {
        PairInsert {
            grammar: grammar.as_str(),
            left_submission: r.id,
            right_submission: l.id,
            left_user: r.user_id,
            right_user: l.user_id,
            similarity: pair.similarity,
            longest: pair.longest,
            overlap: pair.overlap,
            left_total: pair.right_total,
            right_total: pair.left_total,
            fragments: pair
                .fragments
                .iter()
                .map(|f| engine::Fragment {
                    left: f.right,
                    right: f.left,
                    left_span: f.right_span,
                    right_span: f.left_span,
                    length: f.length,
                })
                .collect(),
        }
    }
}

fn analyse_run(host: &Host, run: &ClaimedRun) -> Result<(), SdkError> {
    let cfg = config::load(host, run.contest_id)?;
    let opts = cfg.engine_options();
    let mut contestants = 0usize;
    let mut subs = Vec::new();
    let mut documents: Vec<Document> = Vec::new();
    let attempts = attempts(host, run)?;
    for batch in attempts.chunks(64) {
        let ids: Vec<_> = batch.iter().map(|a| a.id).collect();
        let sources: Vec<SubmissionRow> = host.db.query_with_args(
            "SELECT id,user_id,language,files FROM submission
             WHERE contest_id=$1 AND problem_id=$2 AND id IN
             (SELECT jsonb_array_elements_text($3::jsonb)::int) ORDER BY user_id,id",
            &[
                serde_json::json!(run.contest_id),
                serde_json::json!(run.problem_id),
                serde_json::json!(ids),
            ],
        )?;
        // An attempt can disappear between selection and this page. Each
        // row carries its own id, so missing entries cannot shift a match.
        for mut sub in sources {
            let grammar = Grammar::for_language(&sub.language);
            let source = joined_source(&sub.files.take())?;
            let doc = Document::parse(sub.user_id, grammar, &source, &opts);
            // Consecutive rows of a contestant span at most three selected
            // versions. Identical structural copies need one comparison.
            let mut versions = documents
                .iter()
                .rev()
                .take_while(|d| d.user_id == sub.user_id)
                .peekable();
            if versions.peek().is_none() {
                contestants += 1;
            } else if versions.any(|d| {
                d.grammar == doc.grammar
                    && d.prints
                        .iter()
                        .map(|f| f.hash)
                        .eq(doc.prints.iter().map(|f| f.hash))
            }) {
                continue;
            }
            documents.push(doc);
            subs.push(sub);
        }
    }

    // A problem's pairs are flagged from the similarity one unrelated pair
    // is expected to reach.
    const CHANCE_PAIRS: f64 = 1.0;
    let engine::analyze::Analysis {
        pairs,
        field,
        shared,
        ignored,
    } = engine::analyze(&documents, &opts);
    let chance_at = engine::analyze::chance_threshold(&field, CHANCE_PAIRS);
    let examples: Vec<_> = shared
        .into_iter()
        .map(|s| Sample {
            submission_id: subs[s.document].id,
            first_line: s.first_line,
            last_line: s.last_line,
            holders: s.holders,
            shared_by: s.shared_by,
            length: s.length,
        })
        .collect();
    let rows: Vec<PairInsert> = pairs
        .iter()
        .map(|pair| oriented(pair, &subs, documents[pair.left].grammar))
        .collect();

    let tx = host.db.begin()?;
    for chunk in examples.chunks(1000) {
        tx.execute_with_args(
            "INSERT INTO dolos_common(run_id,submission_id,first_line,last_line,holders,shared_by,length)
             SELECT $1,x.* FROM jsonb_to_recordset($2::jsonb)
             AS x(submission_id int,first_line int,last_line int,holders int,shared_by jsonb,length int)",
            &[serde_json::json!(run.id), serde_json::to_value(chunk)?],
        )?;
    }
    for chunk in rows.chunks(128) {
        let mut p = Params::new();
        let insert = format!(
            "INSERT INTO dolos_pair (run_id, contest_id, problem_id, grammar, left_submission, \
           right_submission, left_user, right_user, similarity, longest, overlap, left_total, \
           right_total, fragments) \
         SELECT {run}, {contest}, {problem}, x.grammar, x.left_submission, x.right_submission, \
           x.left_user, x.right_user, x.similarity, x.longest, x.overlap, x.left_total, \
           x.right_total, x.fragments \
         FROM jsonb_to_recordset({rows}::jsonb) AS x(grammar text, left_submission int, \
           right_submission int, left_user int, right_user int, similarity double precision, \
           longest int, overlap int, left_total int, right_total int, fragments jsonb)",
            run = p.bind(run.id),
            contest = p.bind(run.contest_id),
            problem = p.bind(run.problem_id),
            rows = p.bind(serde_json::to_value(chunk)?),
        );
        tx.execute_with_args(&insert, &p.into_args())?;
    }
    // The run keeps what its comparisons ignored, so every reference pass
    // that follows it masks the same common code.
    let finished = tx.execute_with_args(
        "UPDATE dolos_run SET status = 'done', finished_at = NOW(), submissions = $1,
           pairs = $2, ignored = $3::jsonb, min_distinct = $4, min_similarity = $5,
           last_submission = $6, chance_at = $8::float8
         WHERE id = $7 AND status = 'running'",
        &[
            serde_json::json!(contestants),
            serde_json::json!(rows.len()),
            serde_json::to_value(&ignored)?,
            serde_json::json!(opts.min_distinct),
            serde_json::json!(opts.min_similarity),
            serde_json::json!(attempts.first().map_or(0, |row| row.last_submission)),
            serde_json::json!(run.id),
            serde_json::json!(chance_at),
        ],
    )?;
    if finished == 0 {
        return tx.rollback();
    }
    crate::references::lock_library(&tx, run.contest_id)?;
    crate::reference_pass::queue(&tx, run.contest_id, &[run.problem_id])?;
    // Older finished runs of the problem are superseded; their pairs go with
    // them. Reviews are independent of the lifetime of each run.
    let mut p = Params::new();
    let prune = format!(
        "DELETE FROM dolos_run WHERE contest_id = {} AND problem_id = {} AND id < {} \
         AND status IN ('done', 'failed')",
        p.bind(run.contest_id),
        p.bind(run.problem_id),
        p.bind(run.id),
    );
    tx.execute_with_args(&prune, &p.into_args())?;
    tx.commit()
}

#[derive(Debug, Deserialize)]
struct EndedContest {
    id: i32,
    ends_ms: i64,
}

#[derive(Debug, Deserialize)]
struct ProblemRow {
    problem_id: i32,
}

/// The problems of a contest, in its order.
pub fn contest_problem_ids(host: &Host, contest_id: i32) -> Result<Vec<i32>, SdkError> {
    let mut p = Params::new();
    let sql = format!(
        "SELECT problem_id FROM contest_problem WHERE contest_id = {} ORDER BY position, problem_id",
        p.bind(contest_id)
    );
    let rows: Vec<ProblemRow> = host.db.query_with_args(&sql, &p.into_args())?;
    Ok(rows.into_iter().map(|r| r.problem_id).collect())
}

/// Fail runs a lost call left running, queue the automatic check of every
/// contest that ended within the window and asks for one, and wake the queue
/// when runs wait in it.
pub fn sweep(host: &Host) -> Result<(), SdkError> {
    let mut p = Params::new();
    let stale = format!(
        "UPDATE dolos_run SET status = 'failed', finished_at = NOW(), \
           error = '{TIMED_OUT}' \
         WHERE status = 'running' AND started_at < NOW() - make_interval(mins => {}::int)",
        p.bind(STALE_RUN_MINUTES)
    );
    host.db.execute_with_args(&stale, &p.into_args())?;
    host.db.execute(
        "DELETE FROM dolos_export_page WHERE (export_id, page) IN (
            SELECT export_id, page FROM dolos_export_page WHERE expires_at <= NOW()
            ORDER BY expires_at LIMIT 1000
        )",
    )?;

    // Each contest closes on its clock: a pause moves its end later, and it
    // runs until its latest starter has had the full length. One whose end
    // moved later after its check is checked again at the new end.
    let mut p = Params::new();
    let ended = format!(
        "SELECT c.id, {end} AS ends_ms FROM contest c \
         WHERE c.deleted_at IS NULL AND {end} <= {now} \
           AND {end} > {now} - {hours}::int * 3600000 \
           AND NOT EXISTS (SELECT 1 FROM dolos_auto a WHERE a.contest_id = c.id \
             AND (a.ends_ms IS NULL OR a.ends_ms >= {end})) \
           AND ({end} <= {now} - {wait}::int * 3600000 \
             OR NOT EXISTS (SELECT 1 FROM submission s WHERE s.contest_id = c.id \
               AND s.status IN ('Queued', 'Pending', 'Compiling', 'Running'))) \
         ORDER BY {end}",
        end = broccoli_server_sdk::contest::closes_ms_sql("c", "NOW()"),
        now = broccoli_server_sdk::contest::instant_ms_sql("NOW()"),
        hours = p.bind(AUTO_CHECK_WINDOW_HOURS),
        wait = p.bind(JUDGING_WAIT_HOURS),
    );
    let contests: Vec<EndedContest> = host.db.query_with_args(&ended, &p.into_args())?;
    for contest in contests {
        if !config::load(host, contest.id)?.auto_check {
            continue;
        }
        let problems = contest_problem_ids(host, contest.id)?;
        let mut p = Params::new();
        let mark = format!(
            "INSERT INTO dolos_auto (contest_id, ends_ms) VALUES ({}, {}) \
             ON CONFLICT (contest_id) DO UPDATE \
               SET ends_ms = EXCLUDED.ends_ms, queued_at = NOW() \
               WHERE dolos_auto.ends_ms < EXCLUDED.ends_ms",
            p.bind(contest.id),
            p.bind(contest.ends_ms),
        );
        // Only the replica that marks the contest queues its check.
        if host.db.execute_with_args(&mark, &p.into_args())? == 1 {
            queue_runs(host, contest.id, &problems, Trigger::Auto, None)?;
        }
    }

    // Queued runs whose work timer is gone (the plugin was disabled, or the
    // timer spent its deliveries) start again here.
    crate::reference_pass::release_lost(host, STALE_RUN_MINUTES)?;
    if queued(host)? {
        wake(host)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_join_in_submitted_order() {
        let files = serde_json::json!([
            { "filename": "a.cpp", "content": "int a;" },
            { "filename": "b.cpp", "content": "int b;" }
        ]);
        assert_eq!(joined_source(&files).unwrap(), "int a;\nint b;");
    }

    #[test]
    fn a_pair_is_stored_with_the_lower_user_on_the_left() {
        let subs = vec![
            SubmissionRow {
                id: 10,
                user_id: 9,
                language: "cpp".into(),
                files: serde_json::json!([]),
            },
            SubmissionRow {
                id: 11,
                user_id: 3,
                language: "cpp".into(),
                files: serde_json::json!([]),
            },
        ];
        let pair = engine::PairResult {
            left: 0,
            right: 1,
            similarity: 0.9,
            longest: 4,
            overlap: 7,
            left_total: 20,
            right_total: 30,
            fragments: vec![engine::Fragment {
                left: [1, 2],
                right: [5, 6],
                left_span: [0, 0, 1, 3],
                right_span: [4, 2, 5, 9],
                length: 4,
            }],
        };
        let row = oriented(&pair, &subs, Grammar::Cpp);
        assert_eq!((row.left_user, row.right_user), (3, 9));
        assert_eq!((row.left_submission, row.right_submission), (11, 10));
        assert_eq!((row.left_total, row.right_total), (30, 20));
        assert_eq!(row.fragments[0].left, [5, 6]);
        assert_eq!(row.fragments[0].right, [1, 2]);
        assert_eq!(row.fragments[0].left_span, [4, 2, 5, 9]);
        assert_eq!(row.fragments[0].right_span, [0, 0, 1, 3]);
    }
}
