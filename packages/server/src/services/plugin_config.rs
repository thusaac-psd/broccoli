use axum::Json;
use sea_orm::sea_query::{LockType, OnConflict};
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
    Set, TransactionSession, TransactionTrait,
};

use broccoli_server_sdk::types::{
    ConfigResult, ConfigSource, ConfigValidateInput, ConfigValidateOutput, ConfigViolation,
    EffectiveConfig, resolve_cascade,
};
use plugin_core::config_schema::{self, FieldError, FieldErrorKind};
pub(crate) use plugin_core::manifest::ConfigScope;
use plugin_core::manifest::{
    ConfigNamespace, PluginManifest, SecretRef, SecretRefusal, StoredSecrets, keep_withheld,
};
use plugin_core::registry::PluginRegistry;
use plugin_core::traits::PluginManager;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use common::db::{DatabaseConnection, DatabaseTransaction};

use crate::entity::{contest, contest_problem, plugin_config, plugin_enablement, problem};
use crate::error::AppError;
use crate::host_funcs::config::{extract_plugin_id, resolve_namespace, strip_namespace_prefix};
use crate::host_funcs::sql::ReadThrough;
use crate::models::plugin_config::{
    CascadeLevelsView, ConfigCascadeView, PluginConfigResponse, config_key,
};
use crate::services::config_issues::{
    ConfigChecker, Recheck, problems_checked_by, recheck_problems,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConfigTarget {
    scope: ConfigScope,
    ref_id: String,
    contest_id: Option<i32>,
    problem_id: Option<i32>,
}

impl ConfigTarget {
    pub(crate) fn plugin(plugin_id: &str) -> Self {
        Self {
            scope: ConfigScope::Plugin,
            ref_id: config_key::plugin(plugin_id),
            contest_id: None,
            problem_id: None,
        }
    }

    pub(crate) fn problem(problem_id: i32) -> Self {
        Self {
            scope: ConfigScope::Problem,
            ref_id: config_key::problem(problem_id),
            contest_id: None,
            problem_id: Some(problem_id),
        }
    }

    pub(crate) fn contest_problem(contest_id: i32, problem_id: i32) -> Self {
        Self {
            scope: ConfigScope::ContestProblem,
            ref_id: config_key::contest_problem(contest_id, problem_id),
            contest_id: Some(contest_id),
            problem_id: Some(problem_id),
        }
    }

    pub(crate) fn contest(contest_id: i32) -> Self {
        Self {
            scope: ConfigScope::Contest,
            ref_id: config_key::contest(contest_id),
            contest_id: Some(contest_id),
            problem_id: None,
        }
    }

    /// The target of a stored row, `None` for a scope or reference the host
    /// never writes.
    pub(crate) fn of_row(scope: &str, ref_id: &str) -> Option<Self> {
        let id = |raw: &str| raw.parse::<i32>().ok();
        match ConfigScope::parse(scope)? {
            ConfigScope::Plugin => Some(Self::plugin(ref_id)),
            ConfigScope::Problem => Some(Self::problem(id(ref_id)?)),
            ConfigScope::Contest => Some(Self::contest(id(ref_id)?)),
            ConfigScope::ContestProblem => {
                let (contest, problem) = ref_id.split_once(':')?;
                Some(Self::contest_problem(id(contest)?, id(problem)?))
            }
        }
    }

    pub(crate) fn scope(&self) -> ConfigScope {
        self.scope
    }

    pub(crate) fn ref_id(&self) -> &str {
        &self.ref_id
    }

    /// The problem the config belongs to, at the `problem` and
    /// `contest_problem` scopes.
    pub(crate) fn problem_id(&self) -> Option<i32> {
        self.problem_id
    }

    /// The key a config of `plugin_id`'s `namespace` is stored under here.
    pub(crate) fn stored_namespace(&self, plugin_id: &str, namespace: &str) -> String {
        if self.scope == ConfigScope::Plugin {
            namespace.to_string()
        } else {
            resolve_namespace(self.scope.as_str(), plugin_id, namespace)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ConfigTargetPattern {
    scope: ConfigScope,
    ref_id_pattern: String,
}

impl ConfigTargetPattern {
    fn contest_problem_by_problem(problem_id: i32) -> Self {
        Self {
            scope: ConfigScope::ContestProblem,
            ref_id_pattern: config_key::contest_problem_by_problem_like(problem_id),
        }
    }

    fn contest_problem_by_contest(contest_id: i32) -> Self {
        Self {
            scope: ConfigScope::ContestProblem,
            ref_id_pattern: config_key::contest_problem_by_contest_like(contest_id),
        }
    }

    fn scope(&self) -> ConfigScope {
        self.scope
    }

    fn ref_id_pattern(&self) -> &str {
        &self.ref_id_pattern
    }
}

/// The namespace `plugin_id` declares as `namespace`, as this replica knows
/// its manifest.
pub(crate) fn declared(
    registry: &PluginRegistry,
    plugin_id: &str,
    namespace: &str,
) -> Option<ConfigNamespace> {
    registry
        .read()
        .ok()?
        .get(plugin_id)?
        .manifest
        .config
        .get(namespace)
        .cloned()
}

/// Whether `plugin_id`'s switch at a scope decides anything it does: it
/// declares resource-scoped hooks, which run only where a scope switches it
/// on. A plugin without any (a checker, a language, an evaluator) runs
/// wherever a problem uses it whatever its switch says; switching it off
/// at a scope only drops that scope's overrides. A plugin this replica does
/// not know counts as switched, the cautious reading.
pub(crate) fn has_resource_hooks(registry: &PluginRegistry, plugin_id: &str) -> bool {
    let Ok(registry) = registry.read() else {
        return true;
    };
    registry.get(plugin_id).is_none_or(|entry| {
        entry.manifest.server.as_ref().is_some_and(|server| {
            server
                .hooks
                .iter()
                .any(|hook| hook.scope == plugin_core::hook::HookScope::Resource)
        })
    })
}

/// What a problem judges with that only the plugin providing it reads: its
/// problem type and its checker format.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ProblemUses<'a> {
    pub(crate) problem_type: &'a str,
    pub(crate) checker_format: &'a str,
}

/// Whether nothing a plugin does reaches a problem judged with `uses`, so its
/// settings there are never read: it provides problem types or checker
/// formats and nothing a problem of any type uses (no language, no contest
/// type, no resource-scoped hook), and it is the fleet-wide provider
/// (`provider`) of neither the problem's type nor its checker format. An
/// interactive evaluator's settings on a batch problem are so. A plugin no
/// replica has recorded (`governs` is `None`) is never unused, the cautious
/// reading.
pub(crate) fn unused_by_problem(
    plugin_id: &str,
    governs: Option<&crate::plugin_lifecycle::Governs>,
    uses: ProblemUses<'_>,
    provider: impl Fn(crate::providers::Provided, &str) -> crate::providers::FleetProvider,
) -> bool {
    use crate::providers::{FleetProvider, Provided};
    let Some(governs) = governs else {
        return false;
    };
    let provides = &governs.provides;
    let per_problem = !provides.problem_types.is_empty() || !provides.checker_formats.is_empty();
    let reaches_any_problem = !provides.languages.is_empty()
        || !provides.contest_types.is_empty()
        || governs
            .hooks
            .iter()
            .any(|hook| hook.scope == plugin_core::hook::HookScope::Resource);
    if !per_problem || reaches_any_problem {
        return false;
    }
    let serves = |kind: Provided, key: &str| {
        provides.provides(kind, key)
            && match provider(kind, key) {
                FleetProvider::Plugin(id) => id == plugin_id,
                FleetProvider::Closed | FleetProvider::Unknown => true,
            }
    };
    !serves(Provided::ProblemType, uses.problem_type)
        && !serves(Provided::CheckerFormat, uses.checker_format)
}

/// Why this replica serves none of a plugin's configs
/// ([`SchemaSource::served_here`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NotServed {
    /// It is not loaded here: disabled, loaded on no live server, served by
    /// another, or loading (`PluginLifecycle::outage`).
    Outage(broccoli_api_types::visibility::PluginOutage),
    /// It is loaded here at a version that is not the one the fleet
    /// published, which may not mark the published one's secrets.
    Outdated(String),
}

impl From<NotServed> for AppError {
    fn from(not_served: NotServed) -> Self {
        match not_served {
            NotServed::Outage(outage) => outage.into(),
            NotServed::Outdated(plugin_id) => AppError::PluginOutdatedHere(plugin_id),
        }
    }
}

impl NotServed {
    /// The code a config route answers with (`apiError.<CODE>` names the
    /// plugin in the client's language).
    pub(crate) fn code(&self) -> broccoli_api_types::error::HostCode {
        use broccoli_api_types::error::HostCode;
        use broccoli_api_types::visibility::PluginOutage;
        match self {
            NotServed::Outage(PluginOutage::Disabled { .. }) => HostCode::PluginDisabled,
            NotServed::Outage(PluginOutage::NotLoaded { .. }) => HostCode::PluginNotLoaded,
            NotServed::Outage(PluginOutage::ServedUnready { .. }) => HostCode::PluginServedUnready,
            NotServed::Outage(PluginOutage::NotLoadedHere { .. }) => HostCode::PluginNotLoadedHere,
            NotServed::Outage(PluginOutage::Unavailable) => HostCode::PluginUnavailable,
            NotServed::Outdated(_) => HostCode::PluginOutdatedHere,
        }
    }
}

/// The schemas a read shows configs by and a write stores them by: this
/// replica's registry, trusted for a plugin only while this replica serves
/// it ([`SchemaSource::served_here`]). Every config route reads, writes and
/// deletes through it, so none acts on a plugin's configs by a schema this
/// replica lacks, or one that may not mark the published version's
/// secrets.
#[derive(Clone, Copy)]
pub(crate) struct SchemaSource<'a> {
    registry: &'a PluginRegistry,
    lifecycle: &'a crate::plugin_lifecycle::PluginLifecycle,
}

impl<'a> SchemaSource<'a> {
    /// Whether `plugin_id`'s settings at a problem judged with `uses` are
    /// never read ([`unused_by_problem`]), by what the fleet recorded of it.
    pub(crate) fn unused_by_problem(&self, plugin_id: &str, uses: ProblemUses<'_>) -> bool {
        unused_by_problem(
            plugin_id,
            self.lifecycle.governs(plugin_id).as_ref(),
            uses,
            |kind, key| self.lifecycle.provider(kind, key),
        )
    }

    /// The schemas a request on this server reads and writes by.
    pub(crate) fn of(state: &'a crate::state::AppState) -> Self {
        Self::serving(state.plugins.get_registry(), &state.plugin_lifecycle)
    }

    /// The schemas of `registry`, trusted for the plugins `lifecycle` says
    /// this replica serves.
    pub(crate) fn serving(
        registry: &'a PluginRegistry,
        lifecycle: &'a crate::plugin_lifecycle::PluginLifecycle,
    ) -> Self {
        Self {
            registry,
            lifecycle,
        }
    }

    /// What every config route answers by for `plugin_id`: the lifecycle's
    /// one decision of how this replica serves it
    /// (`PluginLifecycle::served_here`), so a config is read and written only
    /// where the plugin runs at the version the fleet published. A plugin no
    /// server knows is left to the namespace checks, which find no such
    /// namespace.
    pub(crate) fn served_here(&self, plugin_id: &str) -> Result<(), NotServed> {
        use crate::plugin_lifecycle::ServedHere;
        if !self.lifecycle.is_known(plugin_id) {
            return Ok(());
        }
        match self.lifecycle.served_here(plugin_id) {
            ServedHere::Published => Ok(()),
            ServedHere::Outdated => Err(NotServed::Outdated(plugin_id.to_string())),
            ServedHere::Out(outage) => Err(NotServed::Outage(outage)),
        }
    }

    /// Each config namespace a plugin this replica does not serve declares
    /// at `scope`, as the fleet recorded it at the plugin's last publish
    /// (`Governs::config_namespaces`), with why it is not served: a
    /// resource's lists name these, withheld, though this replica has no
    /// schema for them and nothing may be stored.
    pub(crate) fn declared_unserved(&self, scope: ConfigScope) -> Vec<(String, String, NotServed)> {
        let mut declared = Vec::new();
        for (plugin_id, governs) in self.lifecycle.recorded_governs() {
            let Err(not_served) = self.served_here(&plugin_id) else {
                continue;
            };
            for ns in governs.config_namespaces {
                if ns.scopes.iter().any(|s| s == scope.as_str()) {
                    declared.push((plugin_id.clone(), ns.namespace, not_served.clone()));
                }
            }
        }
        declared
    }

    /// The namespace a read may show `plugin_id`'s configs of `namespace`
    /// by; `None` when no schema for it is known here, or this replica does
    /// not serve the plugin ([`Self::served_here`]).
    pub(crate) fn namespace(&self, plugin_id: &str, namespace: &str) -> Option<ConfigNamespace> {
        self.served_here(plugin_id).ok()?;
        declared(self.registry, plugin_id, namespace)
    }
}

/// The refs a stored row's `secret_refs` holds. The host writes the column,
/// so a value that does not parse is a broken row, an error: read as no refs,
/// it would show the row's secrets as unset and let a write drop them.
pub(crate) fn secret_refs(stored: &serde_json::Value) -> Result<Vec<SecretRef>, sea_orm::DbErr> {
    serde_json::from_value(stored.clone())
        .map_err(|e| sea_orm::DbErr::Json(format!("stored secret_refs do not parse: {e}")))
}

/// Gives every secret the stored configs of the plugins this replica has
/// loaded hold a ref, by their schemas ([`ConfigNamespace::ref_every_secret`]):
/// those of `only`, or of every loaded plugin. A set secret always has a
/// ref, so a read shows one that a save sends back to keep it; a value
/// stored before refs were kept, or before its field was secret, gets its
/// ref when the plugin that says it is secret loads. Each row is read and
/// written under its lock, so replicas loading at once mint one ref each.
pub(crate) async fn ref_stored_secrets(
    db: &DatabaseConnection,
    registry: &PluginRegistry,
    only: Option<&[&str]>,
) {
    let namespaces: Vec<(String, String, ConfigNamespace)> = match registry.read() {
        Ok(registry) => registry
            .iter()
            .filter(|(id, entry)| {
                entry.status == plugin_core::registry::PluginStatus::Loaded
                    && only.is_none_or(|only| only.contains(&id.as_str()))
            })
            .flat_map(|(id, entry)| {
                entry
                    .manifest
                    .config
                    .iter()
                    .filter(|(_, ns)| ns.properties.values().any(|p| p.holds_secret()))
                    .map(|(name, ns)| (id.clone(), name.clone(), ns.clone()))
                    .collect::<Vec<_>>()
            })
            .collect(),
        Err(_) => return,
    };
    for (plugin_id, namespace, ns) in namespaces {
        if let Err(error) = ref_secrets_of(db, &plugin_id, &namespace, &ns).await {
            tracing::warn!(
                plugin_id,
                namespace,
                ?error,
                "could not give stored secrets their refs"
            );
        }
    }
}

/// [`ref_stored_secrets`] for one namespace of `plugin_id`, at every scope.
async fn ref_secrets_of(
    db: &DatabaseConnection,
    plugin_id: &str,
    namespace: &str,
    ns: &ConfigNamespace,
) -> Result<(), AppError> {
    let keys: Vec<(String, String, String)> = plugin_config::Entity::find()
        .select_only()
        .columns([
            plugin_config::Column::Scope,
            plugin_config::Column::RefId,
            plugin_config::Column::Namespace,
        ])
        .filter(
            Condition::any()
                .add(
                    Condition::all()
                        .add(plugin_config::Column::Scope.eq(ConfigScope::Plugin.as_str()))
                        .add(plugin_config::Column::RefId.eq(plugin_id))
                        .add(plugin_config::Column::Namespace.eq(namespace)),
                )
                .add(
                    Condition::all()
                        .add(plugin_config::Column::Scope.ne(ConfigScope::Plugin.as_str()))
                        .add(
                            plugin_config::Column::Namespace.eq(format!("{plugin_id}:{namespace}")),
                        ),
                ),
        )
        .into_tuple()
        .all(db)
        .await?;
    for key in keys {
        let txn = db.begin().await?;
        let Some(row) = plugin_config::Entity::find_by_id(key.clone())
            .lock(LockType::Update)
            .one(&txn)
            .await?
        else {
            continue;
        };
        if let Some(refs) = ns.ref_every_secret(
            &row.config,
            &secret_refs(&row.secret_refs)?,
            &mut mint_secret_ref,
        ) {
            plugin_config::Entity::update_many()
                .col_expr(
                    plugin_config::Column::SecretRefs,
                    sea_orm::sea_query::Expr::value(
                        serde_json::to_value(&refs).expect("refs serialize"),
                    ),
                )
                .filter(plugin_config::Column::Scope.eq(&key.0))
                .filter(plugin_config::Column::RefId.eq(&key.1))
                .filter(plugin_config::Column::Namespace.eq(&key.2))
                .exec(&txn)
                .await?;
        }
        txn.commit().await?;
    }
    Ok(())
}

/// A new secret's ref: opaque, and never the same twice.
pub(crate) fn mint_secret_ref() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// A stored config as a read shows it.
pub(crate) struct Shown {
    /// Each set secret field its ref (`{"$secret": "<ref>"}`); `null` whole
    /// when `withheld`.
    pub(crate) config: serde_json::Value,
    /// No schema for the namespace is known here, so nothing of it shows.
    pub(crate) withheld: bool,
}

/// A stored config as a read shows it: each set secret field its namespace
/// declares replaced by its ref in `refs`
/// ([`ConfigNamespace::show_secrets`]), which a write sends back to keep
/// it, and nothing at all when this server knows no schema for the
/// namespace it may trust ([`SchemaSource::namespace`]), since no one here
/// can say which of its fields are secret. Every route that answers a
/// stored config builds its answer here, so a secret never leaves the
/// server.
pub(crate) fn shown(
    schemas: SchemaSource<'_>,
    plugin_id: &str,
    namespace: &str,
    mut config: serde_json::Value,
    refs: &[SecretRef],
) -> Shown {
    match schemas.namespace(plugin_id, namespace) {
        Some(ns) => {
            ns.show_secrets(&mut config, refs);
            Shown {
                config,
                withheld: false,
            }
        }
        None => Shown {
            config: serde_json::Value::Null,
            withheld: true,
        },
    }
}

pub(crate) async fn get_config<C: ConnectionTrait>(
    db: &C,
    schemas: SchemaSource<'_>,
    target: &ConfigTarget,
    plugin_id: &str,
    namespace: &str,
) -> Result<Json<PluginConfigResponse>, AppError> {
    schemas.served_here(plugin_id)?;
    let stored_namespace = target.stored_namespace(plugin_id, namespace);
    let row = plugin_config::Entity::find_by_id((
        target.scope().as_str().to_string(),
        target.ref_id().to_string(),
        stored_namespace.clone(),
    ))
    .one(db)
    .await?;

    match row {
        Some(r) => {
            let namespace = strip_namespace_prefix(&r.namespace).to_string();
            let refs = secret_refs(&r.secret_refs)?;
            let shown = shown(schemas, plugin_id, &namespace, r.config, &refs);
            Ok(Json(PluginConfigResponse {
                plugin_id: plugin_id.to_string(),
                namespace,
                config: shown.config,
                config_withheld: shown.withheld,
                unavailable: None,
                position: r.position,
                updated_at: Some(r.updated_at),
                json_schema: None,
                description: None,
            }))
        }
        None => {
            let display_ns = strip_namespace_prefix(&stored_namespace);
            Err(AppError::NotFound(format!(
                "Config '{display_ns}' not found"
            )))
        }
    }
}

/// Checks a config against its schema: `plugin_id` must declare
/// `namespace` for `scope`, and `config` must satisfy that namespace's
/// schema. Returns the namespace's declaration.
pub(crate) fn check_schema(
    registry: &PluginRegistry,
    scope: ConfigScope,
    plugin_id: &str,
    namespace: &str,
    config: &serde_json::Value,
) -> Result<ConfigNamespace, AppError> {
    let registry = registry
        .read()
        .map_err(|_| AppError::Internal("plugin registry lock poisoned".into()))?;
    let not_found = |why: String| AppError::ConfigNamespaceNotFound(why);
    let entry = registry
        .get(plugin_id)
        .ok_or_else(|| not_found(format!("Plugin '{plugin_id}' is not installed")))?;
    let ns = entry.manifest.config.get(namespace).ok_or_else(|| {
        not_found(format!(
            "Plugin '{plugin_id}' declares no config namespace '{namespace}'"
        ))
    })?;
    if !ns.scopes.contains(&scope) {
        return Err(not_found(format!(
            "Config namespace '{plugin_id}/{namespace}' cannot be set at the {} scope",
            scope.as_str()
        )));
    }
    config_schema::validate(ns, config).map_err(AppError::InvalidConfig)?;
    Ok(ns.clone())
}

/// What the plugins a config check calls read through the host.
#[derive(Clone, Copy)]
pub(crate) enum Reads<'a> {
    /// The committed data.
    Committed,
    /// The data as a change the request holds in this transaction leaves it,
    /// before it commits. Only reads the host makes for a plugin
    /// (`host.submission.query_test_cases`) see the change; a plugin's own
    /// SQL reads committed data.
    Through(&'a Arc<DatabaseTransaction>),
    /// What the plugin call a host function serves reads: the check runs as
    /// a call nested under it.
    InCall,
}

impl Reads<'_> {
    fn call(self) -> plugin_core::executor::CallOptions {
        match self {
            Reads::Committed => crate::interactive_call(),
            Reads::Through(txn) => crate::interactive_call().with_locals(ReadThrough::locals(txn)),
            Reads::InCall => plugin_core::executor::CallOptions::nested(),
        }
    }
}

/// What checking a config found.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Findings {
    /// What is wrong with the config itself: what its schema refuses, and
    /// the errors of the namespace's `validate` function. No write with any
    /// is stored.
    pub(crate) refusals: Vec<FieldError>,
    /// What the target's data does not meet yet, the `validate` function's
    /// issues: a write is stored with them, and they are listed on the
    /// target's config issues.
    pub(crate) issues: Vec<FieldError>,
}

impl Findings {
    /// Everything found, the refusals first: what a config issue lists.
    pub(crate) fn into_all(self) -> Vec<FieldError> {
        let mut all = self.refusals;
        all.extend(self.issues);
        all
    }
}

/// Checks a config: its schema ([`check_schema`]), then the namespace's
/// `validate` function, if it declares one, for what only the plugin knows
/// about the target, the plugin reading as `reads` says. The config's
/// namespace must exist at the target's scope
/// ([`AppError::ConfigNamespaceNotFound`] otherwise).
pub(crate) async fn check_config(
    plugins: &dyn PluginManager,
    target: &ConfigTarget,
    plugin_id: &str,
    namespace: &str,
    config: &serde_json::Value,
    reads: Reads<'_>,
) -> Result<Findings, AppError> {
    let ns = match check_schema(
        plugins.get_registry(),
        target.scope(),
        plugin_id,
        namespace,
        config,
    ) {
        Ok(ns) => ns,
        Err(AppError::InvalidConfig(refusals)) => {
            return Ok(Findings {
                refusals,
                issues: Vec::new(),
            });
        }
        Err(other) => return Err(other),
    };
    plugin_verdict(plugins, target, plugin_id, namespace, &ns, config, reads).await
}

/// What the namespace's `validate` function says about a config that passed
/// its schema: nothing when it declares none. A plugin that cannot answer
/// refuses the write rather than letting an unchecked value through.
async fn plugin_verdict(
    plugins: &dyn PluginManager,
    target: &ConfigTarget,
    plugin_id: &str,
    namespace: &str,
    ns: &ConfigNamespace,
    config: &serde_json::Value,
    reads: Reads<'_>,
) -> Result<Findings, AppError> {
    let Some(function) = &ns.validate else {
        return Ok(Findings::default());
    };
    let input = ConfigValidateInput {
        namespace: namespace.to_string(),
        scope: target.scope(),
        contest_id: target.contest_id,
        problem_id: target.problem_id,
        config: ns.resolve(Some(config)),
    };
    let input = serde_json::to_vec(&input)
        .map_err(|e| AppError::Internal(format!("config validate input: {e}")))?;
    let output = plugins
        .call_raw(plugin_id, function, input, reads.call())
        .await
        .map_err(|e| {
            plugin_core::guest_log::about(
                plugin_id,
                "A config validate call failed",
                &format!("{function}: {e}"),
            );
            AppError::from(e)
        })?;
    let output = read_validate_answer(plugin_id, function, &output)?;
    Ok(Findings {
        refusals: plugin_field_errors(plugin_id, output.errors),
        issues: plugin_field_errors(plugin_id, output.issues),
    })
}

/// A `validate` function's violations as field errors. A key outside the
/// plugin's own id would show a host string, or another plugin's, in place of
/// the plugin's words, so it is dropped and the message shows.
fn plugin_field_errors(plugin_id: &str, violations: Vec<ConfigViolation>) -> Vec<FieldError> {
    let own = format!("{plugin_id}.");
    violations
        .into_iter()
        .map(|v| FieldError {
            path: v.path,
            message: v.message,
            kind: FieldErrorKind::Plugin {
                key: v.key.filter(|key| key.starts_with(&own)),
                params: v.params,
            },
        })
        .collect()
}

/// What a config write sets on its row besides the config. A setting the
/// write leaves `None` keeps a stored row's value; a new row gets position 0.
/// Whether the plugin runs is not a config's to say: it is a record of its
/// own ([`set_enablement`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RowSettings {
    pub(crate) position: Option<i32>,
}

impl RowSettings {
    /// A write of the config alone.
    pub(crate) const KEPT: Self = Self { position: None };
}

/// A change to the configs, or to what they are checked against, as the
/// problems whose `config_issues` flag it can move and which way it can move
/// them (see [`crate::services::config_issues`]). [`ConfigChange::recheck`]
/// spends it once the change commits.
#[must_use = "recheck the config issues a config change reaches once it commits"]
#[derive(Debug)]
pub(crate) struct ConfigChange {
    problems: BTreeSet<i32>,
    /// Plugins whose checks the change reaches wherever they run: a
    /// plugin-scope config is what each of their checks may read. Resolved
    /// to problems when the recheck runs ([`problems_checked_by`]).
    plugins: Vec<String>,
    recheck: Recheck,
}

impl ConfigChange {
    /// The change of a write to, or a delete of, a config of `target`. A
    /// problem or contest-problem config is checked at that problem, with
    /// the namespace's defaults once none is stored, and a stored one may
    /// carry issues its data does not meet yet, so the change moves that
    /// problem's flag either way. A contest or plugin-scope config is what
    /// the configs of its problems or its plugin's checks may be checked
    /// against, so the change moves their flags either way.
    async fn of<C: ConnectionTrait>(db: &C, target: &ConfigTarget) -> Result<Self, AppError> {
        Ok(match target.scope {
            ConfigScope::Problem | ConfigScope::ContestProblem => Self {
                problems: target.problem_id.into_iter().collect(),
                plugins: Vec::new(),
                recheck: Recheck::Both,
            },
            ConfigScope::Contest => Self::of_contest(db, target.contest_id).await?,
            ConfigScope::Plugin => Self {
                problems: BTreeSet::new(),
                plugins: vec![target.ref_id().to_string()],
                recheck: Recheck::Both,
            },
        })
    }

    /// A change to which checks reach problem `problem_id`, or to what they
    /// read: the problem is new, its types changed, or it joined a contest.
    pub(crate) fn of_problem(problem_id: i32) -> Self {
        Self {
            problems: BTreeSet::from([problem_id]),
            plugins: Vec::new(),
            recheck: Recheck::Both,
        }
    }

    /// The same for every problem of contest `contest_id` (none for no
    /// contest): the contest's type changed, or one of its configs did.
    pub(crate) async fn of_contest<C: ConnectionTrait>(
        db: &C,
        contest_id: impl Into<Option<i32>>,
    ) -> Result<Self, AppError> {
        Ok(Self {
            problems: problems_of_contest(db, contest_id.into()).await?,
            plugins: Vec::new(),
            recheck: Recheck::Both,
        })
    }

    /// Problems `problem_ids` left the checks that reached them: they left a
    /// contest, or were deleted. Nothing new is checked, so the change can
    /// only resolve their issues.
    fn left(problem_ids: impl IntoIterator<Item = i32>) -> Self {
        Self {
            problems: problem_ids.into_iter().collect(),
            plugins: Vec::new(),
            recheck: Recheck::ClearOnly,
        }
    }

    /// Rechecks the flags the change reaches, the plugins reading as `reads`
    /// says. Runs after the change commits, never on the judging path; a
    /// recheck that fails is logged and leaves the flag as it was.
    pub(crate) async fn recheck(
        mut self,
        db: &DatabaseConnection,
        checker: &ConfigChecker<'_>,
        reads: Reads<'_>,
    ) {
        if !self.plugins.is_empty() {
            match problems_checked_by(db, checker, Some(&self.plugins)).await {
                Ok(problems) => self.problems.extend(problems),
                Err(error) => tracing::warn!(
                    plugins = ?self.plugins,
                    ?error,
                    "could not find the problems a plugin-scope config change reaches"
                ),
            }
        }
        recheck_problems(db, checker, self.problems, self.recheck, reads).await;
    }
}

/// The problems of contest `contest_id`; none for no contest.
async fn problems_of_contest<C: ConnectionTrait>(
    db: &C,
    contest_id: Option<i32>,
) -> Result<BTreeSet<i32>, AppError> {
    let Some(contest_id) = contest_id else {
        return Ok(BTreeSet::new());
    };
    let problems = contest_problem::Entity::find()
        .select_only()
        .column(contest_problem::Column::ProblemId)
        .filter(contest_problem::Column::ContestId.eq(contest_id))
        .into_tuple::<i32>()
        .all(db)
        .await?;
    Ok(problems.into_iter().collect())
}

/// Checks a config ([`check_config`], its plugin reading as `reads` says) and
/// stores it at `target` unless a refusal was found. Every config write, an
/// admin's or a plugin's, goes through here, so no config is stored
/// unchecked; the returned change rechecks the flags the write reaches once
/// it commits.
///
/// A problem's configs are checked against its test data, so a write to a
/// problem or contest-problem config holds the problem's row lock, the lock
/// a test-data change holds ([`crate::services::test_data::TestDataEdit`]),
/// from its check until the write commits: no test-data change lands between
/// the check and the stored config. The write takes it in the order every
/// config write and delete takes its rows ([`lock_reached`]).
///
/// A replica that does not serve the plugin writes none of its configs
/// ([`SchemaSource::served_here`]).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn write_config<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    plugins: &dyn PluginManager,
    schemas: SchemaSource<'_>,
    reads: Reads<'_>,
    target: &ConfigTarget,
    plugin_id: &str,
    namespace: &str,
    config: serde_json::Value,
    settings: RowSettings,
) -> Result<(PluginConfigResponse, ConfigChange), AppError> {
    schemas.served_here(plugin_id)?;
    let txn = db.begin().await?;
    lock_reached(&txn, target).await?;
    // A secret the client sends back as the ref a read showed it keeps what
    // the stored config holds for the same item.
    let mut config = config;
    let mut refs = Vec::new();
    if let Some(ns) = declared(schemas.registry, plugin_id, namespace) {
        // Under the row's lock: a save that rotates a secret meanwhile is
        // waited for, so this one, holding the old ref, keeps nothing.
        let stored = plugin_config::Entity::find_by_id((
            target.scope().as_str().to_string(),
            target.ref_id().to_string(),
            target.stored_namespace(plugin_id, namespace),
        ))
        .lock(LockType::Update)
        .one(&txn)
        .await?;
        let stored_refs = stored
            .as_ref()
            .map(|row| secret_refs(&row.secret_refs))
            .transpose()?
            .unwrap_or_default();
        let stored = StoredSecrets {
            config: stored.as_ref().map(|row| &row.config),
            refs: &stored_refs,
        };
        refs = ns
            .keep_secrets(&mut config, stored, &mut mint_secret_ref)
            .map_err(|refused| {
                AppError::InvalidConfig(
                    refused
                        .into_iter()
                        .map(|refusal| match refusal {
                            SecretRefusal::NotStored { path, required } => {
                                FieldError::new(path, FieldErrorKind::SecretNotStored { required })
                            }
                            SecretRefusal::Required(path) => {
                                FieldError::new(path, FieldErrorKind::SecretRequired)
                            }
                        })
                        .collect(),
                )
            })?;
    }
    let findings = check_config(plugins, target, plugin_id, namespace, &config, reads).await?;
    if !findings.refusals.is_empty() {
        return Err(AppError::InvalidConfig(findings.refusals));
    }
    let mut updated = vec![
        plugin_config::Column::Config,
        plugin_config::Column::SecretRefs,
        plugin_config::Column::UpdatedAt,
    ];
    if settings.position.is_some() {
        updated.push(plugin_config::Column::Position);
    }
    let position = settings.position.unwrap_or(0);
    let row = plugin_config::Entity::insert(plugin_config::ActiveModel {
        scope: Set(target.scope().as_str().to_string()),
        ref_id: Set(target.ref_id().to_string()),
        namespace: Set(target.stored_namespace(plugin_id, namespace)),
        config: Set(config),
        secret_refs: Set(serde_json::to_value(&refs).expect("refs serialize")),
        position: Set(position),
        updated_at: sea_orm::NotSet,
    })
    .on_conflict(
        OnConflict::columns([
            plugin_config::Column::Scope,
            plugin_config::Column::RefId,
            plugin_config::Column::Namespace,
        ])
        .update_columns(updated)
        .to_owned(),
    )
    .exec_with_returning(&txn)
    .await?;
    let change = ConfigChange::of(&txn, target).await?;
    txn.commit().await?;
    let shown = shown(schemas, plugin_id, namespace, row.config, &refs);
    Ok((
        PluginConfigResponse {
            plugin_id: plugin_id.to_string(),
            namespace: strip_namespace_prefix(&row.namespace).to_string(),
            config: shown.config,
            config_withheld: shown.withheld,
            unavailable: None,
            position: row.position,
            updated_at: Some(row.updated_at),
            json_schema: None,
            description: None,
        },
        change,
    ))
}

/// Locks the rows of the problems a config write or delete at `target`
/// counts on (the inputs triggers update them as the config row changes):
/// the problem of a problem or contest-problem config, every problem of a
/// contest's. Every config write and delete takes them here, by id, before
/// it touches a config row, and the triggers take a contest's problems by
/// id too, so two config writes, two deletes, or a write and a delete never
/// hold each other's rows in opposite orders. A plugin-scope config counts
/// on its plugin's row alone, which every path takes after the config row.
async fn lock_reached<C: ConnectionTrait>(db: &C, target: &ConfigTarget) -> Result<(), AppError> {
    let reached = match (target.scope(), target.problem_id, target.contest_id) {
        (_, Some(problem_id), _) => problem::Column::Id.eq(problem_id),
        (ConfigScope::Contest, None, Some(contest_id)) => {
            problem::Column::Id.in_subquery(problems_in_contest(contest_id))
        }
        _ => return Ok(()),
    };
    lock_problems(db, reached.into()).await
}

/// The ids of contest `contest_id`'s problems, as a subquery.
fn problems_in_contest(contest_id: i32) -> sea_orm::sea_query::SelectStatement {
    sea_orm::sea_query::Query::select()
        .column(contest_problem::Column::ProblemId)
        .from(contest_problem::Entity)
        .and_where(contest_problem::Column::ContestId.eq(contest_id))
        .to_owned()
}

/// Locks the problems `which` selects, in id order ([`lock_reached`]).
async fn lock_problems<C: ConnectionTrait>(db: &C, which: Condition) -> Result<(), AppError> {
    problem::Entity::find()
        .select_only()
        .column(problem::Column::Id)
        .filter(which)
        .order_by_asc(problem::Column::Id)
        .lock(LockType::NoKeyUpdate)
        .into_tuple::<i32>()
        .all(db)
        .await?;
    Ok(())
}

/// Deletes one stored config; [`AppError::NotFound`] when there is none. A
/// replica that does not serve the plugin deletes none of its configs
/// ([`SchemaSource::served_here`]): what a missing config falls back to is
/// its plugin's to say, as much as what a stored one holds.
pub(crate) async fn delete_config<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    schemas: SchemaSource<'_>,
    target: &ConfigTarget,
    plugin_id: &str,
    namespace: &str,
) -> Result<ConfigChange, AppError> {
    schemas.served_here(plugin_id)?;
    let txn = db.begin().await?;
    lock_reached(&txn, target).await?;
    let stored_namespace = target.stored_namespace(plugin_id, namespace);
    let deleted = plugin_config::Entity::delete_many()
        .filter(plugin_config::Column::Scope.eq(target.scope().as_str()))
        .filter(plugin_config::Column::RefId.eq(target.ref_id()))
        .filter(plugin_config::Column::Namespace.eq(&stored_namespace))
        .exec(&txn)
        .await?;
    if deleted.rows_affected == 0 {
        let display_ns = strip_namespace_prefix(&stored_namespace);
        return Err(AppError::NotFound(format!(
            "Config '{display_ns}' not found"
        )));
    }
    let change = ConfigChange::of(&txn, target).await?;
    txn.commit().await?;
    Ok(change)
}

/// Deletes every config of problem `problem_id`, at the problem scope and in
/// each contest, as the problem goes.
pub(crate) async fn delete_configs_of_problem<C: ConnectionTrait>(
    db: &C,
    problem_id: i32,
) -> Result<ConfigChange, AppError> {
    lock_problems(db, problem::Column::Id.eq(problem_id).into()).await?;
    delete_configs_at(db, &ConfigTarget::problem(problem_id)).await?;
    delete_configs_like(
        db,
        &ConfigTargetPattern::contest_problem_by_problem(problem_id),
    )
    .await?;
    Ok(ConfigChange::left([problem_id]))
}

/// Deletes every config of contest `contest_id`, its own and those of its
/// problems in it, as the contest goes.
pub(crate) async fn delete_configs_of_contest<C: ConnectionTrait>(
    db: &C,
    contest_id: i32,
) -> Result<ConfigChange, AppError> {
    let target = ConfigTarget::contest(contest_id);
    lock_reached(db, &target).await?;
    let change = ConfigChange::of_contest(db, contest_id).await?;
    delete_configs_at(db, &target).await?;
    delete_configs_like(
        db,
        &ConfigTargetPattern::contest_problem_by_contest(contest_id),
    )
    .await?;
    Ok(change)
}

/// Deletes the configs of problems `problem_ids` in contest `contest_id`, as
/// they leave it.
pub(crate) async fn delete_configs_of_contest_problems<C: ConnectionTrait>(
    db: &C,
    contest_id: i32,
    problem_ids: &[i32],
) -> Result<ConfigChange, AppError> {
    if !problem_ids.is_empty() {
        lock_problems(
            db,
            problem::Column::Id
                .is_in(problem_ids.iter().copied())
                .into(),
        )
        .await?;
        let refs: Vec<String> = problem_ids
            .iter()
            .map(|&problem_id| config_key::contest_problem(contest_id, problem_id))
            .collect();
        plugin_config::Entity::delete_many()
            .filter(plugin_config::Column::Scope.eq(ConfigScope::ContestProblem.as_str()))
            .filter(plugin_config::Column::RefId.is_in(refs.clone()))
            .exec(db)
            .await?;
        plugin_enablement::Entity::delete_many()
            .filter(plugin_enablement::Column::Scope.eq(ConfigScope::ContestProblem.as_str()))
            .filter(plugin_enablement::Column::RefId.is_in(refs))
            .exec(db)
            .await?;
    }
    Ok(ConfigChange::left(problem_ids.iter().copied()))
}

/// The settings a copied contest starts with.
pub(crate) struct CopiedConfigs {
    /// The plugins whose secrets were left unset in the copy.
    pub(crate) secrets_unset: BTreeSet<String>,
    /// The plugins some of whose settings were left out: this replica has no
    /// schema for them, so it cannot say which of their fields are secret.
    pub(crate) left_out: BTreeSet<String>,
    pub(crate) change: ConfigChange,
}

/// Gives contest `to`, new and with no settings, those of contest `from`:
/// its own configs and switches, and those of its problems that `to` has
/// too. A secret is never copied: one key opening two contests would tell
/// neither apart. The configs were checked when they were stored, and `to`
/// has the problems and the type they were checked for.
pub(crate) async fn copy_configs_of_contest<C: ConnectionTrait>(
    db: &C,
    schemas: SchemaSource<'_>,
    from: i32,
    to: i32,
) -> Result<CopiedConfigs, AppError> {
    lock_reached(db, &ConfigTarget::contest(to)).await?;
    let problems = problems_of_contest(db, Some(to)).await?;
    // The target of a row of `from` in the copy, for a row that goes there.
    let copied = |scope: &str, ref_id: &str| {
        let target = ConfigTarget::of_row(scope, ref_id)?;
        match target.problem_id {
            None => Some(ConfigTarget::contest(to)),
            Some(id) => problems
                .contains(&id)
                .then(|| ConfigTarget::contest_problem(to, id)),
        }
    };
    let own = ConfigTarget::contest(from);
    let of_problems = ConfigTargetPattern::contest_problem_by_contest(from);

    let stored = plugin_config::Entity::find()
        .filter(
            Condition::any()
                .add(
                    Condition::all()
                        .add(plugin_config::Column::Scope.eq(own.scope().as_str()))
                        .add(plugin_config::Column::RefId.eq(own.ref_id())),
                )
                .add(
                    Condition::all()
                        .add(plugin_config::Column::Scope.eq(of_problems.scope().as_str()))
                        .add(plugin_config::Column::RefId.like(of_problems.ref_id_pattern())),
                ),
        )
        .all(db)
        .await?;
    let mut secrets_unset = BTreeSet::new();
    let mut left_out = BTreeSet::new();
    let mut configs = Vec::with_capacity(stored.len());
    for row in stored {
        let Some(target) = copied(&row.scope, &row.ref_id) else {
            continue;
        };
        let plugin_id = extract_plugin_id(&row.namespace);
        let Some(ns) = schemas.namespace(plugin_id, strip_namespace_prefix(&row.namespace)) else {
            left_out.insert(plugin_id.to_string());
            continue;
        };
        let mut config = row.config;
        let withheld: Vec<_> = ns
            .withhold_secrets(&mut config)
            .into_iter()
            .map(|secret| secret.identity)
            .collect();
        if !withheld.is_empty() {
            keep_withheld(
                &mut config,
                &mut Vec::new(),
                StoredSecrets {
                    config: None,
                    refs: &[],
                },
                &withheld,
            );
            secrets_unset.insert(plugin_id.to_string());
        }
        configs.push(plugin_config::ActiveModel {
            scope: Set(row.scope),
            ref_id: Set(target.ref_id().to_string()),
            namespace: Set(row.namespace),
            config: Set(config),
            secret_refs: Set(serde_json::json!([])),
            position: Set(row.position),
            updated_at: sea_orm::NotSet,
        });
    }
    if !configs.is_empty() {
        plugin_config::Entity::insert_many(configs).exec(db).await?;
    }

    let switches: Vec<_> = plugin_enablement::Entity::find()
        .filter(
            Condition::any()
                .add(
                    Condition::all()
                        .add(plugin_enablement::Column::Scope.eq(own.scope().as_str()))
                        .add(plugin_enablement::Column::RefId.eq(own.ref_id())),
                )
                .add(
                    Condition::all()
                        .add(plugin_enablement::Column::Scope.eq(of_problems.scope().as_str()))
                        .add(plugin_enablement::Column::RefId.like(of_problems.ref_id_pattern())),
                ),
        )
        .all(db)
        .await?
        .into_iter()
        .filter_map(|row| {
            let target = copied(&row.scope, &row.ref_id)?;
            Some(plugin_enablement::ActiveModel {
                scope: Set(row.scope),
                ref_id: Set(target.ref_id().to_string()),
                plugin_id: Set(row.plugin_id),
                enabled: Set(row.enabled),
                updated_at: sea_orm::NotSet,
            })
        })
        .collect();
    if !switches.is_empty() {
        plugin_enablement::Entity::insert_many(switches)
            .exec(db)
            .await?;
    }
    Ok(CopiedConfigs {
        secrets_unset,
        left_out,
        change: ConfigChange::of_contest(db, to).await?,
    })
}

async fn delete_configs_at<C: ConnectionTrait>(
    db: &C,
    target: &ConfigTarget,
) -> Result<(), AppError> {
    plugin_config::Entity::delete_many()
        .filter(plugin_config::Column::Scope.eq(target.scope().as_str()))
        .filter(plugin_config::Column::RefId.eq(target.ref_id()))
        .exec(db)
        .await?;
    plugin_enablement::Entity::delete_many()
        .filter(plugin_enablement::Column::Scope.eq(target.scope().as_str()))
        .filter(plugin_enablement::Column::RefId.eq(target.ref_id()))
        .exec(db)
        .await?;
    Ok(())
}

async fn delete_configs_like<C: ConnectionTrait>(
    db: &C,
    target_pattern: &ConfigTargetPattern,
) -> Result<(), AppError> {
    plugin_config::Entity::delete_many()
        .filter(plugin_config::Column::Scope.eq(target_pattern.scope().as_str()))
        .filter(plugin_config::Column::RefId.like(target_pattern.ref_id_pattern()))
        .exec(db)
        .await?;
    plugin_enablement::Entity::delete_many()
        .filter(plugin_enablement::Column::Scope.eq(target_pattern.scope().as_str()))
        .filter(plugin_enablement::Column::RefId.like(target_pattern.ref_id_pattern()))
        .exec(db)
        .await?;
    Ok(())
}

/// The enablement records at `levels` and plugin-wide: what a cascade at
/// those levels reads beside their configs.
async fn enablements_at<C: ConnectionTrait>(
    db: &C,
    levels: &[&ConfigTarget],
) -> Result<Vec<plugin_enablement::Model>, AppError> {
    let at = levels.iter().fold(
        Condition::any().add(plugin_enablement::Column::Scope.eq(ConfigScope::Plugin.as_str())),
        |any, level| {
            any.add(
                Condition::all()
                    .add(plugin_enablement::Column::Scope.eq(level.scope().as_str()))
                    .add(plugin_enablement::Column::RefId.eq(level.ref_id())),
            )
        },
    );
    Ok(plugin_enablement::Entity::find().filter(at).all(db).await?)
}

/// Whether `plugin_id` runs at `target` by `target`'s own record: `None`
/// when it has none and leaves it to the scope above.
pub(crate) async fn get_enablement<C: ConnectionTrait>(
    db: &C,
    target: &ConfigTarget,
    plugin_id: &str,
) -> Result<Option<bool>, AppError> {
    Ok(plugin_enablement::Entity::find_by_id((
        target.scope().as_str().to_string(),
        target.ref_id().to_string(),
        plugin_id.to_string(),
    ))
    .one(db)
    .await?
    .map(|record| record.enabled))
}

/// Records whether `plugin_id` runs at `target`: `Some` sets it there, and
/// `None` removes the record, leaving it to the scope above. It is the
/// plugin's one switch at the scope, whatever configs it stores there.
///
/// The inputs triggers count a change of a plugin that declares judging
/// inputs on the problems `target` reaches, so the write takes their row
/// locks first, as a config write does ([`lock_reached`]).
pub(crate) async fn set_enablement<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    target: &ConfigTarget,
    plugin_id: &str,
    enabled: Option<bool>,
) -> Result<(), AppError> {
    let txn = db.begin().await?;
    lock_reached(&txn, target).await?;
    match enabled {
        Some(enabled) => {
            plugin_enablement::Entity::insert(plugin_enablement::ActiveModel {
                scope: Set(target.scope().as_str().to_string()),
                ref_id: Set(target.ref_id().to_string()),
                plugin_id: Set(plugin_id.to_string()),
                enabled: Set(enabled),
                updated_at: sea_orm::NotSet,
            })
            .on_conflict(
                OnConflict::columns([
                    plugin_enablement::Column::Scope,
                    plugin_enablement::Column::RefId,
                    plugin_enablement::Column::PluginId,
                ])
                .update_columns([
                    plugin_enablement::Column::Enabled,
                    plugin_enablement::Column::UpdatedAt,
                ])
                .to_owned(),
            )
            .exec(&txn)
            .await?;
        }
        None => {
            plugin_enablement::Entity::delete_by_id((
                target.scope().as_str().to_string(),
                target.ref_id().to_string(),
                plugin_id.to_string(),
            ))
            .exec(&txn)
            .await?;
        }
    }
    txn.commit().await?;
    Ok(())
}

/// A stored row as the host hands it to its plugin: the stored value with
/// every default its namespace's schema declares filled in (the schema's
/// defaults alone when nothing is stored), and whether the plugin runs at the
/// row's scope (`enabled`, its record there; `None` for none). Plugins' own
/// reads (`config_get`) and the admin forms' cascade ([`config_cascade`])
/// build it here, so the forms show what plugins read.
pub(crate) fn config_result(
    ns: Option<&ConfigNamespace>,
    row: Option<&plugin_config::Model>,
    enabled: Option<bool>,
) -> ConfigResult {
    let stored = row.map(|row| &row.config);
    let config = match ns {
        Some(ns) => ns.resolve(stored),
        None => stored
            .cloned()
            .unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new())),
    };
    ConfigResult {
        config,
        stored: stored.cloned(),
        enabled,
    }
}

/// A namespace's config at a target as plugins read it, and what the scopes
/// above the target give it: what the target's form inherits.
#[derive(Debug, Clone)]
pub(crate) struct Cascade {
    pub(crate) plugin_id: String,
    pub(crate) namespace: String,
    /// The config a problem reads with nothing stored narrower than the
    /// target: the target's own row included.
    pub(crate) effective: EffectiveConfig,
    /// The same without the target's own row: what it inherits.
    pub(crate) inherited: EffectiveConfig,
}

/// The scopes whose rows a caller may read directly, by the permissions the
/// config routes of each scope require.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Readable {
    pub(crate) plugin: bool,
    pub(crate) problem: bool,
    pub(crate) contest: bool,
}

impl Readable {
    /// A caller who may read no scope's row.
    pub(crate) const NOTHING: Self = Self {
        plugin: false,
        problem: false,
        contest: false,
    };

    pub(crate) fn of(user: &crate::extractors::auth::AuthUser) -> Self {
        use broccoli_server_sdk::permissions as perm;
        Self {
            plugin: user.has_permission(perm::PLUGIN_MANAGE),
            problem: user.has_permission(perm::PROBLEM_EDIT),
            contest: user.has_permission(perm::CONTEST_MANAGE),
        }
    }

    fn reads(self, source: ConfigSource) -> bool {
        match source {
            ConfigSource::ContestProblem | ConfigSource::Contest => self.contest,
            ConfigSource::Problem => self.problem,
            ConfigSource::Plugin => self.plugin,
            ConfigSource::Default | ConfigSource::Disabled => true,
        }
    }
}

/// `effective` as a caller who may read `readable` may see it: each row of a
/// scope they may not read is left out, and so is every top-level field such
/// a row sets, which is named in `withheld` instead. Only the fields a row
/// actually contributes count: a switched-off row contributes nothing.
pub(crate) fn cascade_view(
    effective: EffectiveConfig,
    readable: Readable,
    ns: Option<&ConfigNamespace>,
) -> ConfigCascadeView {
    use broccoli_server_sdk::types::CascadeLevel;
    let EffectiveConfig {
        mut config,
        source,
        is_enabled,
        fields,
        levels,
    } = effective;
    let rows: [(Option<CascadeLevel>, ConfigSource); 4] = [
        (levels.contest_problem, ConfigSource::ContestProblem),
        (levels.contest, ConfigSource::Contest),
        (Some(levels.problem), ConfigSource::Problem),
        (Some(levels.plugin), ConfigSource::Plugin),
    ];
    let contributes = |level: &CascadeLevel, at: ConfigSource, key: &str| {
        let switched_off = at != ConfigSource::Plugin
            && (source == ConfigSource::Disabled || level.enabled == Some(false));
        !switched_off && level.stored.as_ref().and_then(|s| s.get(key)).is_some()
    };
    let withheld: Vec<String> = fields
        .keys()
        .filter(|key| {
            rows.iter().any(|(level, at)| {
                level
                    .as_ref()
                    .is_some_and(|level| !readable.reads(*at) && contributes(level, *at, key))
            })
        })
        .cloned()
        .collect();
    if let serde_json::Value::Object(map) = &mut config {
        for key in &withheld {
            map.remove(key);
        }
    }
    // No scope's secret is shown, whoever reads: each value is `null`.
    let withhold = |value: &mut serde_json::Value| {
        if let Some(ns) = ns {
            ns.withhold_secrets(value);
        }
    };
    withhold(&mut config);
    let [cp, c, p, plugin] = rows.map(|(level, at)| {
        level.filter(|_| readable.reads(at)).map(|mut level| {
            withhold(&mut level.config);
            if let Some(stored) = &mut level.stored {
                withhold(stored);
            }
            level
        })
    });
    ConfigCascadeView {
        config,
        source,
        is_enabled,
        fields,
        withheld,
        levels: CascadeLevelsView {
            contest_problem: cp,
            contest: c,
            problem: p,
            plugin,
        },
    }
}

/// The cascade ([`resolve_cascade`], the rule the guest SDK reads configs
/// by) of each of `namespaces` (plugin id, namespace) at `target`, a problem,
/// contest or contest problem. A contest is resolved for a problem of it
/// that stores nothing of its own.
pub(crate) async fn config_cascade<C: ConnectionTrait>(
    db: &C,
    registry: &PluginRegistry,
    target: &ConfigTarget,
    namespaces: &[(String, String)],
) -> Result<Vec<Cascade>, AppError> {
    let (cp, c, p) = match target.scope {
        ConfigScope::ContestProblem => {
            let (contest, problem) = (target.contest_id, target.problem_id);
            (
                Some(target.clone()),
                contest.map(ConfigTarget::contest),
                problem.map(ConfigTarget::problem),
            )
        }
        ConfigScope::Contest => (None, Some(target.clone()), None),
        ConfigScope::Problem => (None, None, Some(target.clone())),
        ConfigScope::Plugin => {
            return Err(AppError::Validation(
                "the plugin-wide config inherits from nothing".into(),
            ));
        }
    };
    let levels: Vec<&ConfigTarget> = [&cp, &c, &p].into_iter().flatten().collect();
    let at = levels.iter().fold(
        sea_orm::Condition::any()
            .add(plugin_config::Column::Scope.eq(ConfigScope::Plugin.as_str())),
        |any, level| {
            any.add(
                sea_orm::Condition::all()
                    .add(plugin_config::Column::Scope.eq(level.scope().as_str()))
                    .add(plugin_config::Column::RefId.eq(level.ref_id())),
            )
        },
    );
    let rows = plugin_config::Entity::find().filter(at).all(db).await?;
    let enablements = enablements_at(db, &levels).await?;
    let registry = registry
        .read()
        .map_err(|_| AppError::Internal("plugin registry lock poisoned".into()))?;
    let mut cascades = Vec::new();
    for (plugin_id, namespace) in namespaces {
        let ns = registry
            .get(plugin_id)
            .and_then(|entry| entry.manifest.config.get(namespace));
        let row = |level: &ConfigTarget| {
            let stored = level.stored_namespace(plugin_id, namespace);
            rows.iter().find(|r| {
                r.scope == level.scope().as_str()
                    && r.ref_id == level.ref_id()
                    && r.namespace == stored
            })
        };
        let enabled = |level: &ConfigTarget| {
            enablements
                .iter()
                .find(|e| {
                    e.scope == level.scope().as_str()
                        && e.ref_id == level.ref_id()
                        && e.plugin_id == *plugin_id
                })
                .map(|e| e.enabled)
        };
        let result = |level: &ConfigTarget| config_result(ns, row(level), enabled(level));
        let read = |level: &Option<ConfigTarget>| level.as_ref().map(result);
        let unset = config_result(ns, None, None);
        let plugin = result(&ConfigTarget::plugin(plugin_id));
        let (cp, c, p) = (
            read(&cp),
            read(&c),
            read(&p).unwrap_or_else(|| unset.clone()),
        );
        let effective = resolve_cascade(cp, c.clone(), p.clone(), plugin.clone());
        let inherited = match target.scope {
            ConfigScope::ContestProblem => resolve_cascade(None, c, p, plugin),
            _ => resolve_cascade(None, None, unset, plugin),
        };
        cascades.push(Cascade {
            plugin_id: plugin_id.clone(),
            namespace: namespace.clone(),
            effective,
            inherited,
        });
    }
    Ok(cascades)
}

pub use broccoli_api_types::plugin::IncompatibleConfig;

/// `issues` named the way people know where each config is set: its
/// contest by its title, a contest problem by its label in its contest. Every
/// route that lists config issues answers them so.
pub(crate) async fn labelled<C: ConnectionTrait>(
    db: &C,
    mut issues: Vec<IncompatibleConfig>,
) -> Result<Vec<IncompatibleConfig>, AppError> {
    let pairs: BTreeSet<(i32, i32)> = issues
        .iter()
        .filter(|issue| issue.scope == ConfigScope::ContestProblem)
        .filter_map(|issue| Some((issue.contest_id?, issue.problem_id?)))
        .collect();
    let contests: BTreeSet<i32> = issues.iter().filter_map(|issue| issue.contest_id).collect();
    let labels = if pairs.is_empty() {
        Vec::new()
    } else {
        contest_problem::Entity::find()
            .filter(pairs.iter().fold(
                sea_orm::Condition::any(),
                |any, &(contest_id, problem_id)| {
                    any.add(
                        sea_orm::Condition::all()
                            .add(contest_problem::Column::ContestId.eq(contest_id))
                            .add(contest_problem::Column::ProblemId.eq(problem_id)),
                    )
                },
            ))
            .all(db)
            .await?
    };
    let titles: BTreeMap<i32, String> = if contests.is_empty() {
        BTreeMap::new()
    } else {
        contest::Entity::find()
            .select_only()
            .column(contest::Column::Id)
            .column(contest::Column::Title)
            .filter(contest::Column::Id.is_in(contests))
            .into_tuple::<(i32, String)>()
            .all(db)
            .await?
            .into_iter()
            .collect()
    };
    for issue in &mut issues {
        issue.contest_title = issue.contest_id.and_then(|id| titles.get(&id).cloned());
        if issue.scope != ConfigScope::ContestProblem {
            continue;
        }
        issue.label = labels
            .iter()
            .find(|row| {
                Some(row.contest_id) == issue.contest_id && Some(row.problem_id) == issue.problem_id
            })
            .map(|row| row.label.clone());
    }
    Ok(issues)
}

/// Every stored config of `plugin_id` that `manifest` would refuse, so an
/// admin sees what an upgrade breaks before publishing it.
pub(crate) async fn incompatible_configs<C: ConnectionTrait>(
    db: &C,
    plugin_id: &str,
    manifest: &PluginManifest,
) -> Result<Vec<IncompatibleConfig>, AppError> {
    let prefix = format!("{plugin_id}:");
    // `_` in a plugin id is a LIKE wildcard, so the prefix is checked again
    // exactly below.
    let rows = plugin_config::Entity::find()
        .filter(
            sea_orm::Condition::any()
                .add(
                    sea_orm::Condition::all()
                        .add(plugin_config::Column::Scope.eq(ConfigScope::Plugin.as_str()))
                        .add(plugin_config::Column::RefId.eq(plugin_id)),
                )
                .add(
                    sea_orm::Condition::all()
                        .add(plugin_config::Column::Scope.ne(ConfigScope::Plugin.as_str()))
                        .add(plugin_config::Column::Namespace.like(format!("{prefix}%"))),
                ),
        )
        .all(db)
        .await?;
    let mut incompatible = Vec::new();
    for row in rows {
        let Some(scope) = ConfigScope::parse(&row.scope) else {
            continue;
        };
        let namespace = if scope == ConfigScope::Plugin {
            row.namespace.as_str()
        } else {
            match row.namespace.strip_prefix(&prefix) {
                Some(raw) => raw,
                None => continue,
            }
        };
        let declared = manifest
            .config
            .get(namespace)
            .filter(|ns| ns.scopes.contains(&scope));
        let errors = match declared {
            Some(ns) => match config_schema::validate(ns, &row.config) {
                Ok(()) => continue,
                Err(errors) => errors,
            },
            None => vec![config_schema::FieldError::new(
                "",
                config_schema::FieldErrorKind::NamespaceUndeclared {
                    scope: scope.as_str().into(),
                },
            )],
        };
        incompatible.push(IncompatibleConfig::new(
            plugin_id.to_string(),
            scope,
            row.ref_id,
            namespace.to_string(),
            manifest
                .config
                .get(namespace)
                .map(ConfigNamespace::to_json_schema),
            errors,
        ));
    }
    incompatible.sort_by(|a, b| {
        (a.scope.as_str(), &a.ref_id, &a.namespace).cmp(&(
            b.scope.as_str(),
            &b.ref_id,
            &b.namespace,
        ))
    });
    labelled(db, incompatible).await
}

/// What `plugin_id`'s `validate` function answered: an answer it cannot read
/// is the plugin's failure, never the host's.
fn read_validate_answer(
    plugin_id: &str,
    function: &str,
    output: &[u8],
) -> Result<ConfigValidateOutput, AppError> {
    serde_json::from_slice(output).map_err(|e| {
        AppError::PluginFailed(crate::error::PluginFailure::new(
            plugin_id,
            "A config validate answer is unreadable",
            &format!("{function}: {e}"),
        ))
    })
}

/// Test seeding only, the one write here that [`write_config`] does not
/// check: stores `config` as `stored_namespace` for every problem that has
/// no config there, in one statement, for a bench's archive of thousands of
/// problems whose plugins are rows the claim reads, not loaded plugins a
/// check could ask. The change counter advances by its row trigger, as for
/// every write.
#[cfg(test)]
pub(crate) async fn store_for_every_problem_unchecked<C: ConnectionTrait>(
    db: &C,
    stored_namespace: &str,
    config: &serde_json::Value,
) -> Result<(), sea_orm::DbErr> {
    db.execute_raw(sea_orm::Statement::from_sql_and_values(
        sea_orm::DbBackend::Postgres,
        "INSERT INTO plugin_config (scope, ref_id, namespace, config, secret_refs, position, \
                                    updated_at) \
         SELECT 'problem', p.id::text, $1, $2, '[]', 0, NOW() FROM problem p \
          WHERE NOT EXISTS (SELECT 1 FROM plugin_config c WHERE c.scope = 'problem' \
                              AND c.ref_id = p.id::text AND c.namespace = $1)",
        [stored_namespace.into(), config.clone().into()],
    ))
    .await
    .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `validate` answer the host cannot read is the plugin's failure.
    #[test]
    fn an_unreadable_validate_answer_is_the_plugins_failure() {
        match read_validate_answer("p", "validate", b"not json") {
            Err(AppError::PluginFailed(failure)) => {
                assert_eq!(failure.plugin_id(), "p");
                assert!(
                    failure.text().starts_with("validate: "),
                    "{}",
                    failure.text()
                );
            }
            other => panic!("expected the plugin's failure, got {other:?}"),
        }
    }

    /// A caller with exactly `permissions`.
    fn caller(permissions: &[&str]) -> crate::extractors::auth::AuthUser {
        crate::extractors::auth::AuthUser {
            user_id: 1,
            session_id: 1,
            username: "u".into(),
            roles: Vec::new(),
            permissions: permissions.iter().map(|p| p.to_string()).collect(),
        }
    }

    /// A registry holding plugin `p`, whose namespace `ns` marks `token`
    /// secret.
    fn registry_with_a_secret() -> PluginRegistry {
        let manifest = plugin_core::manifest::parse_manifest(
            r#"
            name = "p"
            version = "1.0.0"
            [config.ns]
            scopes = ["plugin"]
            [config.ns.properties.token]
            type = "string"
            secret = true
            "#,
        )
        .expect("manifest");
        let mut entry = plugin_core::registry::PluginEntry::new(
            "p".into(),
            std::path::PathBuf::from("/tmp/does-not-need-to-exist"),
            manifest,
        )
        .expect("entry");
        entry.status = plugin_core::registry::PluginStatus::Loaded;
        std::sync::Arc::new(std::sync::RwLock::new(
            [("p".to_string(), entry)].into_iter().collect(),
        ))
    }

    /// The switch decides whether a plugin runs only through its
    /// resource-scoped hooks: a plugin with none (a checker or a language,
    /// which runs wherever a problem uses it) or only global ones is not
    /// switched by it, and a plugin this replica does not know counts as
    /// switched.
    #[test]
    fn only_resource_hooks_make_a_plugin_follow_its_switch() {
        let entry = |id: &str, server: &str| {
            let manifest = plugin_core::manifest::parse_manifest(&format!(
                "name = \"{id}\"\nversion = \"1.0.0\"\n{server}"
            ))
            .expect("manifest");
            let mut entry = plugin_core::registry::PluginEntry::new(
                id.into(),
                std::path::PathBuf::from("/tmp/does-not-need-to-exist"),
                manifest,
            )
            .expect("entry");
            entry.status = plugin_core::registry::PluginStatus::Loaded;
            (id.to_string(), entry)
        };
        let server = |scope: &str| {
            format!(
                "[server]\nentry = \"p.wasm\"\n[[server.hooks]]\ntopic = \"before_submission\"\nfunction = \"f\"\n{scope}"
            )
        };
        let registry: PluginRegistry = std::sync::Arc::new(std::sync::RwLock::new(
            [
                entry("hooked", &server("")),
                entry("scoped", &server("scope = \"resource\"")),
                entry("global", &server("scope = \"global\"")),
                entry("provider", "[server]\nentry = \"p.wasm\""),
                entry("web-only", ""),
            ]
            .into_iter()
            .collect(),
        ));
        assert!(has_resource_hooks(&registry, "hooked"));
        assert!(has_resource_hooks(&registry, "scoped"));
        assert!(!has_resource_hooks(&registry, "global"));
        assert!(!has_resource_hooks(&registry, "provider"));
        assert!(!has_resource_hooks(&registry, "web-only"));
        assert!(has_resource_hooks(&registry, "unknown"));
    }

    /// A problem never reads the settings of a plugin that provides only
    /// problem types and checker formats it does not judge with; a plugin
    /// that reaches every problem (a language, a contest type, a resource
    /// hook), one that serves the problem's type or checker format, or one
    /// no replica has recorded, is read.
    #[test]
    fn a_plugin_for_other_problem_types_is_unused_by_a_problem() {
        use crate::plugin_lifecycle::{Governs, HookTopic};
        use crate::providers::{FleetProvider, Provided, Provides};
        let uses = ProblemUses {
            problem_type: "batch",
            checker_format: "exact",
        };
        let governs = |provides: Provides| Governs {
            provides,
            ..Governs::default()
        };
        let types = |keys: &[&str]| keys.iter().map(|k| k.to_string()).collect::<Vec<_>>();
        let interactive = governs(Provides {
            problem_types: types(&["communication"]),
            ..Provides::default()
        });
        let checkers = governs(Provides {
            checker_formats: types(&["exact", "tolerance"]),
            ..Provides::default()
        });
        let languages = governs(Provides {
            languages: types(&["cpp"]),
            ..Provides::default()
        });
        let mut hooked = interactive.clone();
        hooked.hooks = vec![HookTopic {
            topic: "before_submission".into(),
            scope: plugin_core::hook::HookScope::Resource,
        }];
        let mine = |id: &'static str| move |_: Provided, _: &str| FleetProvider::Plugin(id.into());

        assert!(unused_by_problem(
            "ia",
            Some(&interactive),
            uses,
            mine("ia")
        ));
        assert!(!unused_by_problem("ck", Some(&checkers), uses, mine("ck")));
        assert!(
            unused_by_problem("ck", Some(&checkers), uses, mine("other")),
            "another plugin serves the problem's checker format"
        );
        assert!(!unused_by_problem("ln", Some(&languages), uses, mine("ln")));
        assert!(!unused_by_problem("ia", Some(&hooked), uses, mine("ia")));
        assert!(!unused_by_problem(
            "cfg",
            Some(&Governs::default()),
            uses,
            mine("cfg")
        ));
        assert!(!unused_by_problem("new", None, uses, mine("new")));
    }

    #[test]
    fn a_replica_that_does_not_serve_the_published_version_shows_nothing_of_its_configs() {
        use crate::plugin_fleet::{ReplicaPluginState, ReplicaPluginStatus};
        use crate::plugin_lifecycle::PluginLifecycle;
        let registry = registry_with_a_secret();
        let config = serde_json::json!({ "token": "t", "other": "o" });
        let refs = [SecretRef {
            identity: vec![plugin_core::manifest::SecretStep::Field("token".into())],
            id: "r".into(),
        }];
        // The fleet enabled `p`; this replica reports it in `status`.
        let reporting = |status| {
            let lifecycle = PluginLifecycle::reporting(
                [(
                    "p".to_string(),
                    ReplicaPluginState {
                        status,
                        error: None,
                        generation: 1,
                        retry_in_ms: None,
                        version: None,
                    },
                )]
                .into_iter()
                .collect(),
            );
            lifecycle.set_desired("p", true);
            lifecycle
        };
        let current = reporting(ReplicaPluginStatus::Loaded);
        let served = shown(
            SchemaSource::serving(&registry, &current),
            "p",
            "ns",
            config.clone(),
            &refs,
        );
        assert!(!served.withheld);
        assert_eq!(
            served.config["token"],
            serde_json::json!({ "$secret": "r" })
        );
        assert_eq!(served.config["other"], "o");

        for status in [
            ReplicaPluginStatus::Outdated,
            ReplicaPluginStatus::Mismatched,
        ] {
            let behind = reporting(status);
            let served = shown(
                SchemaSource::serving(&registry, &behind),
                "p",
                "ns",
                config.clone(),
                &refs,
            );
            assert!(served.withheld, "{status:?}");
            assert_eq!(served.config, serde_json::Value::Null, "{status:?}");
        }
    }

    #[test]
    fn a_replica_that_does_not_serve_the_published_version_writes_none_of_its_configs() {
        use crate::plugin_fleet::{ReplicaPluginState, ReplicaPluginStatus};
        use crate::plugin_lifecycle::PluginLifecycle;
        let registry = registry_with_a_secret();
        // The fleet enabled `p`; this replica reports it in `status`.
        let reporting = |status| {
            let lifecycle = PluginLifecycle::reporting(
                [(
                    "p".to_string(),
                    ReplicaPluginState {
                        status,
                        error: None,
                        generation: 1,
                        retry_in_ms: None,
                        version: None,
                    },
                )]
                .into_iter()
                .collect(),
            );
            lifecycle.set_desired("p", true);
            lifecycle
        };
        let current = reporting(ReplicaPluginStatus::Loaded);
        assert!(
            SchemaSource::serving(&registry, &current)
                .served_here("p")
                .is_ok()
        );
        for status in [
            ReplicaPluginStatus::Outdated,
            ReplicaPluginStatus::Mismatched,
        ] {
            let behind = reporting(status);
            assert!(
                matches!(
                    SchemaSource::serving(&registry, &behind).served_here("p"),
                    Err(NotServed::Outdated(plugin)) if plugin == "p"
                ),
                "{status:?}"
            );
            assert!(
                SchemaSource::serving(&registry, &behind)
                    .served_here("other")
                    .is_ok(),
                "another plugin's configs are written as ever"
            );
        }
    }

    #[test]
    fn each_scope_is_read_by_the_permission_its_config_routes_require() {
        use broccoli_server_sdk::permissions as perm;
        let all = Readable::of(&caller(&[
            perm::PLUGIN_MANAGE,
            perm::PROBLEM_EDIT,
            perm::CONTEST_MANAGE,
        ]));
        assert_eq!(
            all,
            Readable {
                plugin: true,
                problem: true,
                contest: true
            }
        );
        let organizer = Readable::of(&caller(&[perm::CONTEST_MANAGE]));
        assert!(organizer.reads(ConfigSource::Contest));
        assert!(organizer.reads(ConfigSource::ContestProblem));
        assert!(!organizer.reads(ConfigSource::Problem));
        assert!(!organizer.reads(ConfigSource::Plugin));
        let setter = Readable::of(&caller(&[perm::PROBLEM_EDIT]));
        assert!(setter.reads(ConfigSource::Problem));
        assert!(!setter.reads(ConfigSource::Contest));
        assert!(!setter.reads(ConfigSource::ContestProblem));
        assert!(!setter.reads(ConfigSource::Plugin));
        let anyone = Readable::of(&caller(&[]));
        for source in [
            ConfigSource::ContestProblem,
            ConfigSource::Contest,
            ConfigSource::Problem,
            ConfigSource::Plugin,
        ] {
            assert!(!anyone.reads(source), "{source:?}");
        }
        assert!(
            anyone.reads(ConfigSource::Default),
            "a schema's defaults are no one's"
        );
    }

    /// A row of one scope that stores `key`.
    fn level(key: &str) -> broccoli_server_sdk::types::CascadeLevel {
        let row = serde_json::json!({ key: key });
        broccoli_server_sdk::types::CascadeLevel {
            config: row.clone(),
            stored: Some(row),
            is_default: false,
            enabled: None,
        }
    }

    /// The cascade of a contest problem where each scope sets its own
    /// field: `cp`, `c`, `p` and `g` (plugin-wide).
    fn every_scope() -> EffectiveConfig {
        use broccoli_server_sdk::types::CascadeLevels;
        EffectiveConfig {
            config: serde_json::json!({ "cp": "cp", "c": "c", "p": "p", "g": "g" }),
            source: ConfigSource::ContestProblem,
            is_enabled: true,
            fields: [
                ("cp", ConfigSource::ContestProblem),
                ("c", ConfigSource::Contest),
                ("p", ConfigSource::Problem),
                ("g", ConfigSource::Plugin),
            ]
            .into_iter()
            .map(|(k, s)| (k.to_string(), s))
            .collect(),
            levels: CascadeLevels {
                contest_problem: Some(level("cp")),
                contest: Some(level("c")),
                problem: level("p"),
                plugin: level("g"),
            },
        }
    }

    #[test]
    fn a_cascade_shows_each_role_only_the_scopes_it_reads() {
        // (role, what it reads, the scopes whose rows it sees, its fields)
        let cases = [
            (
                "admin",
                (true, true, true),
                ["cp", "c", "p", "g"].as_slice(),
            ),
            ("contest manager", (false, false, true), &["cp", "c"]),
            ("problem editor", (false, true, false), &["p"]),
            ("plugin manager", (true, false, false), &["g"]),
            ("none", (false, false, false), &[]),
        ];
        for (role, (plugin, problem, contest), shown) in cases {
            let view = cascade_view(
                every_scope(),
                Readable {
                    plugin,
                    problem,
                    contest,
                },
                None,
            );
            let levels = [
                ("cp", view.levels.contest_problem.is_some()),
                ("c", view.levels.contest.is_some()),
                ("p", view.levels.problem.is_some()),
                ("g", view.levels.plugin.is_some()),
            ];
            for (key, visible) in levels {
                assert_eq!(visible, shown.contains(&key), "{role}: the {key} row");
                assert_eq!(
                    view.config.get(key).is_some(),
                    shown.contains(&key),
                    "{role}: the {key} field"
                );
                assert_eq!(
                    view.withheld.contains(&key.to_string()),
                    !shown.contains(&key),
                    "{role}: {key} named as withheld"
                );
            }
            assert_eq!(
                view.fields.len(),
                4,
                "{role}: every field's source is named"
            );
        }
    }

    #[test]
    fn a_switched_off_row_the_caller_cannot_read_withholds_nothing() {
        let mut cascade = every_scope();
        cascade.levels.contest.as_mut().unwrap().enabled = Some(false);
        cascade.fields.insert("c".into(), ConfigSource::Plugin);
        let view = cascade_view(
            cascade,
            Readable {
                plugin: true,
                problem: true,
                contest: false,
            },
            None,
        );
        assert!(view.levels.contest.is_none());
        assert!(
            !view.withheld.contains(&"c".to_string()),
            "a switched-off row contributes nothing: {:?}",
            view.withheld
        );
    }

    #[test]
    fn a_refusal_keeps_only_a_key_of_the_plugins_own_pack() {
        let violations = vec![
            ConfigViolation::new("subtasks[0].name", "taken")
                .key("beta.config.task.nameTaken")
                .param("name", "a"),
            ConfigViolation::new("", "spoofed").key("apiError.NOT_FOUND"),
            ConfigViolation::new("", "other plugin").key("ioix.config.x"),
            ConfigViolation::new("", "no key"),
        ];
        let kinds: Vec<_> = plugin_field_errors("beta", violations)
            .into_iter()
            .map(|e| (e.message, e.kind))
            .collect();
        let plugin = |key: Option<&str>, params: &[(&str, &str)]| FieldErrorKind::Plugin {
            key: key.map(Into::into),
            params: params
                .iter()
                .map(|(k, v)| ((*k).into(), serde_json::Value::from(*v)))
                .collect(),
        };
        assert_eq!(
            kinds,
            vec![
                (
                    "taken".into(),
                    plugin(Some("beta.config.task.nameTaken"), &[("name", "a")])
                ),
                ("spoofed".into(), plugin(None, &[])),
                ("other plugin".into(), plugin(None, &[])),
                ("no key".into(), plugin(None, &[])),
            ]
        );
    }
}
