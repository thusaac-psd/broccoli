use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// A picture of a contest's broadcast artwork, by content hash (m0064).
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "contest_broadcast_asset")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub contest_id: i32,
    #[sea_orm(primary_key, auto_increment = false)]
    pub content_hash: String,
    /// What staff called it: the uploaded file's name, unless they gave one.
    #[sea_orm(column_type = "Text")]
    pub name: String,
    pub content_type: String,
    pub width: i32,
    pub height: i32,
    pub size: i64,
    pub created_at: DateTimeUtc,
}

impl ActiveModelBehavior for ActiveModel {}
