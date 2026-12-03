use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "contest_user")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub contest_id: i32,
    #[sea_orm(primary_key)]
    pub user_id: i32,
    #[sea_orm(belongs_to, from = "contest_id", to = "id")]
    pub contest: HasOne<super::contest::Entity>,
    #[sea_orm(belongs_to, from = "user_id", to = "id")]
    pub user: HasOne<super::user::Entity>,

    pub registered_at: DateTimeUtc,
    /// The room the contestant sits in at an onsite contest, if staff set one.
    #[sea_orm(column_type = "Text", nullable)]
    pub room: Option<String>,
    /// The contestant's seat (desk, table or machine name), if staff set one.
    #[sea_orm(column_type = "Text", nullable)]
    pub seat: Option<String>,
    /// How late this contestant starts, in seconds (m0040): they get the
    /// contest's full length from their own start.
    pub start_offset_seconds: i32,
}

impl ActiveModelBehavior for ActiveModel {}
