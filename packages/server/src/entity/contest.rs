use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

use crate::utils::soft_delete::SoftDeletable;

#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "contest")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,

    pub title: String,
    #[sea_orm(column_type = "Text")]
    pub description: String,

    pub activate_time: Option<DateTimeUtc>,
    pub deactivate_time: Option<DateTimeUtc>,
    pub start_time: DateTimeUtc,
    pub end_time: DateTimeUtc,

    #[sea_orm(default_value = false)]
    pub is_public: bool,

    #[sea_orm(default_value = false)]
    pub submissions_visible: bool,

    #[sea_orm(default_value = true)]
    pub show_compile_output: bool,

    #[sea_orm(default_value = true)]
    pub show_participants_list: bool,
    #[sea_orm(default_value = false)]
    pub public_results: bool,

    pub contest_type: Option<String>,

    /// Every pause of the contest, oldest first: the contest row's copy of
    /// `contest_pause`, rewritten by its trigger (migration m0038), so whoever
    /// reads the contest has its clock (`utils::contest::clock`).
    #[sea_orm(column_type = "JsonBinary")]
    pub pauses: broccoli_server_sdk::types::ContestPauses,

    /// The most any contestant's own clock trails the contest's, in
    /// milliseconds (a late start and finished pauses of their own), kept by
    /// the `contest_user_time_bounds_*` triggers (migration m0042).
    pub latest_lag_ms: i64,
    /// The most any contestant runs past the contest's end, in milliseconds
    /// (a late start, extra time and finished pauses of their own), kept by
    /// the same triggers. The contest runs until its last contestant is done.
    pub latest_overtime_ms: i64,
    /// When the earliest pause of a contestant alone that is still going
    /// began, epoch milliseconds, kept by the same triggers.
    pub held_since_ms: Option<i64>,

    #[sea_orm(has_many)]
    pub contest_pauses: HasMany<super::contest_pause::Entity>,

    #[sea_orm(has_many, via = "contest_user")]
    pub users: HasMany<super::user::Entity>,

    #[sea_orm(has_many, via = "contest_problem")]
    pub problems: HasMany<super::problem::Entity>,

    #[sea_orm(has_many)]
    pub submissions: HasMany<super::submission::Entity>,

    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
    pub deleted_at: Option<DateTimeUtc>,
}

impl ActiveModelBehavior for ActiveModel {}

impl SoftDeletable for Entity {
    type DeletedAtColumn = Column;
    fn deleted_at() -> Self::DeletedAtColumn {
        Column::DeletedAt
    }
}
