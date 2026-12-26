//! The post-contest report: how a contest's participants submitted and how
//! their submissions were judged, per problem and over the contest's time.
//! Staff read it before a contest's servers are torn down
//! (`models::contest_report`).
//!
//! It counts what a scoreboard counts: participants' submissions to the
//! contest's problems, whatever the contest type, and nothing of a
//! disqualified participant, whom it counts apart. Each submission is placed
//! on its contestant's own contest clock, so a late start, a pause or extra
//! time puts it where the contestant saw it.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::State;
use broccoli_server_sdk::contest::participant_elapsed_ms_sql;
use broccoli_server_sdk::permissions as perm;
use sea_orm::{DbBackend, FromQueryResult, Statement};
use tracing::instrument;

use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::path::AppPath;
use crate::models::contest_report::*;
use crate::state::AppState;
use crate::utils::contest::{closes_sql, contest_phase, ends_at, find_contest};

/// The most slices the timeline cuts a contest into.
const MAX_BUCKETS: i64 = 60;

/// The slice lengths a timeline picks from, in minutes: round numbers a
/// reader counts in.
const BUCKET_MINUTES: &[i64] = &[1, 2, 5, 10, 15, 20, 30, 60, 120, 180, 360, 720, 1440];

/// `a / b` rounded up, for a positive `b` and a `a` of at least zero.
fn ceil_div(a: i64, b: i64) -> i64 {
    (a + b - 1) / b
}

/// The slice of contest time that cuts a contest of `length_ms` into at most
/// `MAX_BUCKETS` slices: the shortest round one, or whole days past a day.
fn bucket_ms(length_ms: i64) -> i64 {
    const MINUTE: i64 = 60_000;
    let length = length_ms.max(MINUTE);
    BUCKET_MINUTES
        .iter()
        .map(|m| m * MINUTE)
        .find(|b| ceil_div(length, *b) <= MAX_BUCKETS)
        .unwrap_or_else(|| {
            let day = 1440 * MINUTE;
            ceil_div(ceil_div(length, MAX_BUCKETS), day) * day
        })
}

/// A participant's submission's outcome: its verdict once judged, how it
/// ended when it ended without one, `Pending` until then.
const OUTCOME_SQL: &str = "CASE WHEN s.status = 'Judged' THEN COALESCE(s.verdict::text, 'Judged') \
      WHEN s.status IN ('CompilationError', 'SystemError') THEN s.status::text \
      ELSE 'Pending' END";

const ACCEPTED_SQL: &str = "(s.status = 'Judged' AND s.verdict = 'Accepted')";

/// Ranked participants' submissions to the contest's problems, sent before
/// it closed for its last contestant, with the contest row as `c`, the
/// registration as `cu` and the contest problem as `cp`.
fn participant_submissions() -> String {
    format!(
        "submission s \
         JOIN contest c ON c.id = s.contest_id AND s.created_at <= {closes} \
         JOIN contest_user cu ON cu.contest_id = s.contest_id AND cu.user_id = s.user_id \
           AND cu.disqualified_at IS NULL \
         JOIN contest_problem cp ON cp.contest_id = s.contest_id AND cp.problem_id = s.problem_id",
        closes = closes_sql("c", "now()"),
    )
}

#[derive(Debug, FromQueryResult)]
struct ProblemRow {
    problem_id: i32,
    label: String,
    title: String,
    attempted_users: i64,
    solved_users: i64,
    first_solve_ms: Option<i64>,
}

#[derive(Debug, FromQueryResult)]
struct CountRow {
    problem_id: i32,
    outcome: String,
    bucket: i64,
    n: i64,
}

#[derive(Debug, FromQueryResult)]
struct HeadRow {
    participants: i64,
    disqualified: i64,
    submitters: i64,
    generated_at: chrono::DateTime<chrono::Utc>,
}

/// The report's problems, outcomes and timeline from the grouped counts
/// (one row per problem, outcome and slice) and each problem's people.
fn assemble(
    problems: Vec<ProblemRow>,
    counts: &[CountRow],
    bucket_ms: i64,
    length_ms: i64,
) -> (Vec<ReportProblem>, ReportTimeline) {
    let mut outcomes: BTreeMap<i32, BTreeMap<&str, i64>> = BTreeMap::new();
    let scheduled = ceil_div(length_ms.max(1), bucket_ms);
    let last = counts.iter().map(|c| c.bucket + 1).max().unwrap_or(0);
    let mut buckets: Vec<ReportBucket> = (0..scheduled.max(last))
        .map(|i| ReportBucket {
            start_ms: i * bucket_ms,
            submissions: 0,
            accepted: 0,
            pending: 0,
        })
        .collect();
    for row in counts {
        *outcomes
            .entry(row.problem_id)
            .or_default()
            .entry(row.outcome.as_str())
            .or_default() += row.n;
        if let Some(bucket) = usize::try_from(row.bucket)
            .ok()
            .and_then(|i| buckets.get_mut(i))
        {
            bucket.submissions += row.n;
            match row.outcome.as_str() {
                "Accepted" => bucket.accepted += row.n,
                "Pending" => bucket.pending += row.n,
                _ => {}
            }
        }
    }
    let problems = problems
        .into_iter()
        .map(|p| {
            let mut counts: Vec<ReportOutcomeCount> = outcomes
                .remove(&p.problem_id)
                .unwrap_or_default()
                .into_iter()
                .map(|(outcome, count)| ReportOutcomeCount {
                    outcome: outcome.to_owned(),
                    count,
                })
                .collect();
            counts.sort_by(|a, b| b.count.cmp(&a.count).then(a.outcome.cmp(&b.outcome)));
            ReportProblem {
                problem_id: p.problem_id,
                label: p.label,
                title: p.title,
                submissions: counts.iter().map(|c| c.count).sum(),
                attempted_users: p.attempted_users,
                solved_users: p.solved_users,
                first_solve_ms: p.first_solve_ms,
                outcomes: counts,
            }
        })
        .collect();
    (problems, ReportTimeline { bucket_ms, buckets })
}

#[utoipa::path(
    get,
    path = "/{id}/report",
    tag = "Contests",
    operation_id = "getContestReport",
    summary = "Read a contest's post-contest report",
    description = "Participants' submissions to the contest's problems: per problem, how many people tried and solved it, its first solve and its submissions by outcome (the verdict, `CompilationError`, `SystemError`, or `Pending` while being judged); and the submissions over the contest in equal slices of contest time, each on its contestant's own clock. A disqualified participant is counted in `disqualified` and in nothing else. Works for every contest type. Requires `contest:manage`.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 200, description = "The contest's report", body = ContestReport),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user))]
pub async fn get_contest_report(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
) -> Result<Json<ContestReport>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    let contest = find_contest(&state.db, contest_id).await?;
    let length_ms = (contest.end_time - contest.start_time)
        .num_milliseconds()
        .max(0);
    let bucket = bucket_ms(length_ms);
    let elapsed = participant_elapsed_ms_sql("c", "cu", "s.created_at");
    let submissions = participant_submissions();

    let head = HeadRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!(
            "SELECT (SELECT count(*) FROM contest_user \
                     WHERE contest_id = $1 AND disqualified_at IS NULL) AS participants, \
                    (SELECT count(*) FROM contest_user \
                     WHERE contest_id = $1 AND disqualified_at IS NOT NULL) AS disqualified, \
                    (SELECT count(DISTINCT s.user_id) FROM {submissions} \
                     WHERE s.contest_id = $1) AS submitters, \
                    now() AS generated_at"
        ),
        [contest_id.into()],
    ))
    .one(&state.db)
    .await?
    .ok_or_else(|| AppError::Internal("the report's head query returned no row".into()))?;

    let problems = ProblemRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!(
            "SELECT own.problem_id, own.label, p.title, \
                    count(DISTINCT s.user_id) AS attempted_users, \
                    count(DISTINCT s.user_id) FILTER (WHERE {ACCEPTED_SQL}) AS solved_users, \
                    (min({elapsed}) FILTER (WHERE {ACCEPTED_SQL}))::bigint AS first_solve_ms \
             FROM contest_problem own \
             JOIN problem p ON p.id = own.problem_id \
             LEFT JOIN ({submissions}) \
               ON s.contest_id = own.contest_id AND s.problem_id = own.problem_id \
             WHERE own.contest_id = $1 \
             GROUP BY own.problem_id, own.label, p.title, own.position \
             ORDER BY own.position, own.label"
        ),
        [contest_id.into()],
    ))
    .all(&state.db)
    .await?;

    let counts = CountRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!(
            "SELECT problem_id, outcome, bucket, count(*) AS n FROM ( \
               SELECT s.problem_id, {OUTCOME_SQL} AS outcome, \
                      GREATEST(0, floor(({elapsed}) / $2::float8))::bigint AS bucket \
               FROM {submissions} WHERE s.contest_id = $1) t \
             GROUP BY problem_id, outcome, bucket"
        ),
        [contest_id.into(), bucket.into()],
    ))
    .all(&state.db)
    .await?;

    let (problems, timeline) = assemble(problems, &counts, bucket, length_ms);
    Ok(Json(ContestReport {
        contest_id,
        title: contest.title.clone(),
        phase: contest_phase(&contest, head.generated_at),
        start_time: contest.start_time,
        end_time: ends_at(&contest, head.generated_at),
        length_ms,
        generated_at: head.generated_at,
        participants: head.participants,
        disqualified: head.disqualified,
        submitters: head.submitters,
        problems,
        timeline,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;

    #[test]
    fn a_contest_is_cut_into_round_slices_of_at_most_sixty() {
        assert_eq!(bucket_ms(0), MIN);
        assert_eq!(bucket_ms(60 * MIN), MIN);
        assert_eq!(bucket_ms(61 * MIN), 2 * MIN);
        assert_eq!(bucket_ms(5 * 60 * MIN), 5 * MIN);
        assert_eq!(bucket_ms(24 * 60 * MIN), 30 * MIN);
        assert_eq!(bucket_ms(7 * 24 * 60 * MIN), 180 * MIN);
        // Past what a day's slices cover: whole days.
        assert_eq!(bucket_ms(90 * 24 * 60 * MIN), 2 * 1440 * MIN);
    }

    fn problem(id: i32, label: &str) -> ProblemRow {
        ProblemRow {
            problem_id: id,
            label: label.into(),
            title: format!("Problem {label}"),
            attempted_users: 0,
            solved_users: 0,
            first_solve_ms: None,
        }
    }

    fn count(problem_id: i32, outcome: &str, bucket: i64, n: i64) -> CountRow {
        CountRow {
            problem_id,
            outcome: outcome.into(),
            bucket,
            n,
        }
    }

    #[test]
    fn counts_fold_into_each_problems_outcomes_and_the_timeline() {
        let (problems, timeline) = assemble(
            vec![problem(1, "A"), problem(2, "B")],
            &[
                count(1, "WrongAnswer", 0, 3),
                count(1, "Accepted", 1, 2),
                count(1, "WrongAnswer", 1, 1),
                // Extra time runs past the scheduled end.
                count(1, "Accepted", 4, 1),
            ],
            10 * MIN,
            30 * MIN,
        );
        assert_eq!(problems[0].submissions, 7);
        assert_eq!(
            problems[0].outcomes,
            vec![
                ReportOutcomeCount {
                    outcome: "WrongAnswer".into(),
                    count: 4
                },
                ReportOutcomeCount {
                    outcome: "Accepted".into(),
                    count: 3
                },
            ]
        );
        assert_eq!(problems[1].submissions, 0);
        assert!(problems[1].outcomes.is_empty());
        assert_eq!(timeline.bucket_ms, 10 * MIN);
        let cells: Vec<_> = timeline
            .buckets
            .iter()
            .map(|b| (b.start_ms / MIN, b.submissions, b.accepted))
            .collect();
        assert_eq!(
            cells,
            vec![(0, 3, 0), (10, 3, 2), (20, 0, 0), (30, 0, 0), (40, 1, 1)]
        );
    }

    #[test]
    fn a_contest_nobody_submitted_to_still_has_its_slices() {
        let (_, timeline) = assemble(vec![], &[], 5 * MIN, 12 * MIN);
        assert_eq!(timeline.buckets.len(), 3);
        assert!(timeline.buckets.iter().all(|b| b.submissions == 0));
    }
}
