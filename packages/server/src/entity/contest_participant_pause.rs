use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// One pause of one contestant alone (migration m0042): from `started_at`
/// until `ended_at`, still going while `ended_at` is `None`, with the users
/// who paused and resumed it and the reason given. The registration row
/// carries the intervals as `contest_user.pauses`, rewritten from this table
/// by a trigger. Instants are kept to the millisecond. Written only by
/// `services::participant_time`.
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "contest_participant_pause")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,

    pub contest_id: i32,
    pub user_id: i32,

    pub started_at: DateTimeUtc,
    pub ended_at: Option<DateTimeUtc>,

    pub paused_by: Option<i32>,
    pub resumed_by: Option<i32>,

    #[sea_orm(column_type = "Text")]
    pub reason: String,
}

impl ActiveModelBehavior for ActiveModel {}
