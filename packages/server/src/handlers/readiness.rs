use axum::{Json, extract::State};
use broccoli_api_types::readiness::{ContestReadiness, ProblemReadiness};
use broccoli_server_sdk::permissions as perm;
use tracing::instrument;

use crate::error::AppError;
use crate::extractors::auth::AuthUser;
use crate::extractors::path::AppPath;
use crate::services::readiness::{contest_readiness, problem_readiness};
use crate::state::AppState;
use crate::utils::contest::find_contest;
use crate::utils::problem::find_problem;

#[utoipa::path(
    get,
    path = "/{id}/readiness",
    tag = "Problems",
    operation_id = "getProblemReadiness",
    summary = "What a problem still lacks before it can be judged",
    description = "Lists what keeps the problem from being judged as set up, judged under its default contest type: no test cases, a key no plugin provides, a plugin that provides one disabled or loaded on no live server, a checker that compiles a checker source with no file it compiles, and every config the plugins find something wrong with (as `GET /problems/{id}/config/issues` lists them; those in contests too when the caller may manage contests). `ready` when nothing is listed.",
    params(("id" = i32, Path, description = "Problem ID")),
    responses(
        (status = 200, description = "The problem's readiness", body = ProblemReadiness),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = crate::error::ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = crate::error::ErrorBody),
        (status = 404, description = "Problem not found (NOT_FOUND)", body = crate::error::ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user))]
pub async fn get_problem_readiness(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(problem_id): AppPath<i32>,
) -> Result<Json<ProblemReadiness>, AppError> {
    auth_user.require_permission(perm::PROBLEM_EDIT)?;
    let problem = find_problem(&state.db, problem_id).await?;
    let in_contests = auth_user.has_permission(perm::CONTEST_MANAGE);
    Ok(Json(
        problem_readiness(&state, &problem, in_contests).await?,
    ))
}

#[utoipa::path(
    get,
    path = "/{id}/readiness",
    tag = "Contests",
    operation_id = "getContestReadiness",
    summary = "What a contest and its problems still lack before they can be judged",
    description = "Lists what keeps the contest from being judged as set up: no problems, its contest type unprovided or closed, the configs of the contest and its contest problems the plugins find something wrong with, and each problem's readiness as the contest judges it, in contest order. `ready` when nothing is listed anywhere.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 200, description = "The contest's readiness", body = ContestReadiness),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = crate::error::ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = crate::error::ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = crate::error::ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user))]
pub async fn get_contest_readiness(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
) -> Result<Json<ContestReadiness>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    let contest = find_contest(&state.db, contest_id).await?;
    Ok(Json(contest_readiness(&state, &contest).await?))
}
