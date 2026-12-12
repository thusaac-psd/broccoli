//! Follow an import running in the background (`services::import_job`).

use axum::Json;
use axum::extract::State;
use tracing::instrument;

use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::path::AppPath;
use crate::models::import_job::ImportJobResponse;
use crate::services::import_job;
use crate::state::AppState;

#[utoipa::path(
    get,
    path = "/{id}",
    tag = "Import Jobs",
    operation_id = "getImportJob",
    summary = "Get an import job",
    description = "An import the caller started (a problem package's preview or import, a ZIP of test cases): where it is, its progress, and once it ends its result or the status and error its request would have answered. Poll it until `status` is `done` or `failed`. A job is kept for a day after it ends. Only the user who started it sees it.",
    params(("id" = i32, Path, description = "Import job ID")),
    responses(
        (status = 200, description = "The job", body = ImportJobResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 404, description = "No such job of the caller's (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(auth_user, state))]
pub async fn get_import_job(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
) -> Result<Json<ImportJobResponse>, AppError> {
    Ok(Json(import_job::get(&state, auth_user.user_id, id).await?))
}
