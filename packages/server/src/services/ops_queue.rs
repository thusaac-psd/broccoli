//! The judging queue as the operations view lists it: each judgement and
//! code run waiting `Queued` or claimed and in flight, with who it is for,
//! what holds it back and which server runs it.
//!
//! Read only on demand, while an administrator has the list open: one page
//! of rows, then the hold and parked state of that page alone, so a long
//! backlog costs the read of its ids and never a fleet predicate per row.

use chrono::{DateTime, Utc};
use common::StatusPhase;
use sea_orm::{ConnectionTrait, DbBackend, DbErr, FromQueryResult, Statement};

use crate::services::judging::Unit;

/// Which part of the queue a list reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Waiting `Queued` for a claim, the longest waiting first.
    Waiting,
    /// Claimed by a server and being judged, the longest running first.
    Running,
}

/// What a queue list selects.
#[derive(Debug, Clone)]
pub struct Filter {
    pub phase: Phase,
    /// A submission or code run id, or text matched anywhere in the
    /// contestant's username or display name or the problem's title.
    pub search: Option<String>,
    /// Only the units of this problem.
    pub problem_id: Option<i32>,
}

/// One unit of the queue, as stored.
#[derive(Debug, Clone, FromQueryResult)]
pub struct Row {
    /// `judgement` or `code_run`.
    pub kind: String,
    pub id: i32,
    /// The judged submission; `None` for a code run.
    pub submission_id: Option<i32>,
    /// The judgement's version; `None` for a code run.
    pub version: Option<i32>,
    pub status: String,
    pub user_id: i32,
    pub username: String,
    pub display_name: String,
    pub problem_id: i32,
    pub problem_title: String,
    pub contest_id: Option<i32>,
    pub contest_title: Option<String>,
    pub problem_label: Option<String>,
    pub language: String,
    pub queued_at: DateTime<Utc>,
    /// Seconds since it last became `Queued`; negative while it is
    /// scheduled to be claimed later (a hand-back's delay).
    pub waiting_secs: f64,
    pub leased_at: Option<DateTime<Utc>>,
    /// Seconds since the current dispatch was claimed.
    pub running_secs: Option<f64>,
    pub owner_server_id: Option<String>,
    pub target_worker_id: Option<String>,
    pub dispatch_retries: i32,
}

/// A page of the queue with the state of its waiting rows.
#[derive(Debug, Clone)]
pub struct Page {
    pub rows: Vec<(Row, Waiting)>,
    /// Rows the filter's phase and search select.
    pub total: u64,
    /// Waiting rows the search selects, whatever the phase.
    pub waiting: u64,
    /// Running rows the search selects, whatever the phase.
    pub running: u64,
}

/// Why a waiting unit is not being judged yet; all false for a running one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Waiting {
    /// An administrator's judging hold covers it.
    pub held: bool,
    /// A plugin it needs has no enabled provider loaded on a live server.
    pub parked: bool,
}

/// The union of both units' rows the search selects, each with the columns
/// [`Row`] reads and its phase as `queued`. `$1` is the search pattern and
/// `$2` the search as an id, `$3` the problem (any may be NULL).
fn units() -> String {
    let live = |alias: &str| {
        format!(
            "({alias}.{queued} OR {alias}.status IN {in_flight})",
            queued = crate::dispatcher::QUEUED_PREDICATE,
            in_flight = StatusPhase::InFlight.sql_list(),
        )
    };
    let search = |id: &str| {
        format!(
            "($1::text IS NULL OR us.username ILIKE $1 ESCAPE '\\' \
              OR us.display_name ILIKE $1 ESCAPE '\\' OR p.title ILIKE $1 ESCAPE '\\' \
              OR {id} = $2::int) AND ($3::int IS NULL OR p.id = $3)"
        )
    };
    format!(
        "SELECT 'judgement' AS kind, j.id, j.submission_id, j.version, j.status::text AS status, \
                s.user_id, s.problem_id, s.contest_id, s.language, j.queued_at, j.leased_at, \
                j.owner_server_id, j.target_worker_id, j.dispatch_retries, \
                j.{queued} AS queued \
         FROM submission_judgement j \
         JOIN submission s ON s.id = j.submission_id \
         JOIN \"user\" us ON us.id = s.user_id \
         JOIN problem p ON p.id = s.problem_id \
         WHERE {live_j} AND {search_j} \
         UNION ALL \
         SELECT 'code_run', r.id, NULL, NULL, r.status::text, r.user_id, r.problem_id, \
                r.contest_id, r.language, r.queued_at, r.leased_at, r.owner_server_id, NULL, \
                r.dispatch_retries, r.{queued} \
         FROM code_run r \
         JOIN \"user\" us ON us.id = r.user_id \
         JOIN problem p ON p.id = r.problem_id \
         WHERE {live_r} AND {search_r}",
        queued = crate::dispatcher::QUEUED_PREDICATE,
        live_j = live("j"),
        live_r = live("r"),
        search_j = search("j.submission_id"),
        search_r = search("r.id"),
    )
}

/// The search's bind values: a LIKE pattern and, for a whole number, an id.
fn search_values(search: Option<&str>) -> (Option<String>, Option<i32>) {
    let Some(search) = search.map(str::trim).filter(|s| !s.is_empty()) else {
        return (None, None);
    };
    let pattern = format!("%{}%", crate::models::shared::escape_like(search));
    let id = search.trim_start_matches('#').parse::<i32>().ok();
    (Some(pattern), id)
}

/// The page of the queue `filter` selects: `limit` rows after `offset`.
pub async fn list(
    db: &common::db::DatabaseConnection,
    filter: &Filter,
    limit: u64,
    offset: u64,
) -> Result<Page, DbErr> {
    let (pattern, id) = search_values(filter.search.as_deref());
    let (queued, order) = match filter.phase {
        Phase::Waiting => (true, "x.queued_at, x.kind, x.id"),
        Phase::Running => (false, "x.leased_at NULLS LAST, x.kind, x.id"),
    };
    // The counts and the page read one snapshot, so a unit that finishes
    // between them is not counted on one and missing from the other.
    let txn = crate::services::read_snapshot::begin(db).await?;
    let jit = crate::providers::jit_off(&txn).await?;

    let counts = txn
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "SELECT COUNT(*) FILTER (WHERE x.queued)::bigint AS waiting, \
                        COUNT(*) FILTER (WHERE NOT x.queued)::bigint AS running \
                 FROM ({units}) x",
                units = units(),
            ),
            [pattern.clone().into(), id.into(), filter.problem_id.into()],
        ))
        .await?
        .ok_or_else(|| DbErr::RecordNotFound("the queue counts".into()))?;
    let waiting: i64 = counts.try_get("", "waiting")?;
    let running: i64 = counts.try_get("", "running")?;

    let rows = txn
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "SELECT x.kind, x.id, x.submission_id, x.version, x.status, \
                        x.user_id, us.username, us.display_name, \
                        x.problem_id, p.title AS problem_title, \
                        x.contest_id, c.title AS contest_title, cp.label AS problem_label, \
                        x.language, x.queued_at, \
                        EXTRACT(EPOCH FROM NOW() - x.queued_at)::float8 AS waiting_secs, \
                        x.leased_at, \
                        GREATEST(EXTRACT(EPOCH FROM NOW() - x.leased_at), 0)::float8 \
                            AS running_secs, \
                        x.owner_server_id, x.target_worker_id, x.dispatch_retries \
                 FROM ({units}) x \
                 JOIN \"user\" us ON us.id = x.user_id \
                 JOIN problem p ON p.id = x.problem_id \
                 LEFT JOIN contest c ON c.id = x.contest_id \
                 LEFT JOIN contest_problem cp \
                        ON cp.contest_id = x.contest_id AND cp.problem_id = x.problem_id \
                 WHERE x.queued = $4 \
                 ORDER BY {order} LIMIT $5 OFFSET $6",
                units = units(),
            ),
            [
                pattern.into(),
                id.into(),
                filter.problem_id.into(),
                queued.into(),
                i64::try_from(limit).unwrap_or(i64::MAX).into(),
                i64::try_from(offset).unwrap_or(i64::MAX).into(),
            ],
        ))
        .await?
        .iter()
        .map(|row| Row::from_query_result(row, ""))
        .collect::<Result<Vec<_>, _>>()?;

    let states = if queued {
        waiting_states(&txn, &rows, &jit).await?
    } else {
        Default::default()
    };
    txn.commit().await?;

    let rows = rows
        .into_iter()
        .map(|row| {
            let state = states
                .iter()
                .find(|(kind, id, _)| *kind == row.kind && *id == row.id)
                .map(|(_, _, state)| *state)
                .unwrap_or_default();
            (row, state)
        })
        .collect();
    let total = if queued { waiting } else { running };
    Ok(Page {
        rows,
        total: u64::try_from(total).unwrap_or(0),
        waiting: u64::try_from(waiting).unwrap_or(0),
        running: u64::try_from(running).unwrap_or(0),
    })
}

/// Whether each waiting row of a page is held or parked, read by the same
/// predicates the claim reads ([`Unit::held`], [`Unit::runnable`]) over the
/// page's own ids.
async fn waiting_states(
    txn: &common::db::DatabaseTransaction,
    rows: &[Row],
    jit: &crate::providers::JitOff<'_>,
) -> Result<Vec<(String, i32, Waiting)>, DbErr> {
    let mut states = Vec::with_capacity(rows.len());
    for (unit, kind) in [(Unit::Judgement, "judgement"), (Unit::CodeRun, "code_run")] {
        let ids: Vec<i32> = rows
            .iter()
            .filter(|r| r.kind == kind)
            .map(|r| r.id)
            .collect();
        if ids.is_empty() {
            continue;
        }
        let page = "u.id = ANY($1)";
        let found = txn
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                format!(
                    "SELECT u.id, {held} AS held, {runnable} AS runnable \
                     FROM {from} WHERE {page}",
                    held = unit.held(),
                    runnable = unit.runnable(page, jit),
                    from = unit.scan_from(),
                ),
                [ids.into()],
            ))
            .await?;
        for row in found {
            let id: i32 = row.try_get("", "id")?;
            let held: bool = row.try_get("", "held")?;
            let runnable: bool = row.try_get("", "runnable")?;
            states.push((
                kind.to_string(),
                id,
                Waiting {
                    held,
                    parked: !runnable,
                },
            ));
        }
    }
    Ok(states)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_searches_ids_too() {
        assert_eq!(
            search_values(Some(" #42 ")),
            (Some("%#42%".to_string()), Some(42))
        );
        assert_eq!(
            search_values(Some("ann")),
            (Some("%ann%".to_string()), None)
        );
        assert_eq!(search_values(Some("  ")), (None, None));
        assert_eq!(search_values(None), (None, None));
    }

    #[test]
    fn each_unit_reads_its_own_live_statuses() {
        let sql = units();
        assert!(sql.contains("j.status = 'Queued' OR j.status IN ("));
        assert!(sql.contains("r.status = 'Queued' OR r.status IN ("));
    }
}
