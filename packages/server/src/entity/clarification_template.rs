use sea_orm::entity::prelude::*;

/// A canned reply a contest's judges share: a short title to pick it by and
/// the text it puts in the reply box.
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "clarification_template")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,

    #[sea_orm(indexed)]
    pub contest_id: i32,
    pub title: String,
    #[sea_orm(column_type = "Text")]
    pub content: String,
    pub created_by: i32,
    pub created_at: DateTimeUtc,

    #[sea_orm(belongs_to, from = "contest_id", to = "id", on_delete = "Cascade")]
    pub contest: HasOne<super::contest::Entity>,
    #[sea_orm(belongs_to, from = "created_by", to = "id")]
    pub creator: HasOne<super::user::Entity>,
}

impl ActiveModelBehavior for ActiveModel {}
