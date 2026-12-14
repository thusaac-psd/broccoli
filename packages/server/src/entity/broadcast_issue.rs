use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// What one broadcast source reported going wrong, one row per condition
/// (migration m0060): written by `handlers::contest::report_broadcast_issue`,
/// read with the sources (`handlers::contest::list_broadcast_sources`).
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "broadcast_issue")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,

    #[sea_orm(unique_key = "contest_source_condition")]
    pub contest_id: i32,

    /// The broadcast key it last reported with.
    pub key_id: i32,

    #[sea_orm(column_type = "Text", unique_key = "contest_source_condition")]
    pub source: String,

    /// What went wrong, in the page's own word (`crash`, `feed`).
    #[sea_orm(column_type = "Text", unique_key = "contest_source_condition")]
    pub condition: String,

    /// The latest report's one line.
    #[sea_orm(column_type = "Text")]
    pub summary: String,

    /// The latest report's detail, such as a stack.
    #[sea_orm(column_type = "Text", nullable)]
    pub detail: Option<String>,

    #[sea_orm(column_type = "Text")]
    pub release: String,

    /// How many times it was reported.
    pub count: i32,

    pub first_at: DateTimeUtc,
    pub last_at: DateTimeUtc,
}

impl ActiveModelBehavior for ActiveModel {}
