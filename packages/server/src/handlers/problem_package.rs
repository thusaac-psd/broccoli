//! Import problems from the packages other judges and problem preparation
//! systems export (see [`crate::services::problem_package`]).

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum_typed_multipart::BaseMultipart;
use common::storage::ContentHash;
use tracing::instrument;

use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::extractors::query::AppQuery;
use crate::models::problem::{ProblemResponse, problem_response};
use crate::models::problem_package::{
    ImportPackageRequest, PackageFormatListResponse, PackageFormatQuery, PackagePreview,
    StagePackageRequest,
};
use crate::services::problem_package::{self as packages, ImportChoices};
use crate::state::AppState;
use crate::upload_limits::LARGE_UPLOAD_LIMIT_BYTES;
use broccoli_server_sdk::permissions as perm;

pub fn stage_body_limit() -> usize {
    LARGE_UPLOAD_LIMIT_BYTES
}

fn staged(state: &AppState, auth_user: &AuthUser, package: &str) -> Result<ContentHash, AppError> {
    packages::staged_hash(state, auth_user.user_id, package)
        .ok_or_else(|| AppError::NotFound("No package is staged under this name".into()))
}

#[utoipa::path(
    get,
    path = "/formats",
    tag = "Problem Packages",
    operation_id = "listPackageFormats",
    summary = "List the problem package formats this server reads",
    description = "The package formats the plugins this server serves declare (`[package_formats]`), by plugin id, then format id. Requires `problem:create` permission.",
    responses(
        (status = 200, description = "Formats", body = PackageFormatListResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(auth_user, state))]
pub async fn list_package_formats(
    auth_user: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<PackageFormatListResponse>, AppError> {
    auth_user.require_permission(perm::PROBLEM_CREATE)?;
    let formats = packages::formats(&state)?
        .iter()
        .map(packages::Format::as_ref)
        .collect();
    Ok(Json(PackageFormatListResponse { formats }))
}

#[utoipa::path(
    post,
    path = "/",
    tag = "Problem Packages",
    operation_id = "stagePackage",
    summary = "Stage a problem package and preview its import",
    description = "Stores a package's ZIP archive and reads it as the first format that recognizes it (or `format`): what it holds, how it would import, and notes on what was mapped how, what the problem would lack and what keeps it from importing. A package that no format recognizes is staged too, with a note saying so. Requires `problem:create` permission. Body limit: 1 GB.",
    params(PackageFormatQuery),
    request_body(content_type = "multipart/form-data", content = StagePackageRequest),
    responses(
        (status = 201, description = "Staged", body = PackagePreview),
        (status = 400, description = "Not a ZIP archive, or one past the size limits (VALIDATION_ERROR)", body = ErrorBody),
        (status = 413, description = "Request body over the endpoint's limit (PAYLOAD_TOO_LARGE)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(auth_user, state, data))]
pub async fn stage_package(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppQuery(query): AppQuery<PackageFormatQuery>,
    BaseMultipart { data, .. }: BaseMultipart<StagePackageRequest, AppError>,
) -> Result<impl IntoResponse, AppError> {
    auth_user.require_permission(perm::PROBLEM_CREATE)?;
    let temp = data.file.contents;
    let file = temp
        .reopen()
        .map_err(|e| AppError::Internal(format!("Failed to reopen the upload: {e}")))?;
    let hash = packages::stage(&state, file).await?;
    let package = packages::open_staged(&state, &hash).await?;
    let (_, analysis) = packages::analyze(&state, package, query.format.as_deref()).await?;
    Ok((
        StatusCode::CREATED,
        Json(packages::preview(
            packages::staged_name(&state, auth_user.user_id, &hash),
            &analysis,
        )),
    ))
}

#[utoipa::path(
    get,
    path = "/{package}",
    tag = "Problem Packages",
    operation_id = "previewPackage",
    summary = "Preview a staged package's import",
    description = "Reads a staged package again, as `format` or the first format that recognizes it. Requires `problem:create` permission.",
    params(("package" = String, Path, description = "The staged package, as staging named it"), PackageFormatQuery),
    responses(
        (status = 200, description = "Preview", body = PackagePreview),
        (status = 400, description = "No such format (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "No package staged under this name (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(auth_user, state))]
pub async fn preview_package(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(package): AppPath<String>,
    AppQuery(query): AppQuery<PackageFormatQuery>,
) -> Result<Json<PackagePreview>, AppError> {
    auth_user.require_permission(perm::PROBLEM_CREATE)?;
    let name = package;
    let hash = staged(&state, &auth_user, &name)?;
    let package = packages::open_staged(&state, &hash).await?;
    let (_, analysis) = packages::analyze(&state, package, query.format.as_deref()).await?;
    Ok(Json(packages::preview(name, &analysis)))
}

#[utoipa::path(
    post,
    path = "/{package}/import",
    tag = "Problem Packages",
    operation_id = "importPackage",
    summary = "Import a staged package as a new problem",
    description = "Reads the staged package as the preview did and creates the problem it holds: its statement, limits, test cases, attachments, files compiled with submissions, checker source and plugin settings, each through the same checks as its own route. Requires `problem:create` permission.",
    params(("package" = String, Path, description = "The staged package, as staging named it")),
    request_body = ImportPackageRequest,
    responses(
        (status = 201, description = "Problem created", body = ProblemResponse),
        (status = 400, description = "The package cannot be imported, or a field is invalid (VALIDATION_ERROR); a plugin refuses a setting (INVALID_CONFIG)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "No package staged under this name (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(auth_user, state, payload))]
pub async fn import_package(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(package): AppPath<String>,
    AppJson(payload): AppJson<ImportPackageRequest>,
) -> Result<impl IntoResponse, AppError> {
    auth_user.require_permission(perm::PROBLEM_CREATE)?;
    let hash = staged(&state, &auth_user, &package)?;
    let package = packages::open_staged(&state, &hash).await?;
    let (package, analysis) = packages::analyze(&state, package, payload.format.as_deref()).await?;
    let model = packages::import(
        &state,
        package,
        analysis,
        ImportChoices {
            statement_language: payload.statement_language,
            problem_type: payload.problem_type,
            default_contest_type: payload.default_contest_type,
        },
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(problem_response(&state, model).await?),
    ))
}
