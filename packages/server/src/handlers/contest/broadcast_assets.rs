//! A contest's broadcast artwork: backgrounds, the event logo and sponsor
//! logos, which the broadcast's screens draw. Staff (`contest:manage`)
//! upload, list and delete them; staff and the contest's broadcast keys read
//! them, and nobody else does, not even while the contest publishes its
//! results. Each is stored once in blob storage by content hash, under the
//! picture rules team images follow (`utils::image`).
//!
//! The host knows nothing of what draws an asset: whatever uses one checks
//! that before it offers a delete, and draws a missing one as nothing.

use axum::Json;
use axum::body::Body;
use axum::extract::{Multipart, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use broccoli_server_sdk::permissions as perm;
use broccoli_server_sdk::types::BroadcastScope;
use common::storage::ContentHash;
use sea_orm::sea_query::OnConflict;
use sea_orm::{
    ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, Set, TransactionTrait,
};
use serde::Serialize;
use tracing::{instrument, warn};

// visibility-bypass-audited: `upload_broadcast_asset`,
// `list_broadcast_assets` and `delete_broadcast_asset` require
// perm::CONTEST_MANAGE. `get_broadcast_asset` serves an asset only to a
// broadcast key of its contest or a caller holding perm::CONTEST_MANAGE,
// and only a hash the contest's asset table names, never another blob.
// Pinned by tests/integration/broadcast_assets.rs.
use crate::entity::contest_broadcast_asset;
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::{AuthUser, Authorized, ContestManage};
use crate::extractors::path::AppPath;
use crate::services::broadcast_key;
use crate::state::AppState;
use crate::upload_limits::MIB;
use crate::utils::blob::{forget_unreferenced, store_named};
use crate::utils::contest::find_contest;
use crate::utils::image::check_raster;

/// The largest asset: a full-frame background in PNG fits.
pub const BROADCAST_ASSET_MAX_BYTES: usize = 4 * MIB;

/// The widest or tallest asset, in pixels: twice a 1080p frame's width.
pub const BROADCAST_ASSET_MAX_SIDE: u32 = 4096;

/// The most assets one contest keeps.
pub const BROADCAST_ASSETS_MAX: u64 = 200;

/// The longest name an asset keeps, in characters.
pub const BROADCAST_ASSET_NAME_MAX: usize = 200;

/// The upload route's body limit: one asset of the largest size, its name
/// and the multipart framing.
pub fn broadcast_asset_upload_body_limit() -> usize {
    BROADCAST_ASSET_MAX_BYTES + 64 * 1024
}

/// One asset as staff list it.
#[derive(Serialize, utoipa::ToSchema)]
pub struct BroadcastAssetResponse {
    /// The asset's content hash, for `getBroadcastAsset`.
    #[schema(example = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08")]
    pub hash: String,
    pub name: String,
    #[schema(example = "image/png")]
    pub content_type: String,
    pub width: i32,
    pub height: i32,
    /// Its size in bytes.
    pub size: i64,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

/// A contest's assets, newest first.
#[derive(Serialize, utoipa::ToSchema)]
pub struct BroadcastAssetListResponse {
    pub assets: Vec<BroadcastAssetResponse>,
    /// The most assets the contest may keep.
    #[schema(example = 200)]
    pub max: u64,
}

impl From<contest_broadcast_asset::Model> for BroadcastAssetResponse {
    fn from(asset: contest_broadcast_asset::Model) -> Self {
        Self {
            hash: asset.content_hash,
            name: asset.name,
            content_type: asset.content_type,
            width: asset.width,
            height: asset.height,
            size: asset.size,
            created_at: asset.created_at,
        }
    }
}

/// The name an asset keeps: `given`, else the file's name, trimmed, cut to
/// [`BROADCAST_ASSET_NAME_MAX`] characters; "image" when both are blank.
pub fn asset_name(given: Option<&str>, file_name: Option<&str>) -> String {
    let name = [given, file_name]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|name| !name.is_empty())
        .unwrap_or("image");
    name.chars()
        .filter(|c| !c.is_control())
        .take(BROADCAST_ASSET_NAME_MAX)
        .collect()
}

#[utoipa::path(
    post,
    path = "/",
    tag = "Contest Broadcast Assets",
    operation_id = "uploadBroadcastAsset",
    summary = "Upload a picture for the contest's broadcast",
    description = "Stores one picture of the contest's broadcast artwork: a background, the event logo, a sponsor's logo. Multipart fields: `file`, a PNG, JPEG or WebP image of at most 4 MiB and 4096 pixels a side (SVG is refused: export it as PNG), and an optional `name`, else the file's name. The same picture uploaded again keeps one copy and takes the new name. A contest keeps at most 200. Requires `contest:manage` permission.",
    params(("id" = i32, Path, description = "Contest ID")),
    request_body(content_type = "multipart/form-data", description = "The image `file` and an optional `name`"),
    responses(
        (status = 201, description = "Asset stored", body = BroadcastAssetResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
        (status = 413, description = "Request body over the endpoint's limit (PAYLOAD_TOO_LARGE)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(_auth, state, multipart), fields(contest_id))]
pub async fn upload_broadcast_asset(
    _auth: Authorized<ContestManage>,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    mut multipart: Multipart,
) -> Result<impl IntoResponse, AppError> {
    find_contest(&state.db, contest_id).await?;
    let mut given: Option<String> = None;
    let mut file_name: Option<String> = None;
    let mut file: Option<Vec<u8>> = None;
    while let Some(mut field) = multipart.next_field().await.map_err(AppError::from)? {
        match field.name() {
            Some("name") => given = Some(field.text().await.map_err(AppError::from)?),
            Some("file") => {
                file_name = field.file_name().map(str::to_string);
                let mut bytes = Vec::new();
                while let Some(chunk) = field.chunk().await.map_err(AppError::from)? {
                    if bytes.len() + chunk.len() > BROADCAST_ASSET_MAX_BYTES {
                        return Err(AppError::Validation(format!(
                            "A broadcast picture must be at most {} MiB",
                            BROADCAST_ASSET_MAX_BYTES / MIB
                        )));
                    }
                    bytes.extend_from_slice(&chunk);
                }
                file = Some(bytes);
            }
            _ => {}
        }
    }
    let bytes = file.ok_or_else(|| AppError::Validation("'file' is required".into()))?;
    let raster = check_raster(&bytes, BROADCAST_ASSET_MAX_SIDE, "A broadcast picture")?;
    let name = asset_name(given.as_deref(), file_name.as_deref());

    let txn = state.db.begin().await?;
    find_contest(&txn, contest_id).await?;
    // Counted under the contest's lock, so two uploads at the limit cannot
    // both pass.
    crate::utils::advisory_lock::lock_xact(&txn, &format!("broadcast-assets:{contest_id}")).await?;
    let hash = store_named(&txn, &*state.blob_store, &bytes)
        .await?
        .to_hex();
    let held = contest_broadcast_asset::Entity::find()
        .filter(contest_broadcast_asset::Column::ContestId.eq(contest_id))
        .filter(contest_broadcast_asset::Column::ContentHash.ne(hash.clone()))
        .count(&txn)
        .await?;
    if held >= BROADCAST_ASSETS_MAX {
        return Err(AppError::Validation(format!(
            "A contest keeps at most {BROADCAST_ASSETS_MAX} broadcast pictures: delete one first"
        )));
    }
    let row = contest_broadcast_asset::ActiveModel {
        contest_id: Set(contest_id),
        content_hash: Set(hash.clone()),
        name: Set(name),
        content_type: Set(raster.content_type.to_string()),
        width: Set(i32::try_from(raster.width).unwrap_or(i32::MAX)),
        height: Set(i32::try_from(raster.height).unwrap_or(i32::MAX)),
        size: Set(i64::try_from(bytes.len()).unwrap_or(i64::MAX)),
        created_at: Set(state.clock.now()),
    };
    contest_broadcast_asset::Entity::insert(row)
        .on_conflict(
            OnConflict::columns([
                contest_broadcast_asset::Column::ContestId,
                contest_broadcast_asset::Column::ContentHash,
            ])
            .update_column(contest_broadcast_asset::Column::Name)
            .to_owned(),
        )
        .exec(&txn)
        .await?;
    let stored = contest_broadcast_asset::Entity::find_by_id((contest_id, hash))
        .one(&txn)
        .await?
        .ok_or_else(|| AppError::Internal("the stored asset is gone".into()))?;
    txn.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(BroadcastAssetResponse::from(stored)),
    ))
}

#[utoipa::path(
    get,
    path = "/",
    tag = "Contest Broadcast Assets",
    operation_id = "listBroadcastAssets",
    summary = "List the contest's broadcast pictures",
    description = "Every picture of the contest's broadcast artwork, newest first, with the most the contest may keep. Requires `contest:manage` permission.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 200, description = "The contest's assets", body = BroadcastAssetListResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(_auth, state), fields(contest_id))]
pub async fn list_broadcast_assets(
    _auth: Authorized<ContestManage>,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
) -> Result<Json<BroadcastAssetListResponse>, AppError> {
    find_contest(&state.db, contest_id).await?;
    let assets = contest_broadcast_asset::Entity::find()
        .filter(contest_broadcast_asset::Column::ContestId.eq(contest_id))
        .order_by_desc(contest_broadcast_asset::Column::CreatedAt)
        .order_by_asc(contest_broadcast_asset::Column::ContentHash)
        .all(&state.db)
        .await?;
    Ok(Json(BroadcastAssetListResponse {
        assets: assets.into_iter().map(Into::into).collect(),
        max: BROADCAST_ASSETS_MAX,
    }))
}

#[utoipa::path(
    delete,
    path = "/{hash}",
    tag = "Contest Broadcast Assets",
    operation_id = "deleteBroadcastAsset",
    summary = "Delete a broadcast picture",
    description = "Deletes one picture of the contest's broadcast artwork. The host does not know what draws it: a screen that still names it draws nothing in its place. Requires `contest:manage` permission.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("hash" = String, Path, description = "The asset's content hash"),
    ),
    responses(
        (status = 204, description = "Asset deleted"),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "No such asset in this contest (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(_auth, state), fields(contest_id))]
pub async fn delete_broadcast_asset(
    _auth: Authorized<ContestManage>,
    State(state): State<AppState>,
    AppPath((contest_id, hash)): AppPath<(i32, String)>,
) -> Result<StatusCode, AppError> {
    let not_found = || AppError::NotFound("Broadcast picture not found".into());
    let content_hash = ContentHash::from_hex(&hash).map_err(|_| not_found())?;
    let deleted =
        contest_broadcast_asset::Entity::delete_by_id((contest_id, content_hash.to_hex()))
            .exec(&state.db)
            .await?;
    if deleted.rows_affected == 0 {
        return Err(not_found());
    }
    if let Err(e) = forget_unreferenced(&state, &content_hash).await {
        warn!(hash = %hash, error = %format!("{e:#}"), "A deleted broadcast picture's bytes were not deleted");
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/{hash}",
    tag = "Contest Broadcast Assets",
    operation_id = "getBroadcastAsset",
    summary = "Read a broadcast picture",
    description = "Serves one picture of the contest's broadcast artwork to a broadcast key for the contest (the `X-Broadcast-Key` header) or a caller with `contest:manage` permission; never to anyone else, results published or not. A picture never changes under its hash, so it may be cached for good. Any other hash, or a reader who may not see it, answers 404.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("hash" = String, Path, description = "The asset's content hash"),
        ("X-Broadcast-Key" = Option<String>, Header, description = "An overlay or desk broadcast key for this contest"),
    ),
    responses(
        (status = 200, description = "The picture", content_type = "image/*"),
        (status = 304, description = "Not modified"),
        (status = 401, description = "The broadcast key is malformed, unknown or revoked (BROADCAST_KEY_INVALID)", body = ErrorBody),
        (status = 404, description = "No such picture for this reader (NOT_FOUND)", body = ErrorBody),
    ),
)]
#[instrument(skip(state, auth_user, headers), fields(contest_id))]
pub async fn get_broadcast_asset(
    auth_user: Option<AuthUser>,
    State(state): State<AppState>,
    AppPath((contest_id, hash)): AppPath<(i32, String)>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let not_found = || AppError::NotFound("Broadcast picture not found".into());
    let pass = broadcast_key::authenticate(&state.db, &headers, state.clock.now()).await?;
    // A request with a key is the key's, as on every route that reads one.
    // Only the scopes that draw read artwork: the relay serves media and a
    // director proposes shots, and neither shows a picture.
    let readable = match (pass, &auth_user) {
        (Some(pass), _) => {
            pass.contest_id == contest_id
                && match pass.scope {
                    BroadcastScope::Overlay | BroadcastScope::Desk | BroadcastScope::Display => {
                        true
                    }
                    BroadcastScope::Relay | BroadcastScope::Director => false,
                }
        }
        (None, Some(user)) => user.has_permission(perm::CONTEST_MANAGE),
        (None, None) => false,
    };
    if !readable {
        return Err(not_found());
    }
    let content_hash = ContentHash::from_hex(&hash).map_err(|_| not_found())?;
    let hex = content_hash.to_hex();
    let asset = contest_broadcast_asset::Entity::find_by_id((contest_id, hex.clone()))
        .one(&state.db)
        .await?
        .ok_or_else(not_found)?;

    let etag = format!("\"{hex}\"");
    if headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v == etag || v == "*")
    {
        return Ok(StatusCode::NOT_MODIFIED.into_response());
    }
    let bytes = state.blob_store.get(&content_hash).await?;
    Response::builder()
        .header(header::CONTENT_TYPE, asset.content_type)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::ETAG, etag)
        // The hash names these bytes for good.
        .header(
            header::CACHE_CONTROL,
            "private, max-age=31536000, immutable",
        )
        .body(Body::from(bytes))
        .map_err(|e| AppError::Internal(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_asset_is_named_by_staff_else_by_its_file() {
        assert_eq!(
            asset_name(Some(" Gold sponsor "), Some("a.png")),
            "Gold sponsor"
        );
        assert_eq!(asset_name(Some("  "), Some("logo@2x.png")), "logo@2x.png");
        assert_eq!(asset_name(None, None), "image");
        assert_eq!(asset_name(Some("a\u{0}b\nc"), None), "abc");
        assert_eq!(
            asset_name(Some(&"长".repeat(300)), None).chars().count(),
            BROADCAST_ASSET_NAME_MAX
        );
    }
}
