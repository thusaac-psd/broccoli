//! Judging an administrator holds: for every problem, or for one problem.
//!
//! A hold stops the claim from taking the work it covers
//! (`held_judgement`, `held_code_run`, read inline by the claim
//! statement), so that work stays `Queued`, accepted and visibly waiting, and
//! what is already in flight finishes. Releasing a hold wakes the claim fibers
//! of every server in the same transaction, so held work is claimed at once,
//! in arrival order. A hold on every problem holds code runs too; a hold on
//! one problem holds only its judgements, since a code run reads no test data.
//!
//! Holds live in the `judging_hold` table, one per scope, so every replica
//! reads the same holds at claim time with no extra round trip.

use chrono::{DateTime, Utc};
use common::db::DatabaseConnection;
use sea_orm::{ConnectionTrait, DbBackend, DbErr, FromQueryResult, Statement, TransactionTrait};

use crate::services::judging::CLAIM_CHANNEL;

/// SQL: a unit whose submission row is aliased `submission` is held. The
/// hold on every problem is an uncorrelated test, so the planner evaluates it
/// once per statement, never per row.
pub(crate) fn held_judgement(submission: &str) -> String {
    format!(
        "(EXISTS (SELECT 1 FROM judging_hold WHERE problem_id IS NULL) \
          OR EXISTS (SELECT 1 FROM judging_hold jh WHERE jh.problem_id = {submission}.problem_id))"
    )
}

/// SQL: code runs are held (only by the hold on every problem).
pub(crate) fn held_code_run() -> &'static str {
    "EXISTS (SELECT 1 FROM judging_hold WHERE problem_id IS NULL)"
}

/// One hold, as the operations view shows it.
#[derive(Debug, Clone, PartialEq, FromQueryResult)]
pub struct Hold {
    pub id: i32,
    /// `None` for the hold on every problem.
    pub problem_id: Option<i32>,
    pub problem_title: Option<String>,
    pub reason: String,
    /// The display name of who placed it, while that account exists.
    pub held_by: Option<String>,
    pub held_at: DateTime<Utc>,
    /// Judgements waiting `Queued` that this hold covers.
    pub waiting: i64,
}

const SELECT_HOLDS: &str = "SELECT h.id, h.problem_id, p.title AS problem_title, h.reason, \
            u.display_name AS held_by, h.held_at, \
            (SELECT COUNT(*) FROM submission_judgement j JOIN submission s ON s.id = j.submission_id \
             WHERE j.status = 'Queued' \
               AND (h.problem_id IS NULL OR s.problem_id = h.problem_id))::bigint AS waiting \
     FROM judging_hold h \
     LEFT JOIN problem p ON p.id = h.problem_id \
     LEFT JOIN \"user\" u ON u.id = h.held_by";

/// Every hold, the hold on every problem first, then by when each was placed.
pub async fn list<C: ConnectionTrait>(db: &C) -> Result<Vec<Hold>, DbErr> {
    let rows = db
        .query_all_raw(Statement::from_string(
            DbBackend::Postgres,
            format!("{SELECT_HOLDS} ORDER BY h.problem_id IS NOT NULL, h.held_at, h.id"),
        ))
        .await?;
    rows.iter()
        .map(|row| Hold::from_query_result(row, ""))
        .collect()
}

/// What placing a hold did.
#[derive(Debug, Clone, PartialEq)]
pub enum Placed {
    /// The hold now in place: new, or the scope's existing hold with its
    /// reason replaced.
    Held(Hold),
    /// The problem does not exist.
    NoSuchProblem,
}

/// Holds judging of `problem_id` (every problem when `None`) for `reason`,
/// placed by `by`. A scope already held keeps its hold, which takes the new
/// reason.
pub async fn place(
    db: &DatabaseConnection,
    problem_id: Option<i32>,
    reason: &str,
    by: i32,
) -> Result<Placed, DbErr> {
    let txn = db.begin().await?;
    if let Some(problem_id) = problem_id {
        // The key-share lock keeps the problem until the hold is in, so a
        // problem deleted meanwhile answers "no such problem", never a
        // foreign-key error.
        let exists = txn
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT 1 FROM problem WHERE id = $1 FOR KEY SHARE",
                [problem_id.into()],
            ))
            .await?
            .is_some();
        if !exists {
            return Ok(Placed::NoSuchProblem);
        }
    }
    let row = txn
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO judging_hold (problem_id, reason, held_by) VALUES ($1, $2, $3) \
             ON CONFLICT ON CONSTRAINT judging_hold_scope_key \
             DO UPDATE SET reason = EXCLUDED.reason RETURNING id",
            [problem_id.into(), reason.into(), by.into()],
        ))
        .await?
        .ok_or_else(|| DbErr::RecordNotInserted)?;
    let id: i32 = row.try_get("", "id")?;
    let hold = one(&txn, id)
        .await?
        .ok_or_else(|| DbErr::RecordNotFound(format!("judging hold {id}")))?;
    txn.commit().await?;
    Ok(Placed::Held(hold))
}

async fn one<C: ConnectionTrait>(db: &C, id: i32) -> Result<Option<Hold>, DbErr> {
    db.query_one_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!("{SELECT_HOLDS} WHERE h.id = $1"),
        [id.into()],
    ))
    .await?
    .map(|row| Hold::from_query_result(&row, ""))
    .transpose()
}

/// Releases hold `id`, waking every server's claim in the same transaction
/// so the work it held is claimed at once. `false` when no such hold exists.
pub async fn release(db: &DatabaseConnection, id: i32) -> Result<bool, DbErr> {
    let txn = db.begin().await?;
    let removed = txn
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "DELETE FROM judging_hold WHERE id = $1",
            [id.into()],
        ))
        .await?
        .rows_affected()
        > 0;
    if removed {
        txn.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT pg_notify($1, $2)",
            [
                CLAIM_CHANNEL.into(),
                crate::services::judging::QUEUED_WAKE.into(),
            ],
        ))
        .await?;
    }
    txn.commit().await?;
    Ok(removed)
}
