use broccoli_server_sdk::types::BroadcastScope;
use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// A broadcast key (migration m0054): a read-only, revocable credential for
/// one contest's spectator view. Only the key's SHA-256 is kept; written and
/// read only by `services::broadcast_key`.
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "broadcast_key")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,

    pub contest_id: i32,

    #[sea_orm(column_type = "Text")]
    pub label: String,

    /// The key's SHA-256, hex.
    #[serde(skip)]
    #[sea_orm(column_type = "Text", unique_key = "secret_hash")]
    pub secret_hash: String,

    /// The key's last four characters.
    #[sea_orm(column_type = "Text")]
    pub hint: String,

    /// Who the key is for (m0058).
    #[sea_orm(column_type = "Text")]
    pub scope: BroadcastScope,

    pub created_by: Option<i32>,
    pub created_at: DateTimeUtc,
    pub revoked_at: Option<DateTimeUtc>,
    pub last_used_at: Option<DateTimeUtc>,
}

impl ActiveModelBehavior for ActiveModel {}
