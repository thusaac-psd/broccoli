use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// One pause of a contest (migration m0030): from `started_at` until
/// `ended_at`, still going while `ended_at` is `None`, with the users who
/// paused and resumed it and the reason given. The rows are the record of
/// every pause; the contest row carries the intervals as `contest.pauses`,
/// rewritten from this table by a trigger whenever a pause changes. Instants
/// are kept to the millisecond. Written only by `services::contest_pause`.
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "contest_pause")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,

    #[sea_orm(indexed)]
    pub contest_id: i32,

    pub started_at: DateTimeUtc,
    pub ended_at: Option<DateTimeUtc>,

    pub paused_by: Option<i32>,
    pub resumed_by: Option<i32>,

    #[sea_orm(column_type = "Text")]
    pub reason: String,

    #[sea_orm(belongs_to, from = "contest_id", to = "id")]
    pub contest: HasOne<super::contest::Entity>,
}

impl ActiveModelBehavior for ActiveModel {}
