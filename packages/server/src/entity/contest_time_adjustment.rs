use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// One change to a contestant's own time (migration m0041): a late start or
/// extra time set from `before_seconds` to `after_seconds`, or a pause or
/// resume of theirs, with who made it, when and why. The log of every
/// adjustment; written only by `services::participant_time`, in the
/// transaction that makes the change.
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "contest_time_adjustment")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,

    pub contest_id: i32,
    pub user_id: i32,

    /// `late_start`, `extra_time`, `pause` or `resume`.
    #[sea_orm(column_type = "Text")]
    pub kind: String,
    pub before_seconds: Option<i32>,
    pub after_seconds: Option<i32>,

    #[sea_orm(column_type = "Text")]
    pub reason: String,
    pub actor_id: Option<i32>,
    pub created_at: DateTimeUtc,
}

impl ActiveModelBehavior for ActiveModel {}
