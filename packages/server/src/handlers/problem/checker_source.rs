use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use broccoli_server_sdk::permissions as perm;
use tracing::instrument;

use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::{AuthUser, Authorized, ProblemEdit};
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::models::problem::*;
use crate::providers::Provided;
use crate::services::config_issues::ConfigChecker;
use crate::services::plugin_config::{
    ConfigTarget, Reads, RowSettings, SchemaSource, delete_config, get_config, write_config,
};
use crate::state::AppState;
use crate::utils::problem::find_problem;

#[utoipa::path(
    put,
    path = "/",
    tag = "Checker Source",
    operation_id = "uploadCheckerSource",
    summary = "Upload checker source files",
    description = "Sets the checker source files for a problem. Replaces any existing checker source. Requires `problem:edit` permission. Body limit: 32 MiB.",
    params(("id" = i32, Path, description = "Problem ID")),
    request_body = UploadCheckerSourceRequest,
    responses(
        (status = 200, description = "Checker source updated", body = CheckerSourceResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR): the files break the checker source namespace's schema, or its plugin's validate function refuses them; `details.fields` lists each broken field", body = ErrorBody),
        (status = 413, description = "Request body over the endpoint's limit (PAYLOAD_TOO_LARGE)", body = ErrorBody),
        (status = 401, description = "Unauthorized", body = ErrorBody),
        (status = 403, description = "Forbidden", body = ErrorBody),
        (status = 404, description = "Problem not found", body = ErrorBody),
        (status = 409, description = "The plugin providing the problem's checker format declares no checker source (CHECKER_SOURCE_UNSUPPORTED)", body = ErrorBody),
        (status = 503, description = "This server does not serve the plugin providing the problem's checker format (PLUGIN_DISABLED, PLUGIN_NOT_LOADED, PLUGIN_NOT_LOADED_HERE, PLUGIN_OUTDATED_HERE), `details.plugin_id` naming it, or that plugin cannot answer right now (PLUGIN_UNAVAILABLE)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(_auth, state, payload), fields(id))]
pub async fn upload_checker_source(
    _auth: Authorized<ProblemEdit>,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
    AppJson(payload): AppJson<UploadCheckerSourceRequest>,
) -> Result<Json<CheckerSourceResponse>, AppError> {
    let files = parse_checker_source(payload)?;
    let owner = CheckerSourceOwner::of_problem(&state, id)
        .await?
        .ok_or(AppError::CheckerSourceUnsupported(id))?;

    let (_, change) = write_config(
        &state.db,
        state.plugins.as_ref(),
        SchemaSource::of(&state),
        Reads::Committed,
        &ConfigTarget::problem(id),
        &owner.plugin_id,
        &owner.namespace,
        serde_json::json!({ "files": files }),
        RowSettings::KEPT,
    )
    .await?;
    change
        .recheck(&state.db, &ConfigChecker::of(&state), Reads::Committed)
        .await;

    Ok(Json(CheckerSourceResponse { files: Some(files) }))
}

/// Where a problem's checker source lives: the config namespace that the
/// fleet-wide provider of the problem's checker format declares
/// `checker_source` in its manifest. The host knows the record only through
/// that declaration, as the fleet recorded it, so every server finds the same
/// owner whether or not it loads the plugin.
struct CheckerSourceOwner {
    plugin_id: String,
    namespace: String,
}

impl CheckerSourceOwner {
    /// The owner for problem `id`, or `None` when its checker format's
    /// provider declares no checker source. A provider this server does not
    /// serve answers why (`SchemaSource::served_here`), naming the plugin.
    /// 404 for a missing problem.
    async fn of_problem(state: &AppState, id: i32) -> Result<Option<Self>, AppError> {
        use crate::providers::FleetProvider;
        let problem = find_problem(&state.db, id).await?;
        let lifecycle = &state.plugin_lifecycle;
        let format = &problem.checker_format;
        let plugin_id = match lifecycle.provider(Provided::CheckerFormat, format) {
            FleetProvider::Plugin(plugin_id) => Some(plugin_id),
            FleetProvider::Closed => lifecycle.disabled_provider(Provided::CheckerFormat, format),
            FleetProvider::Unknown => state
                .registries
                .checker_stage_registry
                .read()
                .await
                .get(format)
                .map(|handlers| handlers.plugin_id.clone()),
        };
        let Some(plugin_id) = plugin_id else {
            return Ok(None);
        };
        let recorded = lifecycle.governs(&plugin_id).map(|governs| {
            governs
                .config_namespaces
                .into_iter()
                .find(|ns| ns.checker_source)
                .map(|ns| ns.namespace)
        });
        let namespace = match recorded {
            Some(namespace) => namespace,
            None => {
                let registry = state
                    .plugins
                    .get_registry()
                    .read()
                    .map_err(|_| AppError::Internal("plugin registry lock poisoned".into()))?;
                registry.get(&plugin_id).and_then(|entry| {
                    entry
                        .manifest
                        .config
                        .iter()
                        .find(|(_, ns)| ns.checker_source)
                        .map(|(namespace, _)| namespace.clone())
                })
            }
        };
        let Some(namespace) = namespace else {
            return Ok(None);
        };
        SchemaSource::of(state).served_here(&plugin_id)?;
        Ok(Some(Self {
            plugin_id,
            namespace,
        }))
    }
}

/// The files of a stored checker source config (`{ "files": [...] }`), the
/// shape every `checker_source` namespace must declare to load
/// (`plugin_core::manifest::CHECKER_SOURCE_FIELDS`, pinned to this struct by
/// `the_stored_checker_source_reads_the_fields_a_namespace_must_declare`).
#[derive(serde::Deserialize)]
struct StoredCheckerSource {
    files: Vec<CheckerSourceFile>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stored_checker_source_reads_the_fields_a_namespace_must_declare() {
        let (files, filename, content) = plugin_core::manifest::CHECKER_SOURCE_FIELDS;
        let stored =
            serde_json::json!({ files: [{ filename: "checker.cpp", content: "int main(){}" }] });
        let read: StoredCheckerSource = serde_json::from_value(stored).unwrap();
        assert_eq!(read.files[0].filename, "checker.cpp");
        assert_eq!(read.files[0].content, "int main(){}");
    }
}

#[utoipa::path(
    get,
    path = "/",
    tag = "Checker Source",
    operation_id = "getCheckerSource",
    summary = "Get checker source files",
    description = "Returns the checker source files for a problem. Requires `problem:edit` permission.",
    params(("id" = i32, Path, description = "Problem ID")),
    responses(
        (status = 200, description = "Checker source files", body = CheckerSourceResponse),
        (status = 401, description = "Unauthorized", body = ErrorBody),
        (status = 403, description = "Forbidden", body = ErrorBody),
        (status = 404, description = "Problem not found", body = ErrorBody),
        (status = 503, description = "This server does not serve the plugin providing the problem's checker format (PLUGIN_DISABLED, PLUGIN_NOT_LOADED, PLUGIN_NOT_LOADED_HERE, PLUGIN_OUTDATED_HERE); `details.plugin_id` names it", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(id))]
pub async fn get_checker_source(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
) -> Result<Json<CheckerSourceResponse>, AppError> {
    auth_user.require_permission(perm::PROBLEM_EDIT)?;

    let Some(owner) = CheckerSourceOwner::of_problem(&state, id).await? else {
        return Ok(Json(CheckerSourceResponse { files: None }));
    };
    let files = match get_config(
        &state.db,
        SchemaSource::of(&state),
        &ConfigTarget::problem(id),
        &owner.plugin_id,
        &owner.namespace,
    )
    .await
    {
        Ok(resp) => {
            let stored =
                serde_json::from_value::<StoredCheckerSource>(resp.0.config).map_err(|e| {
                    AppError::Internal(format!("Problem {id}'s checker source does not parse: {e}"))
                })?;
            Some(stored.files)
        }
        Err(AppError::NotFound(_)) => None,
        Err(e) => return Err(e),
    };

    Ok(Json(CheckerSourceResponse { files }))
}

#[utoipa::path(
    delete,
    path = "/",
    tag = "Checker Source",
    operation_id = "deleteCheckerSource",
    summary = "Clear checker source files",
    description = "Removes the checker source files from a problem. Requires `problem:edit` permission.",
    params(("id" = i32, Path, description = "Problem ID")),
    responses(
        (status = 204, description = "Checker source cleared"),
        (status = 401, description = "Unauthorized", body = ErrorBody),
        (status = 403, description = "Forbidden", body = ErrorBody),
        (status = 404, description = "Problem not found", body = ErrorBody),
        (status = 503, description = "This server does not serve the plugin providing the problem's checker format (PLUGIN_DISABLED, PLUGIN_NOT_LOADED, PLUGIN_NOT_LOADED_HERE, PLUGIN_OUTDATED_HERE); `details.plugin_id` names it", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(id))]
pub async fn delete_checker_source(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
) -> Result<StatusCode, AppError> {
    auth_user.require_permission(perm::PROBLEM_EDIT)?;

    // Idempotent: nothing stored, or no checker source for this problem's
    // checker format, is a no-op.
    let Some(owner) = CheckerSourceOwner::of_problem(&state, id).await? else {
        return Ok(StatusCode::NO_CONTENT);
    };
    match delete_config(
        &state.db,
        SchemaSource::of(&state),
        &ConfigTarget::problem(id),
        &owner.plugin_id,
        &owner.namespace,
    )
    .await
    {
        Ok(change) => {
            change
                .recheck(&state.db, &ConfigChecker::of(&state), Reads::Committed)
                .await
        }
        Err(AppError::NotFound(_)) => {}
        Err(e) => return Err(e),
    }

    Ok(StatusCode::NO_CONTENT)
}

/// The checker-source PUT body is JSON that `AppJson` buffers ENTIRELY in memory
/// before `parse_checker_source` runs, which caps the useful payload at 20
/// files x 1 MiB (~20 MiB). Reusing the 1 GiB STREAMED-upload limit here let a
/// setter OOM the server with a handful of ~1 GiB JSON bodies (full-buffer before
/// reject), a ~50x amplification the streaming upload paths avoid. Size it to the
/// real max payload plus generous JSON/escaping overhead.
const CHECKER_SOURCE_BODY_LIMIT_BYTES: usize = 32 * 1024 * 1024;

pub fn checker_source_body_limit() -> usize {
    CHECKER_SOURCE_BODY_LIMIT_BYTES
}
