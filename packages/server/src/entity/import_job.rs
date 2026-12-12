//! Import jobs: one row per upload the platform imports in the background
//! (`crate::services::import_job`).
use sea_orm::entity::prelude::*;

#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "import_job")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,

    /// What the job imports: the `kind` tag of [`crate::services::import_job::Params`].
    #[sea_orm(column_type = "Text")]
    pub kind: String,
    /// What the request asked for, as [`crate::services::import_job::Params`].
    #[sea_orm(column_type = "JsonBinary")]
    pub params: Json,
    /// The uploaded archive, in the blob store.
    #[sea_orm(column_type = "Text")]
    pub input_hash: String,

    pub requested_by: i32,

    /// `queued`, `running`, `done` or `failed`.
    #[sea_orm(column_type = "Text")]
    pub status: String,

    pub progress_done: i64,
    pub progress_total: i64,

    #[sea_orm(column_type = "Text", nullable)]
    pub owner_server_id: Option<String>,
    /// The database clock when the running server last reported.
    pub heartbeat_at: Option<DateTimeUtc>,

    /// What a done job answers.
    #[sea_orm(column_type = "JsonBinary", nullable)]
    pub result: Option<Json>,
    /// Why a failed job failed: the HTTP status and error body the request
    /// would have answered.
    #[sea_orm(column_type = "JsonBinary", nullable)]
    pub error: Option<Json>,

    pub created_at: DateTimeUtc,
    pub started_at: Option<DateTimeUtc>,
    pub finished_at: Option<DateTimeUtc>,
}

impl ActiveModelBehavior for ActiveModel {}
