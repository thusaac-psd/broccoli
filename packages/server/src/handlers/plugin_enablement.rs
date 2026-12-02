//! Whether a plugin runs at a problem, a contest, a problem in a contest, or
//! everywhere: each scope's own record, apart from the plugin's configs
//! (`entity::plugin_enablement`).

use axum::{Json, extract::State};
use broccoli_server_sdk::permissions as perm;
use sea_orm::TransactionTrait;
use tracing::instrument;

// visibility-bypass-audited: each scope's routes require the permission its
// config routes require: perm::PLUGIN_MANAGE plugin-wide, perm::PROBLEM_EDIT
// for a problem, perm::CONTEST_MANAGE for a contest or a problem in one
// (pinned by tests/integration/plugin_enablement.rs::
// each_scope_needs_the_permission_its_configs_need). This is operator/setter
// configuration, never contestant-facing content.
use crate::error::AppError;
use crate::extractors::auth::AuthUser;
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::models::plugin_config::{PluginEnablement, SetPluginEnablementRequest};
use crate::services::plugin_config::{ConfigTarget, get_enablement, set_enablement};
use crate::state::AppState;
use crate::utils::contest::{find_contest, find_contest_problem};
use crate::utils::problem::find_problem;

/// A plugin this server has, or the fleet records: what an enablement may
/// name. A plugin with no config at a scope can still run there (its hooks),
/// so only being unknown refuses it.
fn known_plugin(state: &AppState, plugin_id: &str) -> Result<(), AppError> {
    crate::plugin_id::PluginId::parse(plugin_id)
        .map_err(|e| AppError::Validation(e.to_string()))?;
    let installed = state
        .plugins
        .get_registry()
        .read()
        .map_err(|_| AppError::Internal("plugin registry lock poisoned".into()))?
        .contains_key(plugin_id);
    if installed || state.plugin_lifecycle.is_known(plugin_id) {
        Ok(())
    } else {
        Err(AppError::NotFound(format!(
            "Plugin '{plugin_id}' is not installed"
        )))
    }
}

async fn read(
    state: &AppState,
    target: &ConfigTarget,
    plugin_id: String,
) -> Result<Json<PluginEnablement>, AppError> {
    let enabled = get_enablement(&state.db, target, &plugin_id).await?;
    Ok(Json(PluginEnablement { plugin_id, enabled }))
}

async fn write<C: sea_orm::ConnectionTrait + TransactionTrait>(
    db: &C,
    target: &ConfigTarget,
    plugin_id: String,
    enabled: Option<bool>,
) -> Result<Json<PluginEnablement>, AppError> {
    set_enablement(db, target, &plugin_id, enabled).await?;
    Ok(Json(PluginEnablement { plugin_id, enabled }))
}

#[utoipa::path(
    get,
    path = "/",
    tag = "Plugin Config",
    operation_id = "getPluginGlobalEnablement",
    summary = "Whether a plugin runs everywhere no narrower scope decides",
    params(("id" = String, Path, description = "Plugin ID")),
    responses(
        (status = 200, description = "The plugin-wide enablement", body = PluginEnablement),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = crate::error::ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = crate::error::ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = crate::error::ErrorBody),
        (status = 404, description = "The plugin is not installed (NOT_FOUND)", body = crate::error::ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(plugin_id))]
pub async fn get_plugin_global_enablement(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(plugin_id): AppPath<String>,
) -> Result<Json<PluginEnablement>, AppError> {
    auth_user.require_permission(perm::PLUGIN_MANAGE)?;
    known_plugin(&state, &plugin_id)?;
    read(&state, &ConfigTarget::plugin(&plugin_id), plugin_id).await
}

#[utoipa::path(
    put,
    path = "/",
    tag = "Plugin Config",
    operation_id = "setPluginGlobalEnablement",
    summary = "Switch a plugin on or off everywhere no narrower scope decides",
    params(("id" = String, Path, description = "Plugin ID")),
    request_body = SetPluginEnablementRequest,
    responses(
        (status = 200, description = "The plugin-wide enablement as set", body = PluginEnablement),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = crate::error::ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = crate::error::ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = crate::error::ErrorBody),
        (status = 404, description = "The plugin is not installed (NOT_FOUND)", body = crate::error::ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(plugin_id))]
pub async fn set_plugin_global_enablement(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(plugin_id): AppPath<String>,
    AppJson(payload): AppJson<SetPluginEnablementRequest>,
) -> Result<Json<PluginEnablement>, AppError> {
    auth_user.require_permission(perm::PLUGIN_MANAGE)?;
    known_plugin(&state, &plugin_id)?;
    let target = ConfigTarget::plugin(&plugin_id);
    write(&state.db, &target, plugin_id, payload.enabled).await
}

#[utoipa::path(
    get,
    path = "/{plugin_id}",
    tag = "Plugin Config",
    operation_id = "getProblemEnablement",
    summary = "Whether a plugin runs for a problem, by the problem's own record",
    params(
        ("id" = i32, Path, description = "Problem ID"),
        ("plugin_id" = String, Path, description = "Plugin ID"),
    ),
    responses(
        (status = 200, description = "The problem's enablement of the plugin", body = PluginEnablement),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = crate::error::ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = crate::error::ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = crate::error::ErrorBody),
        (status = 404, description = "Problem not found, or the plugin is not installed (NOT_FOUND)", body = crate::error::ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(problem_id, plugin_id))]
pub async fn get_problem_enablement(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((problem_id, plugin_id)): AppPath<(i32, String)>,
) -> Result<Json<PluginEnablement>, AppError> {
    auth_user.require_permission(perm::PROBLEM_EDIT)?;
    known_plugin(&state, &plugin_id)?;
    find_problem(&state.db, problem_id).await?;
    read(&state, &ConfigTarget::problem(problem_id), plugin_id).await
}

#[utoipa::path(
    put,
    path = "/{plugin_id}",
    tag = "Plugin Config",
    operation_id = "setProblemEnablement",
    summary = "Switch a plugin on or off for a problem",
    params(
        ("id" = i32, Path, description = "Problem ID"),
        ("plugin_id" = String, Path, description = "Plugin ID"),
    ),
    request_body = SetPluginEnablementRequest,
    responses(
        (status = 200, description = "The problem's enablement as set", body = PluginEnablement),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = crate::error::ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = crate::error::ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = crate::error::ErrorBody),
        (status = 404, description = "Problem not found, or the plugin is not installed (NOT_FOUND)", body = crate::error::ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(problem_id, plugin_id))]
pub async fn set_problem_enablement(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((problem_id, plugin_id)): AppPath<(i32, String)>,
    AppJson(payload): AppJson<SetPluginEnablementRequest>,
) -> Result<Json<PluginEnablement>, AppError> {
    auth_user.require_permission(perm::PROBLEM_EDIT)?;
    known_plugin(&state, &plugin_id)?;
    let txn = state.db.begin().await?;
    find_problem(&txn, problem_id).await?;
    let target = ConfigTarget::problem(problem_id);
    let set = write(&txn, &target, plugin_id, payload.enabled).await?;
    txn.commit().await?;
    Ok(set)
}

#[utoipa::path(
    get,
    path = "/{plugin_id}",
    tag = "Plugin Config",
    operation_id = "getContestEnablement",
    summary = "Whether a plugin runs for a contest's problems, by the contest's own record",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("plugin_id" = String, Path, description = "Plugin ID"),
    ),
    responses(
        (status = 200, description = "The contest's enablement of the plugin", body = PluginEnablement),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = crate::error::ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = crate::error::ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = crate::error::ErrorBody),
        (status = 404, description = "Contest not found, or the plugin is not installed (NOT_FOUND)", body = crate::error::ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(contest_id, plugin_id))]
pub async fn get_contest_enablement(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, plugin_id)): AppPath<(i32, String)>,
) -> Result<Json<PluginEnablement>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    known_plugin(&state, &plugin_id)?;
    find_contest(&state.db, contest_id).await?;
    read(&state, &ConfigTarget::contest(contest_id), plugin_id).await
}

#[utoipa::path(
    put,
    path = "/{plugin_id}",
    tag = "Plugin Config",
    operation_id = "setContestEnablement",
    summary = "Switch a plugin on or off for a contest's problems",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("plugin_id" = String, Path, description = "Plugin ID"),
    ),
    request_body = SetPluginEnablementRequest,
    responses(
        (status = 200, description = "The contest's enablement as set", body = PluginEnablement),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = crate::error::ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = crate::error::ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = crate::error::ErrorBody),
        (status = 404, description = "Contest not found, or the plugin is not installed (NOT_FOUND)", body = crate::error::ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(contest_id, plugin_id))]
pub async fn set_contest_enablement(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, plugin_id)): AppPath<(i32, String)>,
    AppJson(payload): AppJson<SetPluginEnablementRequest>,
) -> Result<Json<PluginEnablement>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    known_plugin(&state, &plugin_id)?;
    let txn = state.db.begin().await?;
    find_contest(&txn, contest_id).await?;
    let target = ConfigTarget::contest(contest_id);
    let set = write(&txn, &target, plugin_id, payload.enabled).await?;
    txn.commit().await?;
    Ok(set)
}

#[utoipa::path(
    get,
    path = "/{plugin_id}",
    tag = "Plugin Config",
    operation_id = "getContestProblemEnablement",
    summary = "Whether a plugin runs for a problem in a contest, by that pairing's own record",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("problem_id" = i32, Path, description = "Problem ID"),
        ("plugin_id" = String, Path, description = "Plugin ID"),
    ),
    responses(
        (status = 200, description = "The contest problem's enablement of the plugin", body = PluginEnablement),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = crate::error::ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = crate::error::ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = crate::error::ErrorBody),
        (status = 404, description = "Contest problem not found, or the plugin is not installed (NOT_FOUND)", body = crate::error::ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(contest_id, problem_id, plugin_id))]
pub async fn get_contest_problem_enablement(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, problem_id, plugin_id)): AppPath<(i32, i32, String)>,
) -> Result<Json<PluginEnablement>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    known_plugin(&state, &plugin_id)?;
    find_contest_problem(&state.db, contest_id, problem_id).await?;
    let target = ConfigTarget::contest_problem(contest_id, problem_id);
    read(&state, &target, plugin_id).await
}

#[utoipa::path(
    put,
    path = "/{plugin_id}",
    tag = "Plugin Config",
    operation_id = "setContestProblemEnablement",
    summary = "Switch a plugin on or off for a problem in a contest",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("problem_id" = i32, Path, description = "Problem ID"),
        ("plugin_id" = String, Path, description = "Plugin ID"),
    ),
    request_body = SetPluginEnablementRequest,
    responses(
        (status = 200, description = "The contest problem's enablement as set", body = PluginEnablement),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = crate::error::ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = crate::error::ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = crate::error::ErrorBody),
        (status = 404, description = "Contest problem not found, or the plugin is not installed (NOT_FOUND)", body = crate::error::ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(
    skip(state, auth_user, payload),
    fields(contest_id, problem_id, plugin_id)
)]
pub async fn set_contest_problem_enablement(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, problem_id, plugin_id)): AppPath<(i32, i32, String)>,
    AppJson(payload): AppJson<SetPluginEnablementRequest>,
) -> Result<Json<PluginEnablement>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    known_plugin(&state, &plugin_id)?;
    let txn = state.db.begin().await?;
    find_contest_problem(&txn, contest_id, problem_id).await?;
    let target = ConfigTarget::contest_problem(contest_id, problem_id);
    let set = write(&txn, &target, plugin_id, payload.enabled).await?;
    txn.commit().await?;
    Ok(set)
}
