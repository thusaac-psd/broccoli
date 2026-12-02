use broccoli_server_sdk::types::host_io::{ConfigGetInput, ConfigSetInput};
use common::db::DatabaseConnection;
use extism::{Function, UserData, Val, ValType};
use plugin_core::registry::RegistryRef;
use std::sync::Arc;

use super::context::ManagerRef;
use crate::error::AppError;
use crate::plugin_lifecycle::PluginLifecycle;
use crate::registry::TypeProviders;
use crate::services::config_issues::ConfigChecker;
use crate::services::plugin_config::{
    ConfigTarget, Reads, RowSettings, SchemaSource, config_result, write_config,
};
use crate::services::plugin_config_cache::PluginConfigCache;
use plugin_core::config_schema;

type ConfigGetUserData = (String, DatabaseConnection, RegistryRef, PluginConfigCache);
type ConfigSetUserData = (
    String,
    DatabaseConnection,
    ManagerRef,
    TypeProviders,
    PluginConfigCache,
    Arc<PluginLifecycle>,
);

const VALID_SCOPES: &[&str] = &["problem", "contest_problem", "contest", "plugin"];

fn validate_raw_namespace(namespace: &str) -> Result<(), extism::Error> {
    if namespace.is_empty() || namespace.len() > 128 {
        return Err(extism::Error::msg("namespace must be 1-128 characters"));
    }
    if !namespace
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(extism::Error::msg(
            "namespace must contain only alphanumeric, hyphen, or underscore characters",
        ));
    }
    Ok(())
}

fn validate_config_input(scope: &str, ref_id: &str, namespace: &str) -> Result<(), extism::Error> {
    if !VALID_SCOPES.contains(&scope) {
        return Err(extism::Error::msg(format!(
            "Invalid scope '{}': must be one of {}",
            scope,
            VALID_SCOPES.join(", ")
        )));
    }
    if ref_id.is_empty() {
        return Err(extism::Error::msg("ref_id must not be empty"));
    }
    if namespace.is_empty() || namespace.len() > 256 {
        return Err(extism::Error::msg("namespace must be 1-256 characters"));
    }
    if !namespace
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ':')
    {
        return Err(extism::Error::msg(
            "namespace must contain only alphanumeric, hyphen, underscore, or colon characters",
        ));
    }
    Ok(())
}

pub fn resolve_namespace(scope: &str, plugin_id: &str, namespace: &str) -> String {
    if scope == "plugin" {
        namespace.to_string()
    } else {
        format!("{}:{}", plugin_id, namespace)
    }
}

pub fn strip_namespace_prefix(composite: &str) -> &str {
    composite
        .split_once(':')
        .map(|(_, raw)| raw)
        .unwrap_or(composite)
}

pub fn extract_plugin_id(composite: &str) -> &str {
    composite
        .split_once(':')
        .map(|(prefix, _)| prefix)
        .unwrap_or(composite)
}

pub fn create_config_get_function(
    plugin_id: String,
    db: DatabaseConnection,
    registry: RegistryRef,
    cache: PluginConfigCache,
) -> Function {
    super::host_function(
        "config_get",
        [ValType::I64],
        [ValType::I64],
        super::host_data((plugin_id, db, registry, cache)),
        super::Waits::Blocks,
        config_get_fn,
    )
}

pub fn create_config_set_function(
    plugin_id: String,
    db: DatabaseConnection,
    manager: ManagerRef,
    types: TypeProviders,
    cache: PluginConfigCache,
    lifecycle: Arc<PluginLifecycle>,
) -> Function {
    super::host_function(
        "config_set",
        [ValType::I64],
        [],
        super::host_data((plugin_id, db, manager, types, cache, lifecycle)),
        super::Waits::Blocks,
        config_set_fn,
    )
}

fn config_get_fn(
    plugin: &mut extism::CurrentPlugin,
    inputs: &[Val],
    outputs: &mut [Val],
    user_data: UserData<Arc<ConfigGetUserData>>,
) -> Result<(), extism::Error> {
    let input: ConfigGetInput = super::read_json(plugin, inputs, "config_get input")?;
    let call = super::HostCall::enter(&user_data, "config_get")?;
    let (plugin_id, db, registry, cache) = &*call;

    let raw_namespace = input.namespace.clone();

    let ref_id = if input.scope == "plugin" {
        plugin_id.clone()
    } else {
        input.ref_id
    };

    validate_raw_namespace(&raw_namespace)?;
    let namespace = resolve_namespace(&input.scope, plugin_id, &raw_namespace);
    validate_config_input(&input.scope, &ref_id, &namespace)?;

    let read = tokio::runtime::Handle::current()
        .block_on(async {
            cache
                .get(db, &input.scope, &ref_id, plugin_id, &namespace)
                .await
        })
        .map_err(super::host_db::failed)?;

    // The plugin reads its config with every default its schema declares
    // filled in, so it never needs defaults of its own.
    let registry = registry
        .get()
        .ok_or_else(|| extism::Error::msg("the plugin manager has shut down"))?;
    let ns = registry.read().ok().and_then(|reg| {
        reg.get(plugin_id)
            .and_then(|entry| entry.manifest.config.get(&raw_namespace))
            .cloned()
    });
    let output = config_result(ns.as_ref(), read.row.as_deref(), read.enabled);

    super::write_json(plugin, outputs, &output, "config_get output")
}

fn config_set_fn(
    plugin: &mut extism::CurrentPlugin,
    inputs: &[Val],
    _outputs: &mut [Val],
    user_data: UserData<Arc<ConfigSetUserData>>,
) -> Result<(), extism::Error> {
    let input: ConfigSetInput = super::read_json(plugin, inputs, "config_set input")?;
    let call = super::HostCall::enter(&user_data, "config_set")?;
    let (plugin_id, db, manager, types, cache, lifecycle) = &*call;

    let ref_id = if input.scope == "plugin" {
        plugin_id.clone()
    } else {
        input.ref_id
    };

    validate_raw_namespace(&input.namespace)?;
    let namespace = resolve_namespace(&input.scope, plugin_id, &input.namespace);
    validate_config_input(&input.scope, &ref_id, &namespace)?;
    let target = ConfigTarget::of_row(&input.scope, &ref_id).ok_or_else(|| {
        extism::Error::msg(format!(
            "config_set refused: '{ref_id}' names no {} config target",
            input.scope
        ))
    })?;
    let manager = manager.get().map_err(|e| e.context("config_set"))?;
    // A plugin's write is checked like an admin's, its validate function
    // running as a call nested under this one, and rechecks the config
    // issues it reaches.
    tokio::runtime::Handle::current()
        .block_on(async {
            // A plugin's own write is refused on a replica behind its
            // published version, as an admin's is.
            let (_, change) = write_config(
                db,
                manager.as_ref(),
                SchemaSource::serving(manager.get_registry(), lifecycle),
                Reads::InCall,
                &target,
                plugin_id,
                &input.namespace,
                input.config,
                RowSettings::KEPT,
            )
            .await?;
            // The plugin may read its write back before the change
            // notification.
            cache.forget(&input.scope, &ref_id, &namespace);
            let checker = ConfigChecker {
                plugins: manager.as_ref(),
                types: types.clone(),
            };
            change.recheck(db, &checker, Reads::InCall).await;
            Ok::<_, AppError>(())
        })
        .map_err(|e| {
            super::host_db::failed_service(e, |refused| {
                let why = match refused {
                    AppError::InvalidConfig(fields) => config_schema::describe(&fields),
                    AppError::ConfigNamespaceNotFound(why) => why,
                    other => format!("{other:?}"),
                };
                extism::Error::msg(format!("config_set refused: {why}"))
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_namespace_plugin_scope_returns_raw() {
        assert_eq!(
            resolve_namespace("plugin", "my-plugin", "settings"),
            "settings"
        );
    }

    #[test]
    fn resolve_namespace_non_plugin_scope_prefixes() {
        assert_eq!(
            resolve_namespace("contest", "gamma", "gamma"),
            "gamma:gamma"
        );
        assert_eq!(resolve_namespace("problem", "beta", "task"), "beta:task");
        assert_eq!(
            resolve_namespace("contest_problem", "delta", "limits"),
            "delta:limits"
        );
    }

    #[test]
    fn strip_namespace_prefix_with_colon() {
        assert_eq!(strip_namespace_prefix("gamma:gamma"), "gamma");
        assert_eq!(strip_namespace_prefix("beta:task"), "task");
    }

    #[test]
    fn extract_plugin_id_with_colon() {
        assert_eq!(extract_plugin_id("gamma:gamma"), "gamma");
        assert_eq!(extract_plugin_id("beta:task"), "beta");
    }
}
