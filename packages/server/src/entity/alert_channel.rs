use sea_orm::entity::prelude::*;

/// A chat group bot the staff alerts are pushed to
/// (`services::alert_channels`).
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "alert_channel")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    /// What the admins call it ("运维群").
    pub name: String,
    /// The bot's webhook, its key in it: a secret, shown only masked.
    #[sea_orm(column_type = "Text")]
    pub webhook_url: String,
    /// Whether it takes the alerts of `AlertTopic::System`.
    pub system_alerts: bool,
    /// Whether it takes the alerts of `AlertTopic::Questions`.
    pub question_alerts: bool,
    /// The language pack its messages are written from.
    pub locale: String,
    pub created_at: DateTimeUtc,
}

impl ActiveModelBehavior for ActiveModel {}
