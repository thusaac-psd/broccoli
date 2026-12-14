//! Files attached to a contest as a whole: one PDF with every statement, a
//! rules sheet. Organizers (`contest:manage`) upload and delete them;
//! anyone who may read the contest's problems lists and downloads them,
//! under the same gate as `list_contest_problems`. Staff who may only open
//! the contest (`contest:assist`, visibility rule 11) read neither: an
//! attachment is problem content, such as every statement in one PDF.

use axum::Json;
use axum::extract::{Multipart, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use common::storage::ContentHash;
use sea_orm::sea_query::OnConflict;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set, TransactionTrait};
use tracing::instrument;
use uuid::Uuid;

// visibility-bypass-audited: `upload_contest_attachment` and
// `delete_contest_attachment` require perm::CONTEST_MANAGE (the
// `Authorized<ContestManage>` extractor) and are write-only. The two reads,
// `list_contest_attachments` and `download_contest_attachment`, pass
// `require_contest_attachments_readable` first: the kernel's
// `Resource::Contest` decision under `Action::Download` (which rule 11's
// read-only opening for `contest:assist` does not grant), then the contest's start and the caller's
// own start, the gate `list_contest_problems` applies. A contest attachment
// belongs to the contest alone, so the contest decision is the whole
// decision. Pinned by tests/integration/contest_attachment.rs.
use crate::entity::{contest, contest_attachment};
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::{AuthUser, Authorized, ContestManage};
use crate::extractors::path::AppPath;
use crate::models::attachment::{AttachmentListResponse, AttachmentResponse};
use crate::state::AppState;
use crate::upload_limits::LARGE_UPLOAD_LIMIT_BYTES;
use crate::utils::blob::{
    BlobMetadata, build_blob_response, name_stored, resolve_virtual_path, stream_field_to_store,
    take_required_file,
};
use crate::utils::contest::{find_contest, require_contest_started, require_own_start};
use crate::utils::soft_delete::find_active_child;
use crate::visibility::{Action, Resource, Subject, VisibilityKernel};

pub fn contest_attachment_upload_body_limit() -> usize {
    LARGE_UPLOAD_LIMIT_BYTES
}

/// Whether the caller may read contest `contest_id`'s attachments: the
/// contest's content is reachable for them (`Resource::Contest` under
/// `Action::Download`, which folds in the activation window, `is_public`
/// and enrollment), it has started, and so has their own time.
/// `contest:manage` passes the start checks, so organizers see attachments
/// before the contest begins.
///
/// Listing and downloading share the one decision, so a list never names a
/// file its reader cannot download. It is `Action::Download`, not
/// `Action::Read`: rule 11 lets `contest:assist` read a private contest's
/// overview, but an attachment is problem content, which that rule keeps
/// from it as it keeps the contest's problems.
async fn require_contest_attachments_readable(
    state: &AppState,
    auth_user: &AuthUser,
    contest_id: i32,
) -> Result<(), AppError> {
    let kernel = VisibilityKernel::new(state, Subject::from_auth_user(auth_user));
    if kernel
        .decide(Action::Download, Resource::Contest(contest_id))
        .await?
        .is_denied()
    {
        return Err(AppError::NotFound("Contest not found".into()));
    }
    let contest = find_contest(&state.db, contest_id).await?;
    let now = state.clock.now();
    require_contest_started(auth_user, &contest, now)?;
    require_own_start(&state.db, auth_user, &contest, now).await
}

#[utoipa::path(
    post,
    path = "/",
    tag = "Contest Attachments",
    operation_id = "uploadContestAttachment",
    summary = "Upload an attachment to a contest",
    description = "Uploads a file attached to the contest as a whole, such as one PDF with every \
        statement. The `file` multipart field is required. An optional `path` field sets the \
        virtual path (defaults to the filename). Re-uploading to the same path replaces the \
        previous attachment. Requires `contest:manage` permission.",
    params(("id" = i32, Path, description = "Contest ID")),
    request_body(content_type = "multipart/form-data", description = "File upload with optional path"),
    responses(
        (status = 201, description = "Attachment created", body = AttachmentResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 413, description = "Request body over the endpoint's limit (PAYLOAD_TOO_LARGE)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(_auth, state, multipart), fields(contest_id))]
pub async fn upload_contest_attachment(
    _auth: Authorized<ContestManage>,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    mut multipart: Multipart,
) -> Result<impl IntoResponse, AppError> {
    find_contest(&state.db, contest_id).await?;
    let mut file_result: Option<(ContentHash, i64)> = None;
    let mut file_name: Option<String> = None;
    let mut virtual_path: Option<String> = None;

    while let Some(field) = multipart.next_field().await.map_err(AppError::from)? {
        match field.name() {
            Some("file") => {
                file_name = field.file_name().map(|s| s.to_string());
                file_result = Some(
                    stream_field_to_store(
                        field,
                        &*state.blob_store,
                        state.config.storage.max_blob_size,
                    )
                    .await?,
                );
            }
            Some("path") => {
                let text = field
                    .text()
                    .await
                    .map_err(|e| AppError::Validation(format!("Failed to read path: {e}")))?;
                virtual_path = Some(text);
            }
            _ => {}
        }
    }

    let (hash, size, filename) = take_required_file(file_result, file_name)?;
    let path = resolve_virtual_path(virtual_path.as_deref(), &filename)?;
    let content_type = mime_guess::from_path(&filename)
        .first()
        .map(|m| m.to_string());

    let txn = state.db.begin().await?;
    name_stored(&txn, &*state.blob_store, &hash).await?;

    // Again inside the transaction: the contest may have been deleted while
    // the file streamed in.
    find_contest(&txn, contest_id).await?;

    let model = contest_attachment::ActiveModel {
        id: Set(Uuid::now_v7()),
        contest_id: Set(contest_id),
        path: Set(path.clone()),
        content_hash: Set(hash.to_hex()),
        filename: Set(filename),
        content_type: Set(content_type),
        size: Set(size),
        created_at: Set(state.clock.now()),
    };

    contest_attachment::Entity::insert(model)
        .on_conflict(
            OnConflict::columns([
                contest_attachment::Column::ContestId,
                contest_attachment::Column::Path,
            ])
            .update_columns([
                contest_attachment::Column::ContentHash,
                contest_attachment::Column::Filename,
                contest_attachment::Column::ContentType,
                contest_attachment::Column::Size,
                contest_attachment::Column::CreatedAt,
            ])
            .to_owned(),
        )
        .exec_without_returning(&txn)
        .await?;

    let saved = contest_attachment::Entity::find()
        .filter(contest_attachment::Column::ContestId.eq(contest_id))
        .filter(contest_attachment::Column::Path.eq(&path))
        .one(&txn)
        .await?
        .ok_or_else(|| AppError::Internal("contest_attachment missing after upsert".into()))?;

    txn.commit().await?;

    Ok((StatusCode::CREATED, Json(AttachmentResponse::from(saved))))
}

#[utoipa::path(
    get,
    path = "/",
    tag = "Contest Attachments",
    operation_id = "listContestAttachments",
    summary = "List a contest's attachments",
    description = "Returns the files attached to the contest as a whole, oldest first. Readable \
        by whoever may read the contest's problems: the contest must be visible to the caller and \
        have started (organizers with `contest:manage` see them before the start).",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 200, description = "Attachment list", body = AttachmentListResponse),
        (status = 400, description = "Contest has not started yet (CONTEST_NOT_STARTED)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "The caller's own time has not started (CONTEST_TIME_NOT_STARTED)", body = ErrorBody),
        (status = 404, description = "Contest not found or not accessible (NOT_FOUND)", body = ErrorBody),
        (status = 503, description = "The plugin that decides who may read the contest is disabled (PLUGIN_DISABLED, carries Retry-After) or cannot answer right now (PLUGIN_UNAVAILABLE, carries Retry-After)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(contest_id))]
pub async fn list_contest_attachments(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
) -> Result<Json<AttachmentListResponse>, AppError> {
    require_contest_attachments_readable(&state, &auth_user, contest_id).await?;

    let attachments: Vec<AttachmentResponse> = contest_attachment::Entity::find()
        .filter(contest_attachment::Column::ContestId.eq(contest_id))
        .order_by_asc(contest_attachment::Column::CreatedAt)
        .order_by_asc(contest_attachment::Column::Path)
        .all(&state.db)
        .await?
        .into_iter()
        .map(AttachmentResponse::from)
        .collect();
    let total = attachments.len() as u64;
    Ok(Json(AttachmentListResponse { attachments, total }))
}

#[utoipa::path(
    get,
    path = "/{ref_id}",
    tag = "Contest Attachments",
    operation_id = "downloadContestAttachment",
    summary = "Download a contest attachment",
    description = "Streams the attachment content, under the same rule as \
        `listContestAttachments`. Supports ETag-based caching via If-None-Match.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("ref_id" = String, Path, description = "Attachment reference ID (UUID)"),
    ),
    responses(
        (status = 200, description = "Attachment content"),
        (status = 304, description = "Not Modified (ETag match)"),
        (status = 400, description = "Contest has not started yet (CONTEST_NOT_STARTED), or invalid attachment ID (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "The caller's own time has not started (CONTEST_TIME_NOT_STARTED)", body = ErrorBody),
        (status = 404, description = "Attachment not found or not accessible (NOT_FOUND)", body = ErrorBody),
        (status = 503, description = "The plugin that decides who may read the contest is disabled (PLUGIN_DISABLED, carries Retry-After) or cannot answer right now (PLUGIN_UNAVAILABLE, carries Retry-After)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, headers), fields(contest_id, ref_id))]
pub async fn download_contest_attachment(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, ref_id)): AppPath<(i32, String)>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    // The gate first: an unreachable contest answers 404 before a malformed
    // attachment id can answer 400.
    require_contest_attachments_readable(&state, &auth_user, contest_id).await?;

    let ref_uuid = Uuid::parse_str(&ref_id)
        .map_err(|_| AppError::Validation("Invalid attachment ID".into()))?;
    let model = find_active_child::<contest::Entity, contest_attachment::Entity, _, _>(
        &state.db,
        contest_attachment::Column::ContestId,
        contest_id,
        ref_uuid,
        "Attachment",
    )
    .await?;

    build_blob_response(&BlobMetadata::from(&model), &headers, &*state.blob_store).await
}

#[utoipa::path(
    delete,
    path = "/{ref_id}",
    tag = "Contest Attachments",
    operation_id = "deleteContestAttachment",
    summary = "Delete a contest attachment",
    description = "Removes the attachment from the contest. The underlying blob is preserved \
        for GC. Requires `contest:manage` permission.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("ref_id" = String, Path, description = "Attachment reference ID (UUID)"),
    ),
    responses(
        (status = 204, description = "Attachment deleted"),
        (status = 400, description = "Invalid attachment ID (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Attachment not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(_auth, state), fields(contest_id, ref_id))]
pub async fn delete_contest_attachment(
    _auth: Authorized<ContestManage>,
    State(state): State<AppState>,
    AppPath((contest_id, ref_id)): AppPath<(i32, String)>,
) -> Result<impl IntoResponse, AppError> {
    let ref_uuid = Uuid::parse_str(&ref_id)
        .map_err(|_| AppError::Validation("Invalid attachment ID".into()))?;

    find_active_child::<contest::Entity, contest_attachment::Entity, _, _>(
        &state.db,
        contest_attachment::Column::ContestId,
        contest_id,
        ref_uuid,
        "Attachment",
    )
    .await?;

    contest_attachment::Entity::delete_by_id(ref_uuid)
        .exec(&state.db)
        .await?;

    Ok(StatusCode::NO_CONTENT)
}
