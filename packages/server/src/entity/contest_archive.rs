//! Contest archives: one row per export job (`crate::archive::job`), and the
//! archive's blob once it is done.
use sea_orm::entity::prelude::*;

#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "contest_archive")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,

    /// The contests the archive holds, as a JSON array of ids in the order
    /// they were picked.
    #[sea_orm(column_type = "JsonBinary")]
    pub contest_ids: Json,

    pub requested_by: Option<i32>,

    /// Whether the archive holds its contests' sign-in activity: account
    /// events and submission addresses. Downloading it then also needs
    /// `contest:review_activity`.
    pub includes_activity: bool,

    /// `queued`, `running`, `done` or `failed` ([`crate::archive::job::Status`]).
    #[sea_orm(column_type = "Text")]
    pub status: String,

    pub progress_done: i64,
    pub progress_total: i64,

    #[sea_orm(column_type = "Text", nullable)]
    pub owner_server_id: Option<String>,
    /// The database clock when the running server last reported progress.
    pub heartbeat_at: Option<DateTimeUtc>,
    /// How many times a server has started this export.
    pub attempts: i32,

    #[sea_orm(column_type = "Text", nullable)]
    pub file_name: Option<String>,
    #[sea_orm(column_type = "Text", nullable)]
    pub blob_hash: Option<String>,
    pub size_bytes: Option<i64>,

    /// What the archive lacks, as a JSON array of strings: a plugin whose
    /// records could not be read, for one.
    #[sea_orm(column_type = "JsonBinary")]
    pub warnings: Json,

    #[sea_orm(column_type = "Text", nullable)]
    pub error: Option<String>,

    pub created_at: DateTimeUtc,
    pub started_at: Option<DateTimeUtc>,
    pub finished_at: Option<DateTimeUtc>,
}

impl ActiveModelBehavior for ActiveModel {}
