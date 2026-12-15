use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// What one broadcast source last reported (migration m0055): written by
/// `handlers::contest::report_broadcast_heartbeat`, read by
/// `handlers::contest::list_broadcast_sources`.
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "broadcast_source")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,

    #[sea_orm(unique_key = "contest_source")]
    pub contest_id: i32,

    /// The broadcast key it last reported with.
    pub key_id: i32,

    /// The page's own name for itself, unique in the contest.
    #[sea_orm(column_type = "Text", unique_key = "contest_source")]
    pub source: String,

    #[sea_orm(column_type = "Text")]
    pub kind: String,

    #[sea_orm(column_type = "Text")]
    pub showing: String,

    pub show_version: Option<i64>,
    pub data_age_ms: Option<i32>,

    #[sea_orm(column_type = "Text")]
    pub release: String,

    #[sea_orm(column_type = "Text", nullable)]
    pub address: Option<String>,

    pub first_seen_at: DateTimeUtc,
    pub last_seen_at: DateTimeUtc,

    /// When a source that sends the stream itself last reported it was
    /// sending (migration m0061); none if it never has.
    pub last_streamed_at: Option<DateTimeUtc>,

    /// Whether Operations watches it as it watches an overlay, by its own
    /// report (migration m0063).
    pub watched: bool,

    /// Since when it has reported itself degraded, without a report since
    /// that says it is not (migration m0063).
    pub degraded_since: Option<DateTimeUtc>,
}

impl ActiveModelBehavior for ActiveModel {}
