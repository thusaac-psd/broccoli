use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::shared::Pagination;

/// Where an archive is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveStatus {
    Queued,
    Running,
    Done,
    Failed,
}

impl From<crate::archive::job::Status> for ArchiveStatus {
    fn from(status: crate::archive::job::Status) -> Self {
        use crate::archive::job::Status;
        match status {
            Status::Queued => Self::Queued,
            Status::Running => Self::Running,
            Status::Done => Self::Done,
            Status::Failed => Self::Failed,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ArchiveContest {
    #[schema(example = 12)]
    pub id: i32,
    /// `None` once the contest is gone.
    #[schema(example = "Day 1")]
    pub title: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ArchiveRequester {
    pub id: i32,
    pub username: String,
    pub display_name: String,
}

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ArchiveProgress {
    /// Records written so far.
    pub done: i64,
    /// Records the archive holds in all; 0 until the export has counted them.
    pub total: i64,
}

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ArchiveResponse {
    pub id: i32,
    /// The contests, in the order they were picked.
    pub contests: Vec<ArchiveContest>,
    pub requested_by: Option<ArchiveRequester>,
    pub status: ArchiveStatus,
    pub progress: ArchiveProgress,
    /// The download's file name, once done.
    pub file_name: Option<String>,
    pub size_bytes: Option<i64>,
    /// What a finished archive lacks, such as a plugin whose records could
    /// not be read.
    pub warnings: Vec<String>,
    /// Why a failed export failed.
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ArchiveListResponse {
    pub data: Vec<ArchiveResponse>,
    pub pagination: Pagination,
}

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreateArchiveRequest {
    /// The contests to export, at most
    /// [`crate::handlers::archive::MAX_CONTESTS`].
    #[schema(example = json!([12, 13]))]
    pub contest_ids: Vec<i32>,
}

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ArchiveDownloadResponse {
    /// Downloads the archive at `GET /archives/{id}/file?ticket=<ticket>`
    /// without credentials, for [`crate::archive::ticket::TICKET_TTL`].
    pub ticket: String,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListArchivesParams {
    pub page: Option<u64>,
    pub per_page: Option<u64>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ArchiveFileParams {
    /// A ticket from `POST /archives/{id}/download`.
    pub ticket: String,
}
