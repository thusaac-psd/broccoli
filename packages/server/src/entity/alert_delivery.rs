use sea_orm::entity::prelude::*;

/// What the alert channels were last told, one row (`id = 1`), see
/// `services::alert_channels`.
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "alert_delivery")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: i16,
    /// When a server last checked the alerts.
    pub checked_at: DateTimeUtc,
    /// The alerts standing at that check (`alert_channels::Sent`).
    #[sea_orm(column_type = "JsonBinary")]
    pub sent: serde_json::Value,
}

impl ActiveModelBehavior for ActiveModel {}
