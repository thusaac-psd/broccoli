//! Response shapes of import jobs (`/import-jobs`, `services::import_job`).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::error::ErrorBody;

/// Where an import job is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImportJobStatus {
    /// Waiting for a server with room.
    Queued,
    Running,
    /// Ended with `result`.
    Done,
    /// Ended with `error`.
    Failed,
}

/// How many of a running job's steps (files, test cases) are done; `total`
/// is 0 until the job knows it.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ImportJobProgress {
    pub done: i64,
    pub total: i64,
}

/// Why a job failed: the HTTP status and error body its request would have
/// answered had it imported while the request waited.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ImportJobFailure {
    #[schema(example = 400)]
    pub status: u16,
    pub error: ErrorBody,
}

/// An import running in the background. Poll it until `status` is `done`
/// or `failed`.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ImportJobResponse {
    pub id: i32,
    /// What it imports: `package_preview`, `package_import` or
    /// `test_case_upload`.
    #[schema(example = "package_import")]
    pub kind: String,
    pub status: ImportJobStatus,
    pub progress: ImportJobProgress,
    /// What a done job answers.
    #[schema(value_type = Option<crate::services::import_job::ImportResult>)]
    pub result: Option<serde_json::Value>,
    pub error: Option<ImportJobFailure>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub finished_at: Option<chrono::DateTime<chrono::Utc>>,
}
