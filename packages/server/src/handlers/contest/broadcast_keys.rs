//! Broadcast keys: organizers make, list and revoke the keys a contest's
//! broadcast overlays and MC screen read its spectator view with, and a
//! director sends its proposals with (`services::broadcast_key`).

use std::collections::HashMap;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use sea_orm::*;
use tracing::instrument;

// visibility-bypass-audited: `create_broadcast_key`, `list_broadcast_keys`
// and `revoke_broadcast_key` require perm::CONTEST_MANAGE (the
// `Authorized<ContestManage>` extractor) before anything else, and read or
// write only the broadcast keys of the contest in their path. Pinned by
// `a_contestant_cannot_make_list_or_revoke_broadcast_keys`
// (tests/integration/broadcast_key.rs).
use crate::entity::{broadcast_key, user};
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::{Authorized, ContestManage};
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::models::broadcast_key::*;
use crate::services::broadcast_key::new_secret;
use crate::state::AppState;
use crate::utils::contest::find_contest;

/// The longest label a key takes.
const LABEL_MAX_CHARS: usize = 100;

/// Usernames of `ids`, by id.
async fn usernames<C: ConnectionTrait>(
    db: &C,
    ids: impl IntoIterator<Item = i32>,
) -> Result<HashMap<i32, String>, AppError> {
    Ok(user::Entity::find()
        .filter(user::Column::Id.is_in(ids))
        .all(db)
        .await?
        .into_iter()
        .map(|u| (u.id, u.username))
        .collect())
}

fn respond(key: broadcast_key::Model, names: &HashMap<i32, String>) -> BroadcastKeyResponse {
    let created_by = key.created_by.and_then(|id| names.get(&id).cloned());
    BroadcastKeyResponse::new(key, created_by)
}

#[utoipa::path(
    post,
    path = "",
    tag = "Broadcast Keys",
    operation_id = "createBroadcastKey",
    summary = "Make a broadcast key",
    description = "Makes a key for the contest's broadcast: overlays and the presenters' screens send it as the `X-Broadcast-Key` header and read what a spectator reads (`spectateContest` and the contest's plugin routes declared with `access = \"spectator\"`), whether or not the contest publishes its results; a program holding one also sends to the contest's plugin routes declared with `access = \"broadcast\"` that take its scope, which nothing else reaches. On those routes a request that carries a key is the key's: a signed-in user's token beside it is ignored, so a preview shows what goes on air. Every other route ignores the header. Its `scope` says who holds it: `overlay` (the default) for the on-air sources, `desk` for the people presenting the broadcast, `relay` for the machine that serves the broadcast's media, `display` for a screen in public view, such as a projector in the hall or a contestant's own machine, which a route treats as anyone in the room, `director` for a program that proposes what goes on air. All read the same results; a plugin route is told the scope (`contest.broadcast`), so it may show a desk key notes for the presenters that an overlay key, whose address sits in every on-air source, never reads, take a relay key for what only that machine does, and take a director key's proposals. The key does not expire; revoke it with `revokeBroadcastKey`. The key itself is in this response only: only its hash is kept. Requires `contest:manage`.",
    params(("id" = i32, Path, description = "Contest ID")),
    request_body = CreateBroadcastKeyRequest,
    responses(
        (status = 201, description = "The key, shown this once", body = CreatedBroadcastKeyResponse),
        (status = 400, description = "Label missing or too long (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(auth, state, payload), fields(contest_id))]
pub async fn create_broadcast_key(
    auth: Authorized<ContestManage>,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppJson(payload): AppJson<CreateBroadcastKeyRequest>,
) -> Result<(StatusCode, Json<CreatedBroadcastKeyResponse>), AppError> {
    let label = payload.label.trim().to_string();
    if label.is_empty() {
        return Err(AppError::Validation("A broadcast key needs a label".into()));
    }
    if label.chars().count() > LABEL_MAX_CHARS {
        return Err(AppError::Validation(format!(
            "A broadcast key's label is at most {LABEL_MAX_CHARS} characters"
        )));
    }
    find_contest(&state.db, contest_id).await?;
    let secret = new_secret();
    let key = broadcast_key::ActiveModel {
        contest_id: Set(contest_id),
        label: Set(label),
        secret_hash: Set(secret.hash),
        hint: Set(secret.hint),
        scope: Set(payload.scope),
        created_by: Set(Some(auth.user_id)),
        created_at: Set(state.clock.now()),
        ..Default::default()
    }
    .insert(&state.db)
    .await?;
    tracing::info!(
        contest_id,
        key_id = key.id,
        scope = %key.scope,
        by = auth.user_id,
        "broadcast key made"
    );
    let names = HashMap::from([(auth.user_id, auth.username.clone())]);
    Ok((
        StatusCode::CREATED,
        Json(CreatedBroadcastKeyResponse {
            key: secret.secret,
            broadcast_key: respond(key, &names),
        }),
    ))
}

#[utoipa::path(
    get,
    path = "",
    tag = "Broadcast Keys",
    operation_id = "listBroadcastKeys",
    summary = "List a contest's broadcast keys",
    description = "Every broadcast key of the contest, newest first, revoked ones included, with when each was last used. The keys themselves are never listed. Requires `contest:manage`.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 200, description = "The contest's keys", body = BroadcastKeyListResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(_auth, state), fields(contest_id))]
pub async fn list_broadcast_keys(
    _auth: Authorized<ContestManage>,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
) -> Result<Json<BroadcastKeyListResponse>, AppError> {
    find_contest(&state.db, contest_id).await?;
    let keys = broadcast_key::Entity::find()
        .filter(broadcast_key::Column::ContestId.eq(contest_id))
        .order_by_desc(broadcast_key::Column::Id)
        .all(&state.db)
        .await?;
    let names = usernames(&state.db, keys.iter().filter_map(|k| k.created_by)).await?;
    Ok(Json(BroadcastKeyListResponse {
        keys: keys.into_iter().map(|k| respond(k, &names)).collect(),
    }))
}

#[utoipa::path(
    post,
    path = "/{key_id}/revoke",
    tag = "Broadcast Keys",
    operation_id = "revokeBroadcastKey",
    summary = "Revoke a broadcast key",
    description = "Revokes the key: its next request, on any server, answers 401 `BROADCAST_KEY_INVALID`. A key already revoked is left as it is. Requires `contest:manage`.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("key_id" = i32, Path, description = "Broadcast key ID"),
    ),
    responses(
        (status = 200, description = "The key, revoked", body = BroadcastKeyResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest or key not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(auth, state), fields(contest_id, key_id))]
pub async fn revoke_broadcast_key(
    auth: Authorized<ContestManage>,
    State(state): State<AppState>,
    AppPath((contest_id, key_id)): AppPath<(i32, i32)>,
) -> Result<Json<BroadcastKeyResponse>, AppError> {
    find_contest(&state.db, contest_id).await?;
    let not_found = || AppError::NotFound("Broadcast key not found".into());
    let key = broadcast_key::Entity::find_by_id(key_id)
        .filter(broadcast_key::Column::ContestId.eq(contest_id))
        .one(&state.db)
        .await?
        .ok_or_else(not_found)?;
    let key = if key.revoked_at.is_some() {
        key
    } else {
        let mut active: broadcast_key::ActiveModel = key.into();
        active.revoked_at = Set(Some(state.clock.now()));
        let key = active.update(&state.db).await?;
        tracing::info!(
            contest_id,
            key_id,
            by = auth.user_id,
            "broadcast key revoked"
        );
        key
    };
    let names = usernames(&state.db, key.created_by).await?;
    Ok(Json(respond(key, &names)))
}
