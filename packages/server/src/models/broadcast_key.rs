use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use broccoli_server_sdk::types::BroadcastScope;

use crate::entity::broadcast_key;

#[derive(Deserialize, utoipa::ToSchema)]
pub struct CreateBroadcastKeyRequest {
    /// What the key is for, so organizers can tell keys apart. Required, at
    /// most 100 characters.
    #[schema(example = "OBS, production desk")]
    pub label: String,
    /// Who the key is for: `overlay` (the default) for the on-air sources,
    /// `desk` for the people presenting the broadcast. Both read the same
    /// results; a plugin route may show a desk key more of the broadcast's
    /// own material.
    #[serde(default)]
    pub scope: BroadcastScope,
}

/// A broadcast key as organizers list it. The key itself is never shown
/// again after it is made; `hint` is its last four characters.
#[derive(Serialize, utoipa::ToSchema)]
pub struct BroadcastKeyResponse {
    pub id: i32,
    pub contest_id: i32,
    #[schema(example = "OBS, production desk")]
    pub label: String,
    #[schema(example = "x9Qa")]
    pub hint: String,
    pub scope: BroadcastScope,
    /// Who made it; `None` once their account is gone.
    #[schema(example = "admin")]
    pub created_by: Option<String>,
    pub created_at: DateTime<Utc>,
    /// When it was revoked; a revoked key reads nothing.
    pub revoked_at: Option<DateTime<Utc>>,
    /// When it last read something, to the minute.
    pub last_used_at: Option<DateTime<Utc>>,
}

impl BroadcastKeyResponse {
    pub fn new(key: broadcast_key::Model, created_by: Option<String>) -> Self {
        Self {
            id: key.id,
            contest_id: key.contest_id,
            label: key.label,
            hint: key.hint,
            scope: key.scope,
            created_by,
            created_at: key.created_at,
            revoked_at: key.revoked_at,
            last_used_at: key.last_used_at,
        }
    }
}

/// A key just made: the only time the key itself is shown.
#[derive(Serialize, utoipa::ToSchema)]
pub struct CreatedBroadcastKeyResponse {
    /// The key, to send as the `X-Broadcast-Key` header; an overlay page is
    /// given it to send. Shown once: only its hash is kept.
    #[schema(example = "bk_3q2-7wFh0Zk1u8VJ9mN4pLrT6sYcXeA5bDgHiKoQx9Qa")]
    pub key: String,
    pub broadcast_key: BroadcastKeyResponse,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BroadcastKeyListResponse {
    /// Every key of the contest, newest first, revoked ones included.
    pub keys: Vec<BroadcastKeyResponse>,
}
