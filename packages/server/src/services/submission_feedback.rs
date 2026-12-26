//! Atomic admission and durable, plugin-owned public feedback.
use crate::entity::{plugin_storage, submission};
use crate::error::{AdmissionRefused, AppError};
use crate::state::AppState;
use crate::utils::advisory_lock;
use broccoli_server_sdk::types::{
    FeedbackOutcome, FeedbackUpdateOutcome, SubmissionAdmission, SubmissionFeedbackAction,
    SubmissionFeedbackQuery, SubmissionFeedbackRecord, SubmissionFeedbackResult,
    SubmissionSlotObservation, SubmissionSlotToken,
};
use chrono::{DateTime, Utc};
use common::db::DatabaseConnection;
use common::{SubmissionStatus, Verdict};
use sea_orm::{
    ActiveModelTrait, ConnectionTrait, DbBackend, DbErr, EntityTrait, ExprTrait, QuerySelect, Set,
    Statement, TransactionTrait,
};
use serde_json::{Value, json};
use std::collections::HashMap;

/// SQL predicate: the feedback row aliased `alias` is withheld.
fn withheld_sql(alias: &str) -> String {
    format!(
        "{alias}.outcome <> '{}'",
        FeedbackOutcome::Released.as_str()
    )
}

/// The submission status a viewer sees, as a SQL expression over
/// `submission`, for status filters and sorting: `NULL` while its feedback is
/// withheld from the viewer, so no status filter matches it and a status
/// sort cannot place it by its real status.
pub fn public_status(can_view_all: bool) -> sea_orm::sea_query::Expr {
    sea_orm::sea_query::Expr::cust(public_status_sql(can_view_all, "submission"))
}

/// [`public_status`] as SQL over the `submission` row aliased `row`.
pub fn public_status_sql(can_view_all: bool, row: &str) -> String {
    public_column_sql(can_view_all, row, "status")
}

/// The submission verdict a viewer sees, as a SQL expression over
/// `submission`, for verdict filters: `NULL` while its feedback is withheld
/// from the viewer, so no verdict filter matches it.
fn public_verdict(can_view_all: bool) -> sea_orm::sea_query::Expr {
    sea_orm::sea_query::Expr::cust(public_column_sql(can_view_all, "submission", "verdict"))
}

/// Whether a submission shows `verdict` to a viewer, for verdict filters. A
/// submission that did not compile shows that as its result and stores it only
/// as its status, so its verdict filter matches the status.
pub fn shows_verdict(can_view_all: bool, verdict: &Verdict) -> sea_orm::sea_query::Expr {
    let shown = if is_compilation_error(verdict) {
        public_status(can_view_all)
    } else {
        public_verdict(can_view_all)
    };
    shown.eq(verdict.as_str())
}

/// Whether a verdict filter names the result of a submission that did not
/// compile, which is a status (see [`shows_verdict`]).
pub fn is_compilation_error(verdict: &Verdict) -> bool {
    verdict.as_str() == SubmissionStatus::CompilationError.to_string()
}

/// `column` of the `submission` row aliased `row`, or `NULL` while its
/// feedback is withheld from a viewer who does not see withheld feedback.
fn public_column_sql(can_view_all: bool, row: &str, column: &str) -> String {
    if can_view_all {
        return format!("{row}.{column}");
    }
    format!(
        "CASE WHEN EXISTS (SELECT 1 FROM submission_feedback f WHERE f.submission_id = {row}.id AND {}) THEN NULL ELSE {row}.{column} END",
        withheld_sql("f")
    )
}

fn parse_outcome(value: &str) -> Result<FeedbackOutcome, DbErr> {
    FeedbackOutcome::parse(value)
        .ok_or_else(|| DbErr::Custom(format!("Unknown submission feedback outcome {value:?}")))
}

/// The contestant whose submission [`insert_admitted`] writes, for the
/// window check under their row lock: the window as of `checked_at`, the
/// instant the handler checked it open.
pub struct ParticipantWindow<'a> {
    pub auth_user: &'a crate::extractors::auth::AuthUser,
    pub contest: &'a crate::entity::contest::Model,
    pub checked_at: DateTime<Utc>,
}

/// No connection spans a guest call. The host compares opaque storage bytes,
/// advances its own revision, inserts the submission and holds feedback atomically.
pub async fn insert_admitted(
    state: &AppState,
    mut new: submission::ActiveModel,
    admission: &SubmissionAdmission,
    plugin_id: &str,
    window: Option<ParticipantWindow<'_>>,
) -> Result<submission::Model, AppError> {
    let txn = state.db.begin().await?;
    if let Some(slot) = &admission.slot {
        // Namespaces are chosen by plugins. Lock before checking the generation,
        // including when two admissions guard different storage keys.
        advisory_lock::lock_xact(&txn, &format!("submission-slot:{plugin_id}:{}", slot.key()))
            .await?;
        let (generation, pending) = slot_state(&txn, plugin_id, slot.key()).await?;
        if generation != slot.generation() || pending.is_some() {
            return Err(AppError::AdmissionRefused(AdmissionRefused::SlotInFlight));
        }
    }
    let row = plugin_storage::Entity::find_by_id((
        plugin_id.to_owned(),
        "default".to_owned(),
        admission.guard.key().to_owned(),
    ))
    .lock_exclusive()
    .one(&txn)
    .await?
    .ok_or(AppError::AdmissionRefused(AdmissionRefused::StateChanged))?;
    if crate::utils::text::plugin_storage_text(&row.data) != admission.guard.expected_value() {
        return Err(AppError::AdmissionRefused(AdmissionRefused::StateChanged));
    }
    let mut guarded: plugin_storage::ActiveModel = row.clone().into();
    guarded.revision = Set(row
        .revision
        .checked_add(1)
        .ok_or_else(|| AppError::Internal("Storage revision overflow".into()))?);
    guarded.update(&txn).await?;
    let clock = txn
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT clock_timestamp() AS now".to_owned(),
        ))
        .await?
        .ok_or_else(|| AppError::Internal("Missing database clock".into()))?;
    let now: DateTime<Utc> = clock.try_get("", "now")?;
    if admission
        .latest_arrival_ms
        .is_some_and(|end| i128::from(now.timestamp_micros()) >= i128::from(end) * 1000)
    {
        return Err(AppError::AdmissionRefused(AdmissionRefused::TooLate));
    }
    if let Some(window) = window {
        crate::utils::contest::lock_participant_window(
            &txn,
            window.auth_user,
            window.contest,
            window.checked_at,
        )
        .await?;
    }
    new.created_at = Set(now);
    let (model, _judgement) = crate::services::judging::create_submission(&txn, new).await?;
    txn.execute_raw(Statement::from_sql_and_values(DbBackend::Postgres,
        "INSERT INTO submission_feedback (submission_id, contest_id, user_id, plugin_id, state_key, metadata, slot_key) VALUES ($1,$2,$3,$4,$5,$6,$7)",
        [model.id.into(), model.contest_id.into(), model.user_id.into(), plugin_id.into(),
         admission.feedback_key.clone().into(), admission.metadata.clone().into(), admission.slot.as_ref().map(|s| s.key().to_owned()).into()])).await?;
    txn.commit().await?;
    Ok(model)
}

/// The capability is scoped to its caller; plugins cannot read another owner's records.
pub async fn query(
    db: &impl ConnectionTrait,
    plugin_id: &str,
    query: &SubmissionFeedbackQuery,
) -> Result<Vec<SubmissionFeedbackRecord>, DbErr> {
    let rows = db.query_all_raw(Statement::from_sql_and_values(DbBackend::Postgres,
        format!("SELECT f.submission_id, f.contest_id, f.user_id, s.problem_id,
        (EXTRACT(EPOCH FROM s.created_at)*1000000)::bigint AS submitted_at_us,
        s.status::text AS status, s.verdict, f.state_key, f.metadata, f.outcome, f.public_result, f.slot_key
        FROM submission_feedback f JOIN submission s ON s.id = f.submission_id
        WHERE f.plugin_id = $1 AND ($2::text IS NULL OR f.state_key = $2)
        AND ($3::text IS NULL OR f.slot_key = $3)
        AND ($4::boolean = false OR {withheld})
        AND f.submission_id > $5
        AND ($7::jsonb IS NULL OR f.submission_id IN (SELECT value::int FROM jsonb_array_elements_text($7)))
        ORDER BY f.submission_id LIMIT $6", withheld = withheld_sql("f")),
        [plugin_id.into(), query.key.clone().into(), query.slot_key.clone().into(), query.unpublished_only.into(),
         query.after_id.into(), i64::from(query.page_size()).into(),
         query.submission_ids.as_ref().map(serde_json::to_value).transpose().map_err(|e| DbErr::Custom(e.to_string()))?.into()])).await?;
    let mut records = Vec::new();
    for row in rows {
        let submission_id = row.try_get("", "submission_id")?;
        let status: String = row.try_get("", "status")?;
        let verdict: Option<String> = row.try_get("", "verdict")?;
        let public_result: Option<Value> = row.try_get("", "public_result")?;
        let outcome: String = row.try_get("", "outcome")?;
        records.push(SubmissionFeedbackRecord {
            submission_id,
            contest_id: row.try_get("", "contest_id")?,
            user_id: row.try_get("", "user_id")?,
            problem_id: row.try_get("", "problem_id")?,
            submitted_at_us: row.try_get("", "submitted_at_us")?,
            status: serde_json::from_value(json!(status))
                .map_err(|e| DbErr::Custom(e.to_string()))?,
            verdict: verdict
                .map(|v| serde_json::from_value(json!(v)))
                .transpose()
                .map_err(|e| DbErr::Custom(e.to_string()))?,
            key: row.try_get("", "state_key")?,
            metadata: row.try_get("", "metadata")?,
            outcome: parse_outcome(&outcome)?,
            slot_key: row.try_get("", "slot_key")?,
            result: public_result
                .map(serde_json::from_value)
                .transpose()
                .map_err(|e| DbErr::Custom(e.to_string()))?,
        });
    }
    Ok(records)
}

/// Read only the generation and outstanding record, regardless of slot history.
async fn slot_state(
    db: &impl ConnectionTrait,
    plugin_id: &str,
    key: &str,
) -> Result<(Option<i32>, Option<i32>), DbErr> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT
         (SELECT submission_id FROM submission_feedback WHERE plugin_id = $1 AND slot_key = $2
          ORDER BY submission_id DESC LIMIT 1) AS generation,
         (SELECT submission_id FROM submission_feedback WHERE plugin_id = $1 AND slot_key = $2
          AND outcome = $3 LIMIT 1) AS pending",
            [
                plugin_id.into(),
                key.into(),
                FeedbackOutcome::Pending.as_str().into(),
            ],
        ))
        .await?
        .ok_or_else(|| DbErr::Custom("Missing slot observation".into()))?;
    Ok((row.try_get("", "generation")?, row.try_get("", "pending")?))
}

pub async fn observe_slot(
    db: &DatabaseConnection,
    plugin_id: &str,
    key: &str,
) -> Result<SubmissionSlotObservation, DbErr> {
    let (generation, pending) = slot_state(db, plugin_id, key).await?;
    let pending = if let Some(id) = pending {
        query(
            db,
            plugin_id,
            &SubmissionFeedbackQuery {
                submission_ids: Some(vec![id]),
                limit: 1,
                ..Default::default()
            },
        )
        .await?
        .into_iter()
        .find(|r| r.holds_slot())
    } else {
        None
    };
    Ok(SubmissionSlotObservation {
        token: SubmissionSlotToken::new(key.to_owned(), generation),
        pending,
    })
}

/// Serialize competing releases on the feedback row. Raw judgements are never
/// modified. Missing/foreign rows and conflicting final releases are errors.
pub async fn update(
    db: &DatabaseConnection,
    plugin_id: &str,
    id: i32,
    action: &SubmissionFeedbackAction,
) -> Result<FeedbackUpdateOutcome, DbErr> {
    let txn = db.begin().await?;
    let locked = txn
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT submission_id FROM submission_feedback WHERE plugin_id = $1
         AND submission_id = $2 FOR UPDATE",
            [plugin_id.into(), id.into()],
        ))
        .await?;
    if locked.is_none() {
        return Err(DbErr::Custom(
            "Feedback record not found for this plugin".into(),
        ));
    }
    let mut record = query(
        &txn,
        plugin_id,
        &SubmissionFeedbackQuery {
            submission_ids: Some(vec![id]),
            limit: 1,
            ..Default::default()
        },
    )
    .await?
    .pop()
    .ok_or_else(|| DbErr::Custom("Feedback record not found".into()))?;
    let result = record
        .apply_action(action)
        .map_err(|e| DbErr::Custom(e.into()))?;
    if result == FeedbackUpdateOutcome::Applied {
        txn.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE submission_feedback SET outcome = $1, public_result = $2
             WHERE plugin_id = $3 AND submission_id = $4",
            [
                record.outcome.as_str().into(),
                record
                    .result
                    .as_ref()
                    .map(serde_json::to_value)
                    .transpose()
                    .map_err(|e| DbErr::Custom(e.to_string()))?
                    .into(),
                plugin_id.into(),
                id.into(),
            ],
        ))
        .await?;
    }
    txn.commit().await?;
    Ok(result)
}

/// What a viewer whom plugins narrow sees of a submission's plugin-owned
/// feedback.
#[derive(Clone, Debug)]
pub enum Feedback {
    /// Withheld: the outcome is not shown (`Withheld::Hidden`).
    Withheld,
    /// Released with a result that replaces the judged one.
    Published(SubmissionFeedbackResult),
}

pub async fn load(state: &AppState, ids: &[i32]) -> Result<HashMap<i32, Feedback>, AppError> {
    let mut feedback = HashMap::new();
    if ids.is_empty() {
        return Ok(feedback);
    }
    let placeholders = (1..=ids.len())
        .map(|n| format!("${n}"))
        .collect::<Vec<_>>()
        .join(",");
    let rows = state.db.query_all_raw(Statement::from_sql_and_values(DbBackend::Postgres,
        format!("SELECT f.submission_id, f.outcome, f.public_result FROM submission_feedback f WHERE f.submission_id IN ({placeholders}) AND ({} OR f.public_result IS NOT NULL)", withheld_sql("f")),
        ids.iter().copied().map(Into::into))).await?;
    for row in rows {
        let id = row.try_get("", "submission_id")?;
        let outcome: String = row.try_get("", "outcome")?;
        let value = if parse_outcome(&outcome)?.is_withheld() {
            Feedback::Withheld
        } else {
            let result: Value = row.try_get("", "public_result")?;
            Feedback::Published(
                serde_json::from_value(result).map_err(|e| AppError::Internal(e.to_string()))?,
            )
        };
        feedback.insert(id, value);
    }
    Ok(feedback)
}

/// Overlay a released result on a submission shape's fields. Presentation
/// overlays use submission API fields, never contest-specific verdicts.
pub fn publish(value: &mut Value, result: &SubmissionFeedbackResult) {
    apply_public_result(value, result);
    if value["result"].is_object() {
        apply_public_result(&mut value["result"], result);
    }
}

fn apply_public_result(value: &mut Value, result: &SubmissionFeedbackResult) {
    if value.get("verdict").is_some() {
        value["verdict"] = json!(result.verdict);
    }
    if value.get("score").is_some() {
        value["score"] = json!(result.score);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_results_support_arbitrary_plugin_verdicts() {
        let mut value = json!({"status":"Judged","result":{"verdict":"Accepted","score":1}});
        publish(
            &mut value,
            &SubmissionFeedbackResult {
                verdict: broccoli_server_sdk::types::Verdict::Other("ExampleResult".into()),
                score: 7.0,
            },
        );
        assert_eq!(value["result"]["verdict"], "ExampleResult");
        assert_eq!(value["result"]["score"], 7.0);
    }
}
