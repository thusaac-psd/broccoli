use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::dlq::DlqStats;
use crate::entity::dead_letter_message;
use crate::error::AppError;

use super::shared::{Pagination, validate_bulk_ids};
pub use broccoli_api_types::dlq::{DlqStatsResponse, MessageTypeCounts};

/// Which dead letter messages a list shows or a bulk action acts on: each
/// field set narrows the selection, and an unset one leaves it open. The one
/// rule the list and both bulk actions select by ([`Self::condition`]), so a
/// bulk action on a filter acts on exactly the messages the list shows for it.
#[derive(Debug, Default, Clone, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DlqFilter {
    #[schema(example = "stuck_submission")]
    pub message_type: Option<String>,
    #[schema(example = "MAX_RETRIES_EXCEEDED")]
    pub error_code: Option<String>,
    pub resolved: Option<bool>,
    /// Messages about a submission made in this contest.
    pub contest_id: Option<i32>,
    /// Messages about a submission to this problem.
    pub problem_id: Option<i32>,
    /// Messages last dead-lettered at or after this time.
    pub failed_since: Option<DateTime<Utc>>,
    /// Messages last dead-lettered before this time.
    pub failed_until: Option<DateTime<Utc>>,
}

impl DlqFilter {
    /// Whether it narrows nothing.
    pub fn is_empty(&self) -> bool {
        self.message_type.is_none()
            && self.error_code.is_none()
            && self.resolved.is_none()
            && self.contest_id.is_none()
            && self.problem_id.is_none()
            && self.failed_since.is_none()
            && self.failed_until.is_none()
    }

    /// The SQL condition on `dead_letter_message` it selects by. A message
    /// type no message has is a validation error.
    pub fn condition(&self) -> Result<sea_orm::Condition, AppError> {
        use sea_orm::sea_query::Query;
        use sea_orm::{ColumnTrait, Condition};

        use crate::entity::submission;

        let column = dead_letter_message::Column::MessageType;
        let mut condition = Condition::all();
        if let Some(message_type) = &self.message_type {
            let message_type = message_type
                .parse::<common::DlqMessageType>()
                .map_err(AppError::Validation)?;
            condition = condition.add(column.eq(message_type.to_string()));
        }
        if let Some(error_code) = &self.error_code {
            condition =
                condition.add(dead_letter_message::Column::ErrorCode.eq(error_code.as_str()));
        }
        if let Some(resolved) = self.resolved {
            condition = condition.add(dead_letter_message::Column::Resolved.eq(resolved));
        }
        let mut submissions = Condition::all();
        if let Some(contest_id) = self.contest_id {
            submissions = submissions.add(submission::Column::ContestId.eq(contest_id));
        }
        if let Some(problem_id) = self.problem_id {
            submissions = submissions.add(submission::Column::ProblemId.eq(problem_id));
        }
        if !submissions.is_empty() {
            condition = condition.add(
                dead_letter_message::Column::SubmissionId.in_subquery(
                    Query::select()
                        .column(submission::Column::Id)
                        .from(submission::Entity)
                        .cond_where(submissions)
                        .to_owned(),
                ),
            );
        }
        if let Some(since) = self.failed_since {
            condition = condition.add(dead_letter_message::Column::LastFailedAt.gte(since));
        }
        if let Some(until) = self.failed_until {
            condition = condition.add(dead_letter_message::Column::LastFailedAt.lt(until));
        }
        Ok(condition)
    }
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListDlqParams {
    #[param(example = "stuck_submission")]
    pub message_type: Option<String>,
    #[param(example = "MAX_RETRIES_EXCEEDED")]
    pub error_code: Option<String>,
    #[param(example = false)]
    pub resolved: Option<bool>,
    /// Messages about a submission made in this contest.
    pub contest_id: Option<i32>,
    /// Messages about a submission to this problem.
    pub problem_id: Option<i32>,
    /// Messages last dead-lettered at or after this time (RFC 3339).
    pub failed_since: Option<DateTime<Utc>>,
    /// Messages last dead-lettered before this time (RFC 3339).
    pub failed_until: Option<DateTime<Utc>>,
    #[param(example = 1)]
    pub page: Option<u64>,
    #[param(example = 20)]
    pub per_page: Option<u64>,
}

impl ListDlqParams {
    /// The messages the list shows.
    pub fn filter(&self) -> DlqFilter {
        DlqFilter {
            message_type: self.message_type.clone(),
            error_code: self.error_code.clone(),
            resolved: self.resolved,
            contest_id: self.contest_id,
            problem_id: self.problem_id,
            failed_since: self.failed_since,
            failed_until: self.failed_until,
        }
    }
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct DlqMessageResponse {
    #[schema(example = 1)]
    pub id: i32,
    #[schema(example = "job-abc123")]
    pub message_id: String,
    #[schema(example = "stuck_submission")]
    pub message_type: String,
    #[schema(example = 42)]
    pub submission_id: Option<i32>,
    #[schema(example = "MAX_RETRIES_EXCEEDED")]
    pub error_code: String,
    #[schema(example = "Database connection timeout")]
    pub error_message: String,
    /// Attempts recorded in `retry_history`: failed deliveries of an operation
    /// task, or each dead-lettering and operator retry of stuck work.
    #[schema(example = 3)]
    pub retry_count: i32,
    #[schema(example = "2025-09-01T08:00:00Z")]
    pub first_failed_at: DateTime<Utc>,
    #[schema(example = "2025-09-01T08:05:00Z")]
    pub created_at: DateTime<Utc>,
    /// When the message was last dead-lettered; a recurrence reopens the
    /// message and moves this forward. Lists sort by it, newest first.
    #[schema(example = "2025-09-02T10:00:00Z")]
    pub last_failed_at: DateTime<Utc>,
    /// Resolved by an operator, or, for a stuck submission, automatically once
    /// it finished with a verdict other than a system error.
    #[schema(example = false)]
    pub resolved: bool,
    pub resolved_at: Option<DateTime<Utc>>,
    /// The operator who resolved it; null when it was resolved automatically.
    pub resolved_by: Option<i32>,
}

impl From<dead_letter_message::Model> for DlqMessageResponse {
    fn from(m: dead_letter_message::Model) -> Self {
        Self {
            id: m.id,
            message_id: m.message_id,
            message_type: m.message_type,
            submission_id: m.submission_id,
            error_code: m.error_code,
            error_message: m.error_message,
            retry_count: m.retry_count,
            first_failed_at: m.first_failed_at,
            created_at: m.created_at,
            last_failed_at: m.last_failed_at,
            resolved: m.resolved,
            resolved_at: m.resolved_at,
            resolved_by: m.resolved_by,
        }
    }
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct DlqMessageDetailResponse {
    #[schema(example = 1)]
    pub id: i32,
    #[schema(example = "job-abc123")]
    pub message_id: String,
    #[schema(example = "stuck_submission")]
    pub message_type: String,
    #[schema(example = 42)]
    pub submission_id: Option<i32>,
    pub payload: serde_json::Value,
    #[schema(example = "MAX_RETRIES_EXCEEDED")]
    pub error_code: String,
    #[schema(example = "Database connection timeout")]
    pub error_message: String,
    /// Attempts recorded in `retry_history`: failed deliveries of an operation
    /// task, or each dead-lettering and operator retry of stuck work.
    #[schema(example = 3)]
    pub retry_count: i32,
    pub retry_history: serde_json::Value,
    #[schema(example = "2025-09-01T08:00:00Z")]
    pub first_failed_at: DateTime<Utc>,
    #[schema(example = "2025-09-01T08:05:00Z")]
    pub created_at: DateTime<Utc>,
    /// When the message was last dead-lettered; a recurrence reopens the
    /// message and moves this forward. Lists sort by it, newest first.
    #[schema(example = "2025-09-02T10:00:00Z")]
    pub last_failed_at: DateTime<Utc>,
    /// Resolved by an operator, or, for a stuck submission, automatically once
    /// it finished with a verdict other than a system error.
    #[schema(example = false)]
    pub resolved: bool,
    pub resolved_at: Option<DateTime<Utc>>,
    /// The operator who resolved it; null when it was resolved automatically.
    pub resolved_by: Option<i32>,
}

impl From<dead_letter_message::Model> for DlqMessageDetailResponse {
    fn from(m: dead_letter_message::Model) -> Self {
        Self {
            id: m.id,
            message_id: m.message_id,
            message_type: m.message_type,
            submission_id: m.submission_id,
            payload: m.payload,
            error_code: m.error_code,
            error_message: m.error_message,
            retry_count: m.retry_count,
            retry_history: m.retry_history,
            first_failed_at: m.first_failed_at,
            created_at: m.created_at,
            last_failed_at: m.last_failed_at,
            resolved: m.resolved,
            resolved_at: m.resolved_at,
            resolved_by: m.resolved_by,
        }
    }
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct DlqListResponse {
    pub data: Vec<DlqMessageResponse>,
    pub pagination: Pagination,
}

impl From<DlqStats> for DlqStatsResponse {
    fn from(s: DlqStats) -> Self {
        Self {
            total_unresolved: s.total_unresolved,
            total_resolved: s.total_resolved,
            unresolved_by_message_type: MessageTypeCounts {
                operation_task: s.operation_task_count,
                stuck_submission: s.stuck_submission_count,
                stuck_code_run: s.stuck_code_run_count,
                stuck_submission_judgement: s.stuck_submission_judgement_count,
                hook_event: s.hook_event_count,
            },
            unresolved_by_error_code: s.unresolved_by_error_code,
        }
    }
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct DlqRetryResponse {
    #[schema(example = "Message requeued for processing")]
    pub message: String,
}

/// The messages a bulk action acts on: the ones named (`message_ids`), or the
/// open ones a filter selects (`filter`), never both.
#[derive(Deserialize, utoipa::ToSchema)]
pub struct BulkDlqSelection {
    #[schema(example = json!([5, 7, 9]))]
    pub message_ids: Option<Vec<i32>>,
    pub filter: Option<DlqFilter>,
}

/// The most messages a filter may select for one bulk action.
pub const BULK_FILTER_LIMIT: u64 = 10_000;

impl BulkDlqSelection {
    /// The condition on `dead_letter_message` it selects by: the ids named,
    /// or the filter's matches that are still open. Refuses neither or both,
    /// and a filter that narrows nothing.
    pub fn condition(&self) -> Result<sea_orm::Condition, AppError> {
        use sea_orm::{ColumnTrait, Condition};
        match (&self.message_ids, &self.filter) {
            (Some(ids), None) => {
                validate_bulk_ids(ids, "message_ids", 1000)?;
                Ok(Condition::all().add(dead_letter_message::Column::Id.is_in(ids.clone())))
            }
            (None, Some(filter)) if !filter.is_empty() => Ok(filter
                .condition()?
                .add(dead_letter_message::Column::Resolved.eq(false))),
            (None, Some(_)) => Err(AppError::Validation(
                "'filter' must set at least one field".into(),
            )),
            (Some(_), Some(_)) => Err(AppError::Validation(
                "Cannot combine 'message_ids' with 'filter'".into(),
            )),
            (None, None) => Err(AppError::Validation(
                "Either 'message_ids' or 'filter' must be provided".into(),
            )),
        }
    }
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BulkRetryDlqResponse {
    #[schema(example = 2)]
    pub retried: usize,
    #[schema(example = 1)]
    pub skipped: usize,
    pub errors: Vec<BulkRetryError>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BulkRetryError {
    #[schema(example = 7)]
    pub id: i32,
    /// Why it was refused, as an error body's `code`.
    #[schema(example = "NOT_FOUND")]
    pub code: String,
    #[schema(example = "Submission 7 not found")]
    pub message: String,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BulkDeleteDlqResponse {
    #[schema(example = 3)]
    pub deleted: usize,
}
