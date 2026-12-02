//! How judging feels to contestants right now, for the operations view:
//! how long a submission waits for its verdict, how much is submitted and
//! judged each minute, and which system errors judging recorded. Aggregates
//! only, behind `system:view`: never a row the visibility kernel governs.
//!
//! One statement over the last [`TREND_MINUTES`] minutes, on the database
//! clock, through the `finalized_at` and `created_at` indexes.

use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, DbBackend, DbErr, FromQueryResult, Statement};

/// Minutes of per-minute trend the view charts.
pub const TREND_MINUTES: i64 = 60;
/// The window the headline latency and throughput figures cover.
pub const WINDOW_MINUTES: i64 = 5;
/// The window the system-error figures cover.
pub const ERROR_WINDOW_MINUTES: i64 = 15;

/// One minute of the trend.
#[derive(Debug, Clone, PartialEq, FromQueryResult)]
pub struct Minute {
    pub minute: DateTime<Utc>,
    /// Submissions created in the minute.
    pub submitted: i64,
    /// First judgements (a submission's own, not a rejudge) finalized in it.
    pub judged: i64,
    /// The 95th percentile of their wait from submission to verdict.
    pub p95_secs: Option<f64>,
    /// Judgements of any version that ended as a system error in it (one the
    /// retry may still take back included: a burst of them is the signal).
    pub system_errors: i64,
}

/// A system-error code and how often judging recorded it in the window.
#[derive(Debug, Clone, PartialEq, FromQueryResult)]
pub struct ErrorCount {
    pub code: String,
    pub count: i64,
}

/// The figures of [`read`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pulse {
    /// First judgements finalized in the last [`WINDOW_MINUTES`].
    pub judged: i64,
    /// Submissions created in the last [`WINDOW_MINUTES`].
    pub submitted: i64,
    pub p50_secs: Option<f64>,
    pub p95_secs: Option<f64>,
    pub max_secs: Option<f64>,
    /// System errors in the last [`ERROR_WINDOW_MINUTES`], by code, the most
    /// frequent first.
    pub system_errors: Vec<ErrorCount>,
    /// The last [`TREND_MINUTES`] minutes, oldest first, the current
    /// (partial) minute last.
    pub trend: Vec<Minute>,
}

impl Pulse {
    pub fn system_error_total(&self) -> i64 {
        self.system_errors.iter().map(|e| e.count).sum()
    }
}

#[derive(FromQueryResult)]
struct Headline {
    judged: i64,
    submitted: i64,
    p50_secs: Option<f64>,
    p95_secs: Option<f64>,
    max_secs: Option<f64>,
}

/// Reads the pulse.
pub async fn read<C: ConnectionTrait>(db: &C) -> Result<Pulse, DbErr> {
    let recent = format!(
        "SELECT j.finalized_at, j.version, {system_error} AS system_error, \
                GREATEST(EXTRACT(EPOCH FROM j.finalized_at - j.created_at), 0)::float8 AS wait \
         FROM submission_judgement j \
         WHERE j.finalized_at IS NOT NULL \
           AND j.finalized_at >= date_trunc('minute', NOW()) - interval '{back} minutes'",
        back = TREND_MINUTES - 1,
        system_error = crate::services::judging::system_error("j"),
    );
    let headline = db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "WITH recent AS ({recent}), \
                      firsts AS (SELECT wait FROM recent WHERE version = 1 \
                                 AND finalized_at >= NOW() - interval '{WINDOW_MINUTES} minutes') \
                 SELECT (SELECT COUNT(*) FROM firsts)::bigint AS judged, \
                        (SELECT COUNT(*) FROM submission \
                         WHERE created_at >= NOW() - interval '{WINDOW_MINUTES} minutes')::bigint \
                            AS submitted, \
                        (SELECT percentile_cont(0.5) WITHIN GROUP (ORDER BY wait) FROM firsts) \
                            AS p50_secs, \
                        (SELECT percentile_cont(0.95) WITHIN GROUP (ORDER BY wait) FROM firsts) \
                            AS p95_secs, \
                        (SELECT MAX(wait) FROM firsts) AS max_secs"
            ),
        ))
        .await?
        .ok_or_else(|| DbErr::RecordNotFound("the judging pulse".into()))?;
    let headline = Headline::from_query_result(&headline, "")?;

    let errors = db
        .query_all_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "SELECT COALESCE(j.error_code, '{UNKNOWN_CODE}') AS code, COUNT(*)::bigint AS count \
                 FROM submission_judgement j \
                 WHERE j.finalized_at IS NOT NULL \
                   AND j.finalized_at >= NOW() - interval '{ERROR_WINDOW_MINUTES} minutes' \
                   AND {system_error} \
                 GROUP BY 1 ORDER BY 2 DESC, 1",
                system_error = crate::services::judging::system_error("j"),
            ),
        ))
        .await?
        .iter()
        .map(|row| ErrorCount::from_query_result(row, ""))
        .collect::<Result<Vec<_>, _>>()?;

    let trend = db
        .query_all_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "WITH recent AS ({recent}), \
                      minutes AS (SELECT generate_series(date_trunc('minute', NOW()) \
                                                             - interval '{back} minutes', \
                                                         date_trunc('minute', NOW()), \
                                                         interval '1 minute') AS minute), \
                      judged AS (SELECT date_trunc('minute', finalized_at) AS minute, \
                                        COUNT(*) FILTER (WHERE version = 1) AS judged, \
                                        percentile_cont(0.95) WITHIN GROUP (ORDER BY wait) \
                                            FILTER (WHERE version = 1) AS p95_secs, \
                                        COUNT(*) FILTER (WHERE system_error) \
                                            AS system_errors \
                                 FROM recent GROUP BY 1), \
                      submitted AS (SELECT date_trunc('minute', created_at) AS minute, \
                                           COUNT(*) AS submitted \
                                    FROM submission \
                                    WHERE created_at >= date_trunc('minute', NOW()) \
                                                        - interval '{back} minutes' \
                                    GROUP BY 1) \
                 SELECT m.minute, COALESCE(s.submitted, 0)::bigint AS submitted, \
                        COALESCE(j.judged, 0)::bigint AS judged, j.p95_secs, \
                        COALESCE(j.system_errors, 0)::bigint AS system_errors \
                 FROM minutes m \
                 LEFT JOIN judged j ON j.minute = m.minute \
                 LEFT JOIN submitted s ON s.minute = m.minute \
                 ORDER BY m.minute",
                back = TREND_MINUTES - 1,
            ),
        ))
        .await?
        .iter()
        .map(|row| Minute::from_query_result(row, ""))
        .collect::<Result<Vec<_>, _>>()?;

    Ok(Pulse {
        judged: headline.judged,
        submitted: headline.submitted,
        p50_secs: headline.p50_secs,
        p95_secs: headline.p95_secs,
        max_secs: headline.max_secs,
        system_errors: errors,
        trend,
    })
}

/// One system error, for the drill-down: what failed, for whom, and why.
#[derive(Debug, Clone, PartialEq, FromQueryResult)]
pub struct SystemErrorRow {
    pub judgement_id: i32,
    pub submission_id: i32,
    /// The judgement's version: 1 is the submission's own, more a rejudge.
    pub version: i32,
    pub finalized_at: DateTime<Utc>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    /// The error stands: its retry budget is spent, or it can never pass,
    /// and the contestant sees it. Otherwise the retry may still take it
    /// back.
    pub stands: bool,
    pub user_id: i32,
    pub username: String,
    pub display_name: String,
    pub problem_id: i32,
    pub problem_title: String,
    pub contest_id: Option<i32>,
    pub contest_title: Option<String>,
    pub problem_label: Option<String>,
}

/// What [`list_system_errors`] selects.
#[derive(Debug, Clone, Default)]
pub struct SystemErrorFilter {
    /// Matched against username and display name.
    pub search: Option<String>,
    pub code: Option<String>,
    pub contest_id: Option<i32>,
    pub problem_id: Option<i32>,
    pub since_minutes: i64,
}

/// The `WHERE` of `filter`, over `submission_judgement j` joined to its
/// `submission s` and `"user" u`, with its bind values; the code left out
/// when `with_code` is false.
fn system_error_conditions(
    filter: &SystemErrorFilter,
    with_code: bool,
) -> (Vec<sea_orm::Value>, String) {
    let mut values: Vec<sea_orm::Value> = vec![filter.since_minutes.into()];
    let mut clauses = vec![
        "j.finalized_at IS NOT NULL".to_string(),
        "j.finalized_at >= NOW() - make_interval(mins => $1::int)".to_string(),
        crate::services::judging::system_error("j"),
    ];
    if let Some(search) = filter
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        values.push(format!("%{}%", crate::models::shared::escape_like(search)).into());
        let n = values.len();
        clauses.push(format!(
            "(u.username ILIKE ${n} ESCAPE '\\' OR u.display_name ILIKE ${n} ESCAPE '\\')"
        ));
    }
    if let (true, Some(code)) = (with_code, &filter.code) {
        values.push(code.clone().into());
        clauses.push(format!(
            "COALESCE(j.error_code, '{UNKNOWN_CODE}') = ${}",
            values.len()
        ));
    }
    if let Some(contest_id) = filter.contest_id {
        values.push(contest_id.into());
        clauses.push(format!("s.contest_id = ${}", values.len()));
    }
    if let Some(problem_id) = filter.problem_id {
        values.push(problem_id.into());
        clauses.push(format!("s.problem_id = ${}", values.len()));
    }
    (values, clauses.join(" AND "))
}

/// The code an error that recorded none is listed and filtered under.
pub const UNKNOWN_CODE: &str = "UNKNOWN";

/// Errors per code among what `filter` selects, whatever code it picks, the
/// most first: the figures a code filter shows.
pub async fn system_error_codes<C: ConnectionTrait>(
    db: &C,
    filter: &SystemErrorFilter,
) -> Result<Vec<(String, i64)>, DbErr> {
    let (values, where_) = system_error_conditions(filter, false);
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "SELECT COALESCE(j.error_code, '{UNKNOWN_CODE}') AS code, COUNT(*) AS n \
                 FROM submission_judgement j \
                 JOIN submission s ON s.id = j.submission_id \
                 JOIN \"user\" u ON u.id = s.user_id \
                 WHERE {where_} GROUP BY 1 ORDER BY n DESC, code"
            ),
            values,
        ))
        .await?;
    rows.iter()
        .map(|row| Ok((row.try_get("", "code")?, row.try_get("", "n")?)))
        .collect()
}

/// The page of system errors `filter` selects, the latest first: `limit`
/// of them after skipping `offset`. Rows the visibility kernel governs: the
/// caller requires staff permission.
pub async fn list_system_errors<C: ConnectionTrait>(
    db: &C,
    filter: &SystemErrorFilter,
    limit: u64,
    offset: u64,
) -> Result<Vec<SystemErrorRow>, DbErr> {
    let (mut values, where_) = system_error_conditions(filter, true);
    values.push((limit as i64).into());
    let limit = values.len();
    values.push((offset as i64).into());
    let offset = values.len();
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "SELECT j.id AS judgement_id, j.submission_id, j.version, j.finalized_at, \
                        j.error_code, j.error_message, \
                        (j.error_stands OR (s.status IN {terminal} \
                                            AND s.judge_epoch = j.judge_epoch)) AS stands, \
                        u.id AS user_id, u.username, u.display_name, \
                        p.id AS problem_id, p.title AS problem_title, \
                        s.contest_id, c.title AS contest_title, cp.label AS problem_label \
                 FROM submission_judgement j \
                 JOIN submission s ON s.id = j.submission_id \
                 JOIN \"user\" u ON u.id = s.user_id \
                 JOIN problem p ON p.id = s.problem_id \
                 LEFT JOIN contest c ON c.id = s.contest_id \
                 LEFT JOIN contest_problem cp \
                        ON cp.contest_id = s.contest_id AND cp.problem_id = s.problem_id \
                 WHERE {where_} \
                 ORDER BY j.finalized_at DESC, j.id DESC LIMIT ${limit} OFFSET ${offset}",
                terminal = common::StatusPhase::Terminal.sql_list(),
            ),
            values,
        ))
        .await?;
    rows.iter()
        .map(|row| SystemErrorRow::from_query_result(row, ""))
        .collect()
}
