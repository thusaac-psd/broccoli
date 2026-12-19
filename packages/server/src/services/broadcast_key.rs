//! Broadcast keys: revocable credentials for one contest's spectator view,
//! for the broadcast's overlays and the MC's screen. A key reads, except on
//! a plugin route declared `access = "broadcast"`, which only a key reaches.
//!
//! A key rides the `X-Broadcast-Key` header, never `Authorization`, so it is
//! never mistaken for a sign-in and never forwarded to a plugin. On plugin
//! routes, `spectateContest` and `getTeamImage`, the routes that read it, a
//! request that carries one is the key's, not a user's: its bearer token, if
//! any, is ignored, so an organizer previewing an overlay sees exactly what
//! goes on air. Every other route ignores the header. The key reads its
//! contest's spectator routes, `spectateContest` and its teams' pictures
//! whether or not the contest publishes its results, and nothing else. It
//! does not expire; an organizer revokes it, and a revoked key is refused on
//! its next request.

use axum::http::HeaderMap;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use broccoli_server_sdk::types::BroadcastScope;
use chrono::{DateTime, Duration, Utc};
use sea_orm::prelude::Expr;
use sea_orm::*;
use sha2::{Digest, Sha256};

use crate::entity::broadcast_key;
use crate::error::AppError;

/// The header a broadcast key rides.
pub const HEADER: &str = "x-broadcast-key";

/// Every key starts with this, so one pasted in the wrong place is
/// recognisable.
const PREFIX: &str = "bk_";

/// How stale `last_used_at` may get before a request writes it again: the
/// list shows when a key was last used to the minute, without a write per
/// request.
const LAST_USED_GRANULARITY: Duration = Duration::seconds(60);

/// A request's valid broadcast key: which key, and the contest it reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BroadcastPass {
    pub key_id: i32,
    pub contest_id: i32,
    pub scope: BroadcastScope,
}

/// A new key's secret, shown once, and what is stored of it.
pub struct NewSecret {
    pub secret: String,
    pub hash: String,
    pub hint: String,
}

/// A fresh key: `bk_` and 32 random bytes in base64url.
pub fn new_secret() -> NewSecret {
    use rand::Rng;
    let bytes: [u8; 32] = rand::rng().random();
    let secret = format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes));
    let hint = secret[secret.len() - 4..].to_string();
    NewSecret {
        hash: hash(&secret),
        secret,
        hint,
    }
}

/// What is stored of `secret`: its SHA-256, hex. A key carries 256 random
/// bits, so a plain hash is as strong as a slow one and costs one lookup.
pub fn hash(secret: &str) -> String {
    hex::encode(Sha256::digest(secret.as_bytes()))
}

/// The request's broadcast key, checked: `None` when it carries none, the
/// key's pass when it is valid, and 401 `BROADCAST_KEY_INVALID` when it is
/// malformed, unknown or revoked.
pub async fn authenticate<C: ConnectionTrait>(
    db: &C,
    headers: &HeaderMap,
    now: DateTime<Utc>,
) -> Result<Option<BroadcastPass>, AppError> {
    let Some(value) = headers.get(HEADER) else {
        return Ok(None);
    };
    let secret = value
        .to_str()
        .ok()
        .map(str::trim)
        .filter(|s| s.starts_with(PREFIX))
        .ok_or(AppError::BroadcastKeyInvalid)?;
    let key = broadcast_key::Entity::find()
        .filter(broadcast_key::Column::SecretHash.eq(hash(secret)))
        .filter(broadcast_key::Column::RevokedAt.is_null())
        .one(db)
        .await?
        .ok_or(AppError::BroadcastKeyInvalid)?;
    if key
        .last_used_at
        .is_none_or(|at| now - at >= LAST_USED_GRANULARITY)
    {
        broadcast_key::Entity::update_many()
            .col_expr(broadcast_key::Column::LastUsedAt, Expr::value(now))
            .filter(broadcast_key::Column::Id.eq(key.id))
            .exec(db)
            .await?;
    }
    Ok(Some(BroadcastPass {
        key_id: key.id,
        contest_id: key.contest_id,
        scope: key.scope,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_key_is_prefixed_random_and_stored_only_as_its_hash() {
        let a = new_secret();
        let b = new_secret();
        assert!(a.secret.starts_with("bk_"));
        // 32 bytes of base64url without padding.
        assert_eq!(a.secret.len(), 3 + 43);
        assert_ne!(a.secret, b.secret);
        assert_eq!(a.hash, hash(&a.secret));
        assert_eq!(a.hash.len(), 64);
        assert!(!a.hash.contains(&a.secret));
        assert_eq!(a.hint, &a.secret[a.secret.len() - 4..]);
    }
}
