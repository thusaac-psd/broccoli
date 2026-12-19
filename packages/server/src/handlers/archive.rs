//! Contest archives: queue an export of one or more contests, follow it, and
//! download or delete the archive (`crate::archive`). An archive holds every
//! contestant's code and account details, so every route here needs
//! `contest:export`, which only admins hold by default. The download itself
//! is a GET carrying a short-lived ticket instead of a bearer token, so the
//! browser saves the file as it streams.

use axum::body::Body;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, extract::State};
use broccoli_server_sdk::permissions as perm;
use common::storage::ContentHash;
use sea_orm::{DbBackend, FromQueryResult, Statement};
use tokio_util::io::ReaderStream;
use tracing::instrument;

use crate::archive::job::{self, Status};
use crate::archive::ticket;
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::{AuthUser, Authorized, ContestExport};
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::extractors::query::AppQuery;
use crate::models::archive::*;
use crate::models::shared::{PageWindow, validate_bulk_ids};
use crate::state::AppState;
use crate::utils::blob::content_disposition_value;

/// The most contests one archive holds.
pub const MAX_CONTESTS: usize = 50;

#[derive(Debug, FromQueryResult)]
struct Row {
    id: i32,
    includes_activity: bool,
    status: String,
    progress_done: i64,
    progress_total: i64,
    file_name: Option<String>,
    size_bytes: Option<i64>,
    warnings: serde_json::Value,
    error: Option<String>,
    created_at: chrono::DateTime<chrono::Utc>,
    started_at: Option<chrono::DateTime<chrono::Utc>>,
    finished_at: Option<chrono::DateTime<chrono::Utc>>,
    requester_id: Option<i32>,
    requester_username: Option<String>,
    requester_display_name: Option<String>,
    contests: serde_json::Value,
}

/// The archives' columns, their requester and their contests' titles, in
/// the order picked.
const SELECT: &str = "SELECT a.id, a.includes_activity, a.status, a.progress_done, a.progress_total, a.file_name, \
         a.size_bytes, a.warnings, a.error, a.created_at, a.started_at, a.finished_at, \
         u.id AS requester_id, u.username AS requester_username, \
         u.display_name AS requester_display_name, \
         (SELECT coalesce(jsonb_agg(jsonb_build_object('id', e.cid::int, 'title', c.title) \
                                    ORDER BY e.ord), '[]'::jsonb) \
          FROM jsonb_array_elements_text(a.contest_ids) WITH ORDINALITY AS e(cid, ord) \
          LEFT JOIN contest c ON c.id = e.cid::int) AS contests \
     FROM contest_archive a LEFT JOIN \"user\" u ON u.id = a.requested_by";

impl TryFrom<Row> for ArchiveResponse {
    type Error = AppError;

    fn try_from(row: Row) -> Result<Self, AppError> {
        let status = Status::parse(&row.status).map_err(|e| AppError::Internal(e.to_string()))?;
        let contests: Vec<ArchiveContest> = serde_json::from_value(row.contests)
            .map_err(|e| AppError::Internal(format!("archive {}'s contests: {e}", row.id)))?;
        let warnings: Vec<ArchiveWarning> = serde_json::from_value(row.warnings)
            .map_err(|e| AppError::Internal(format!("archive {}'s warnings: {e}", row.id)))?;
        let requested_by = match (
            row.requester_id,
            row.requester_username,
            row.requester_display_name,
        ) {
            (Some(id), Some(username), Some(display_name)) => Some(ArchiveRequester {
                id,
                username,
                display_name,
            }),
            _ => None,
        };
        Ok(Self {
            id: row.id,
            contests,
            requested_by,
            includes_activity: row.includes_activity,
            status: status.into(),
            progress: ArchiveProgress {
                done: row.progress_done,
                total: row.progress_total,
            },
            file_name: row.file_name,
            size_bytes: row.size_bytes,
            warnings,
            error: match row.error.as_deref() {
                None => None,
                Some(code) => Some(ArchiveError::parse(code).ok_or_else(|| {
                    AppError::Internal(format!("archive {} has the unknown error '{code}'", row.id))
                })?),
            },
            created_at: row.created_at,
            started_at: row.started_at,
            finished_at: row.finished_at,
        })
    }
}

async fn find(state: &AppState, id: i32) -> Result<ArchiveResponse, AppError> {
    Row::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!("{SELECT} WHERE a.id = $1"),
        [id.into()],
    ))
    .one(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("Archive {id} not found")))?
    .try_into()
}

#[utoipa::path(
    get,
    path = "",
    tag = "Archives",
    operation_id = "listArchives",
    summary = "List contest archives",
    description = "Every contest archive, newest first, with each export's progress. Requires `contest:export`.",
    params(ListArchivesParams),
    responses(
        (status = 200, description = "Archives", body = ArchiveListResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user))]
pub async fn list_archives(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppQuery(params): AppQuery<ListArchivesParams>,
) -> Result<Json<ArchiveListResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_EXPORT)?;
    let window = PageWindow::new(params.page, params.per_page)?;
    let status = params.status.map(ArchiveStatus::as_str);
    let total: i64 = sea_orm::ConnectionTrait::query_one_raw(
        &state.db,
        Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT count(*) AS n FROM contest_archive a WHERE ($1::text IS NULL OR a.status = $1)",
            [status.into()],
        ),
    )
    .await?
    .map(|row| row.try_get("", "n"))
    .transpose()?
    .unwrap_or(0);
    let rows = Row::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!(
            "{SELECT} WHERE ($3::text IS NULL OR a.status = $3) \
             ORDER BY a.id DESC LIMIT $1 OFFSET $2"
        ),
        [
            (window.limit() as i64).into(),
            (window.offset() as i64).into(),
            status.into(),
        ],
    ))
    .all(&state.db)
    .await?;
    let data = rows
        .into_iter()
        .map(ArchiveResponse::try_from)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Json(ArchiveListResponse {
        data,
        pagination: window.pagination(total.max(0) as u64),
    }))
}

#[utoipa::path(
    post,
    path = "",
    tag = "Archives",
    operation_id = "createArchive",
    summary = "Export contests to an archive",
    description = "Queue an export of the contests to one archive. A server exports it in the background; follow its progress in the list. Requires `contest:export`, and `contest:review_activity` with `include_activity`.",
    request_body = CreateArchiveRequest,
    responses(
        (status = 201, description = "Queued", body = ArchiveResponse),
        (status = 400, description = "No contests, too many, a duplicate, or one that does not exist (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload))]
pub async fn create_archive(
    auth_user: Authorized<ContestExport>,
    State(state): State<AppState>,
    AppJson(payload): AppJson<CreateArchiveRequest>,
) -> Result<(StatusCode, Json<ArchiveResponse>), AppError> {
    validate_bulk_ids(&payload.contest_ids, "contest", MAX_CONTESTS)?;
    if payload.include_activity {
        auth_user.require_permission(perm::CONTEST_REVIEW_ACTIVITY)?;
    }
    let found: i64 = sea_orm::ConnectionTrait::query_one_raw(
        &state.db,
        Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT count(*) AS n FROM contest WHERE id = ANY($1) AND deleted_at IS NULL",
            [payload.contest_ids.clone().into()],
        ),
    )
    .await?
    .map(|row| row.try_get("", "n"))
    .transpose()?
    .unwrap_or(0);
    if found != payload.contest_ids.len() as i64 {
        return Err(AppError::Validation(
            "Every contest must exist and not be deleted".into(),
        ));
    }
    let id = job::enqueue(
        &state.db,
        &payload.contest_ids,
        auth_user.user_id,
        payload.include_activity,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(find(&state, id).await?)))
}

#[utoipa::path(
    delete,
    path = "/{id}",
    tag = "Archives",
    operation_id = "deleteArchive",
    summary = "Delete a contest archive",
    description = "Delete the archive and its file. An export still running stops. Requires `contest:export`.",
    params(("id" = i32, Path, description = "Archive ID")),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "No such archive (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user))]
pub async fn delete_archive(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
) -> Result<StatusCode, AppError> {
    auth_user.require_permission(perm::CONTEST_EXPORT)?;
    if job::delete(&state, id)
        .await
        .map_err(|e| AppError::Internal(format!("{e:#}")))?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(AppError::NotFound(format!("Archive {id} not found")))
    }
}

#[utoipa::path(
    post,
    path = "/{id}/download",
    tag = "Archives",
    operation_id = "createArchiveDownload",
    summary = "Get a download ticket for an archive",
    description = "A ticket that downloads the finished archive from `GET /archives/{id}/file?ticket=…` without credentials, valid for a minute. Requires `contest:export`, and `contest:review_activity` for an archive with sign-in activity, checked against the account as it is now.",
    params(("id" = i32, Path, description = "Archive ID")),
    responses(
        (status = 200, description = "Download ticket", body = ArchiveDownloadResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "No such archive (NOT_FOUND)", body = ErrorBody),
        (status = 409, description = "The export has not finished (CONFLICT)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user))]
pub async fn create_archive_download(
    // A POST: the token is checked against the account as it is now.
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
) -> Result<Json<ArchiveDownloadResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_EXPORT)?;
    let archive = find(&state, id).await?;
    if archive.includes_activity {
        auth_user.require_permission(perm::CONTEST_REVIEW_ACTIVITY)?;
    }
    if archive.status != ArchiveStatus::Done {
        return Err(AppError::Conflict("The archive is not ready".into()));
    }
    let ticket = ticket::issue(
        id,
        auth_user.user_id,
        auth_user.session_id,
        state.clock.now(),
        &state.config.auth.jwt_secret,
    )
    .map_err(|e| AppError::Internal(format!("sign a download ticket: {e}")))?;
    Ok(Json(ArchiveDownloadResponse { ticket }))
}

#[utoipa::path(
    get,
    path = "/{id}/file",
    tag = "Archives",
    operation_id = "downloadArchive",
    summary = "Download an archive",
    description = "The archive's `.zip`, for a ticket from `POST /archives/{id}/download`. The ticket's account must still hold `contest:export`, and `contest:review_activity` for an archive with sign-in activity.",
    params(("id" = i32, Path, description = "Archive ID"), ArchiveFileParams),
    responses(
        (status = 200, description = "The archive", content_type = "application/zip"),
        (status = 401, description = "The ticket is invalid or expired (TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "No such archive, or not finished (NOT_FOUND)", body = ErrorBody),
    ),
)]
#[instrument(skip(state, params))]
pub async fn download_archive(
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
    AppQuery(params): AppQuery<ArchiveFileParams>,
) -> Result<Response, AppError> {
    let holder = ticket::verify(
        &params.ticket,
        id,
        state.clock.now(),
        &state.config.auth.jwt_secret,
    )
    .ok_or(AppError::TokenInvalid)?;
    // The account as it is now: a ticket outlives no logout, credential
    // change or revoked permission, by the same rule as an access token.
    let account = sea_orm::ConnectionTrait::query_one_raw(
        &state.db,
        Statement::from_sql_and_values(
            DbBackend::Postgres,
            // Every permission the archive needs: `contest:export`, and
            // `contest:review_activity` when it holds sign-in activity.
            "SELECT u.credentials_changed_at, NOT EXISTS ( \
                 SELECT 1 FROM unnest(CASE WHEN coalesce(a.includes_activity, false) \
                                      THEN ARRAY[$3, $4] ELSE ARRAY[$3] END) AS needed(p) \
                 WHERE NOT EXISTS ( \
                     SELECT 1 FROM user_role ur JOIN role_permission rp ON rp.role = ur.role \
                     WHERE ur.user_id = u.id AND rp.permission = needed.p)) AS held \
             FROM \"user\" u JOIN auth_session s ON s.user_id = u.id \
             LEFT JOIN contest_archive a ON a.id = $5 \
             WHERE u.id = $1 AND s.id = $2 AND u.deleted_at IS NULL",
            [
                holder.user_id.into(),
                holder.session_id.into(),
                perm::CONTEST_EXPORT.into(),
                perm::CONTEST_REVIEW_ACTIVITY.into(),
                id.into(),
            ],
        ),
    )
    .await?
    .ok_or(AppError::TokenInvalid)?;
    let changed: chrono::DateTime<chrono::Utc> = account.try_get("", "credentials_changed_at")?;
    if holder.issued_at < changed.timestamp() {
        return Err(AppError::TokenInvalid);
    }
    if !account.try_get::<bool>("", "held")? {
        return Err(AppError::PermissionDenied);
    }
    let row = sea_orm::ConnectionTrait::query_one_raw(
        &state.db,
        Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT blob_hash, size_bytes, file_name FROM contest_archive \
             WHERE id = $1 AND status = 'done'",
            [id.into()],
        ),
    )
    .await?
    .ok_or_else(|| AppError::NotFound(format!("Archive {id} not found")))?;
    let hash: String = row.try_get("", "blob_hash")?;
    let size: i64 = row.try_get("", "size_bytes")?;
    let file_name: String = row.try_get("", "file_name")?;
    let reader = state
        .blob_store
        .get_stream(&ContentHash::from_hex(&hash)?)
        .await?;
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/zip")
        .header(header::CONTENT_LENGTH, size.to_string())
        .header(
            header::CONTENT_DISPOSITION,
            content_disposition_value("attachment", &file_name),
        )
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "private, no-store")
        .body(Body::from_stream(ReaderStream::new(reader)))
        .map_err(|e| AppError::Internal(format!("build the download: {e}")))
        .map(IntoResponse::into_response)
}
