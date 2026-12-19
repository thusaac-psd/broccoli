//! A team's pictures: its school's logo and its photo, for boards, team
//! cards and the broadcast. Each is stored once in blob storage, by content
//! hash, and named by the participant rows that use it, so the teams of one
//! school share their logo.

use axum::body::Body;
use axum::extract::{Multipart, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use broccoli_server_sdk::permissions as perm;
use common::storage::ContentHash;
use sea_orm::prelude::Expr;
use sea_orm::*;
use tracing::{instrument, warn};

// visibility-bypass-audited: `set_team_images` and `clear_team_image`
// require perm::CONTEST_MANAGE. `get_team_image` serves a picture only to a
// reader of its contest's board: a broadcast key for the contest, anyone
// while the contest publishes its results (as `spectate_contest`), or a
// signed-in user the kernel lets read the contest
// (`Resource::Contest`). It serves only hashes a participant of that
// contest names, never another blob. Pinned by
// `tests/integration/team_images.rs`.
use crate::entity::{contest_user, user};
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::path::AppPath;
use crate::models::contest::{ContestParticipantResponse, SetTeamImagesResponse, TeamImageKind};
use crate::services::broadcast_key;
use crate::state::AppState;
use crate::upload_limits::MIB;
use crate::utils::blob::{forget_unreferenced, store_named};
use crate::utils::contest::{find_contest, publishes_results};
use crate::utils::image::{check_raster, image_type};
use crate::visibility::{Action, Resource, Subject, VisibilityKernel};

use super::participants::{actors_of, participant_response};

/// The largest picture a team may have. Overlays load every team's pictures
/// when they open, so a roster of 200 teams stays a few dozen megabytes;
/// the roster scales a picture down before it uploads it.
pub const TEAM_IMAGE_MAX_BYTES: usize = MIB;

/// The most participants one upload names: a whole roster.
const TEAM_IMAGE_USERS_MAX: usize = crate::models::contest::SEAT_PLAN_MAX;

/// The most bytes one `user_id` field takes in a multipart body: its
/// boundary line, its `Content-Disposition` header and a number. Browsers
/// and HTTP clients write about 120.
const USER_ID_FIELD_MAX_BYTES: usize = 192;

/// The upload route's body limit: one picture of the largest size beside
/// the most `user_id` fields, so every request the route accepts fits.
pub fn team_image_upload_body_limit() -> usize {
    TEAM_IMAGE_MAX_BYTES + TEAM_IMAGE_USERS_MAX * USER_ID_FIELD_MAX_BYTES + 64 * 1024
}

/// The widest or tallest picture a team may have, in pixels. Every overlay
/// decodes every team's pictures, so a small file that declares a huge
/// image is refused like a large one.
pub const TEAM_IMAGE_MAX_SIDE: u32 = 4096;

fn kind_column(kind: TeamImageKind) -> contest_user::Column {
    match kind {
        TeamImageKind::Logo => contest_user::Column::LogoHash,
        TeamImageKind::Photo => contest_user::Column::PhotoHash,
    }
}

fn kind_of(model: &contest_user::Model, kind: TeamImageKind) -> Option<&String> {
    match kind {
        TeamImageKind::Logo => model.logo_hash.as_ref(),
        TeamImageKind::Photo => model.photo_hash.as_ref(),
    }
}

/// Deletes each of `hashes` no record names any more. A failure leaves a
/// blob behind and is logged: the picture change it follows stands.
async fn forget_replaced(state: &AppState, hashes: impl IntoIterator<Item = String>) {
    let mut hashes: Vec<String> = hashes.into_iter().collect();
    hashes.sort();
    hashes.dedup();
    for hex in hashes {
        let Ok(hash) = ContentHash::from_hex(&hex) else {
            continue;
        };
        if let Err(e) = forget_unreferenced(state, &hash).await {
            warn!(hash = %hex, error = %format!("{e:#}"), "A replaced team picture was not deleted");
        }
    }
}

#[utoipa::path(
    post,
    path = "/images",
    tag = "Contest Participants",
    operation_id = "setTeamImages",
    summary = "Give participants a logo or photo",
    description = "Stores one picture and gives it to every enrolled participant the request names: a school's logo to all of its teams at once, or one team's photo. Multipart fields: `kind` (`logo` or `photo`), one `user_id` field per participant (up to 10,000), and `file`, a PNG, JPEG or WebP image of at most 1 MiB. The picture replaces the one each participant had. User ids that are not enrolled are reported in `not_enrolled` and change nothing. Requires `contest:manage` permission.",
    params(("id" = i32, Path, description = "Contest ID")),
    request_body(content_type = "multipart/form-data", description = "`kind`, `user_id` fields and the image `file`"),
    responses(
        (status = 200, description = "Picture set", body = SetTeamImagesResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
        (status = 413, description = "Request body over the endpoint's limit (PAYLOAD_TOO_LARGE)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, multipart), fields(contest_id))]
pub async fn set_team_images(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    mut multipart: Multipart,
) -> Result<axum::Json<SetTeamImagesResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    find_contest(&state.db, contest_id).await?;

    let mut kind: Option<TeamImageKind> = None;
    let mut user_ids: Vec<i32> = Vec::new();
    let mut file: Option<Vec<u8>> = None;
    while let Some(mut field) = multipart.next_field().await.map_err(AppError::from)? {
        match field.name() {
            Some("kind") => {
                let text = field.text().await.map_err(AppError::from)?;
                kind = Some(match text.trim() {
                    "logo" => TeamImageKind::Logo,
                    "photo" => TeamImageKind::Photo,
                    _ => {
                        return Err(AppError::Validation(
                            "'kind' must be 'logo' or 'photo'".into(),
                        ));
                    }
                });
            }
            Some("user_id") => {
                let text = field.text().await.map_err(AppError::from)?;
                let id = text.trim().parse::<i32>().map_err(|_| {
                    AppError::Validation(format!("'user_id' must be a number, not {text:?}"))
                })?;
                if user_ids.len() == TEAM_IMAGE_USERS_MAX {
                    return Err(AppError::Validation(format!(
                        "At most {TEAM_IMAGE_USERS_MAX} 'user_id' fields"
                    )));
                }
                user_ids.push(id);
            }
            Some("file") => {
                let mut bytes = Vec::new();
                while let Some(chunk) = field.chunk().await.map_err(AppError::from)? {
                    if bytes.len() + chunk.len() > TEAM_IMAGE_MAX_BYTES {
                        return Err(AppError::Validation(format!(
                            "A team picture must be at most {} MiB",
                            TEAM_IMAGE_MAX_BYTES / MIB
                        )));
                    }
                    bytes.extend_from_slice(&chunk);
                }
                file = Some(bytes);
            }
            _ => {}
        }
    }
    let kind = kind.ok_or_else(|| AppError::Validation("'kind' is required".into()))?;
    if user_ids.is_empty() {
        return Err(AppError::Validation(
            "At least one 'user_id' is required".into(),
        ));
    }
    let bytes = file.ok_or_else(|| AppError::Validation("'file' is required".into()))?;
    check_raster(&bytes, TEAM_IMAGE_MAX_SIDE, "A team picture")?;

    let txn = state.db.begin().await?;
    find_contest(&txn, contest_id).await?;
    let hash = store_named(&txn, &*state.blob_store, &bytes)
        .await?
        .to_hex();
    let rows = contest_user::Entity::find()
        .filter(contest_user::Column::ContestId.eq(contest_id))
        .filter(contest_user::Column::UserId.is_in(user_ids.clone()))
        .lock_exclusive()
        .all(&txn)
        .await?;
    let enrolled: std::collections::HashSet<i32> = rows.iter().map(|r| r.user_id).collect();
    let replaced: Vec<String> = rows
        .iter()
        .filter_map(|r| kind_of(r, kind))
        .filter(|old| **old != hash)
        .cloned()
        .collect();
    contest_user::Entity::update_many()
        .col_expr(kind_column(kind), Expr::value(hash.clone()))
        .filter(contest_user::Column::ContestId.eq(contest_id))
        .filter(contest_user::Column::UserId.is_in(enrolled.iter().copied()))
        .exec(&txn)
        .await?;
    txn.commit().await?;
    forget_replaced(&state, replaced).await;

    let mut not_enrolled = Vec::new();
    for id in user_ids {
        if !enrolled.contains(&id) && !not_enrolled.contains(&id) {
            not_enrolled.push(id);
        }
    }
    Ok(axum::Json(SetTeamImagesResponse {
        hash,
        updated: enrolled.len(),
        not_enrolled,
    }))
}

#[utoipa::path(
    delete,
    path = "/{user_id}/images/{kind}",
    tag = "Contest Participants",
    operation_id = "clearTeamImage",
    summary = "Remove a participant's logo or photo",
    description = "Removes an enrolled participant's logo or photo; the other teams of its school keep theirs. Requires `contest:manage` permission.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("user_id" = i32, Path, description = "User ID"),
        ("kind" = inline(TeamImageKind), Path, description = "Which picture"),
    ),
    responses(
        (status = 200, description = "Picture removed", body = ContestParticipantResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Participant not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(contest_id, user_id))]
pub async fn clear_team_image(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, user_id, kind)): AppPath<(i32, i32, TeamImageKind)>,
) -> Result<axum::Json<ContestParticipantResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    find_contest(&state.db, contest_id).await?;
    let (cu, usr) = contest_user::Entity::find_by_id((contest_id, user_id))
        .find_also_related(user::Entity)
        .one(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Participant not found".into()))?;
    let old = kind_of(&cu, kind).cloned();
    let mut active: contest_user::ActiveModel = cu.into();
    match kind {
        TeamImageKind::Logo => active.logo_hash = Set(None),
        TeamImageKind::Photo => active.photo_hash = Set(None),
    }
    let cu = active.update(&state.db).await?;
    forget_replaced(&state, old).await;
    let actors = actors_of(&state.db, [&cu]).await?;
    Ok(axum::Json(participant_response(
        cu,
        usr.as_ref(),
        None,
        &actors,
    )))
}

/// Whether the request may read `contest`'s board: a broadcast key for it,
/// anyone while it is active and publishes its results, or a signed-in user
/// who can read it. A request with a key is the key's, as on every route
/// that reads one: what an overlay shows never depends on who previews it.
/// `publishes` is whether the contest publishes its results now
/// (`publishes_results`).
pub(super) async fn reads_board(
    state: &AppState,
    contest_id: i32,
    publishes: bool,
    auth_user: Option<&AuthUser>,
    headers: &HeaderMap,
) -> Result<bool, AppError> {
    let now = state.clock.now();
    let pass = broadcast_key::authenticate(&state.db, headers, now).await?;
    Ok(match (pass, auth_user) {
        (Some(pass), _) => pass.contest_id == contest_id || publishes,
        (None, _) if publishes => true,
        (None, Some(user)) => !VisibilityKernel::new(state, Subject::from_auth_user(user))
            .decide(Action::Read, Resource::Contest(contest_id))
            .await?
            .is_denied(),
        (None, None) => false,
    })
}

#[utoipa::path(
    get,
    path = "/{id}/team-images/{hash}",
    tag = "Contest Participants",
    operation_id = "getTeamImage",
    summary = "Read a team's logo or photo",
    description = "Serves a picture a participant of the contest has (`logo_hash` or `photo_hash`), to whoever may read the contest's board: a broadcast key for the contest (the `X-Broadcast-Key` header), anyone while the contest is active and publishes its results, or a signed-in user who can read the contest. A picture never changes under its hash, so it may be cached for good. Any other hash, or a reader who may not see it, answers 404.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("hash" = String, Path, description = "The picture's content hash"),
        ("X-Broadcast-Key" = Option<String>, Header, description = "A broadcast key for this contest"),
    ),
    responses(
        (status = 200, description = "The picture", content_type = "image/*"),
        (status = 304, description = "Not modified"),
        (status = 401, description = "The broadcast key is malformed, unknown or revoked (BROADCAST_KEY_INVALID)", body = ErrorBody),
        (status = 404, description = "No such picture for this reader (NOT_FOUND)", body = ErrorBody),
    ),
)]
#[instrument(skip(state, auth_user, headers), fields(contest_id))]
pub async fn get_team_image(
    auth_user: Option<AuthUser>,
    State(state): State<AppState>,
    AppPath((contest_id, hash)): AppPath<(i32, String)>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let not_found = || AppError::NotFound("Team picture not found".into());
    let contest = find_contest(&state.db, contest_id).await?;
    let publishes = publishes_results(&contest, state.clock.now());
    if !reads_board(&state, contest_id, publishes, auth_user.as_ref(), &headers).await? {
        return Err(not_found());
    }
    let Ok(content_hash) = ContentHash::from_hex(&hash) else {
        return Err(not_found());
    };
    let hex = content_hash.to_hex();
    let named = contest_user::Entity::find()
        .filter(contest_user::Column::ContestId.eq(contest_id))
        .filter(
            Condition::any()
                .add(contest_user::Column::LogoHash.eq(hex.clone()))
                .add(contest_user::Column::PhotoHash.eq(hex.clone())),
        )
        .count(&state.db)
        .await?
        > 0;
    if !named {
        return Err(not_found());
    }

    let etag = format!("\"{hex}\"");
    if headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v == etag || v == "*")
    {
        return Ok(StatusCode::NOT_MODIFIED.into_response());
    }
    let bytes = state.blob_store.get(&content_hash).await?;
    let content_type = image_type(&bytes).ok_or_else(not_found)?;
    Response::builder()
        .header(header::CONTENT_TYPE, content_type)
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
