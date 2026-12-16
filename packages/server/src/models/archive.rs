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

/// Something a finished archive lacks, as a code the UI words in the
/// viewer's language and the values it names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ArchiveWarning {
    pub code: ArchiveWarningCode,
    /// The values the code names, by name.
    pub params: std::collections::BTreeMap<String, String>,
}

/// What an [`ArchiveWarning`] says, and the `params` each names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ArchiveWarningCode {
    /// `path`: a file storage no longer holds.
    BlobMissing,
    /// `path`: a file whose stored hash is not one.
    BadHash,
    /// `plugin`, `contest`: the plugin's records stop short.
    PluginFailed,
    /// `plugin`: not served here in its published version, so not asked.
    PluginNotServed,
    /// `namespaces`: settings of plugins unknown here, left out since their
    /// secrets cannot be told apart.
    ConfigsLeftOut,
}

impl ArchiveWarning {
    pub fn new(code: ArchiveWarningCode, params: &[(&str, &str)]) -> Self {
        Self {
            code,
            params: params
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }
}

/// Why an export failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveError {
    /// Reading the records or writing the file failed.
    ExportFailed,
    /// The finished file could not be put in storage.
    StoreFailed,
    /// The servers running it stopped [`crate::archive::job::MAX_ATTEMPTS`]
    /// times before it finished.
    StoppedRepeatedly,
}

impl ArchiveError {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ExportFailed => "export_failed",
            Self::StoreFailed => "store_failed",
            Self::StoppedRepeatedly => "stopped_repeatedly",
        }
    }

    pub fn parse(code: &str) -> Option<Self> {
        [
            Self::ExportFailed,
            Self::StoreFailed,
            Self::StoppedRepeatedly,
        ]
        .into_iter()
        .find(|e| e.as_str() == code)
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
    /// Whether the archive holds sign-in activity; downloading it then also
    /// needs `contest:review_activity`.
    pub includes_activity: bool,
    pub status: ArchiveStatus,
    pub progress: ArchiveProgress,
    /// The download's file name, once done.
    pub file_name: Option<String>,
    pub size_bytes: Option<i64>,
    /// What a finished archive lacks, such as a plugin whose records could
    /// not be read.
    pub warnings: Vec<ArchiveWarning>,
    /// Why a failed export failed: an [`ArchiveError`] code. The details are
    /// in the server's log.
    pub error: Option<ArchiveError>,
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
    /// Also hold the contests' sign-in activity: every participant's account
    /// events around the contest and each submission's address and session.
    /// Needs `contest:review_activity`, as does downloading the archive.
    #[serde(default)]
    pub include_activity: bool,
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
    /// Only archives in this state.
    pub status: Option<ArchiveStatus>,
}

impl ArchiveStatus {
    /// How the database spells the state.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ArchiveFileParams {
    /// A ticket from `POST /archives/{id}/download`.
    pub ticket: String,
}
