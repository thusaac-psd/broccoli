use std::sync::Arc;

use common::db::DatabaseConnection;
use common::storage::BlobStore;
use plugin_core::traits::PluginManager;

use crate::config::AppConfig;
use crate::dispatcher::permits::DispatcherSemaphore;
use crate::hooks::SharedHookRegistry;
use crate::registry::{
    CheckerStageRegistry, ContestTypeRegistry, EvaluateBatches, EvaluatorRegistry,
    LanguageResolverRegistry, OperationBatches, OperationWaiters,
};

#[derive(Clone)]
pub struct RegistryState {
    pub contest_type_registry: ContestTypeRegistry,
    pub evaluator_registry: EvaluatorRegistry,
    pub checker_stage_registry: CheckerStageRegistry,
    pub language_resolver_registry: LanguageResolverRegistry,
    pub operation_batches: OperationBatches,
    pub operation_waiters: OperationWaiters,
    pub evaluate_batches: EvaluateBatches,
    pub hook_registry: SharedHookRegistry,
    /// The detached judging sessions running here, the same the plugin
    /// manager's host functions start.
    pub judging_sessions: crate::services::judging_sessions::JudgingSessions,
    /// The dispatches running here, whose leases the lease refresh keeps.
    pub live_dispatches: crate::services::judging::LiveDispatches,
}

/// The server's shared state. Every request and task holds the same one:
/// cloning it is one reference count, never a copy of what it holds.
#[derive(Clone)]
pub struct AppState(Arc<AppStateInner>);

impl std::ops::Deref for AppState {
    type Target = AppStateInner;

    fn deref(&self) -> &AppStateInner {
        &self.0
    }
}

impl From<AppStateInner> for AppState {
    fn from(inner: AppStateInner) -> Self {
        Self(Arc::new(inner))
    }
}

/// What [`AppState`] holds.
#[derive(Clone)]
pub struct AppStateInner {
    pub plugins: Arc<dyn PluginManager>,
    pub db: DatabaseConnection,
    /// The platform wall clock (the database's); see [`crate::clock`].
    pub clock: crate::clock::PlatformClock,
    /// `plugin_config` point reads; see [`crate::services::plugin_config_cache`].
    pub plugin_config_cache: crate::services::plugin_config_cache::PluginConfigCache,
    /// Visibility plugin answers kept across requests; see
    /// [`crate::visibility::PluginAnswers`].
    pub visibility_answers: crate::visibility::PluginAnswers,
    pub config: AppConfig,
    /// The message queue. Required: a server never runs without it; boot
    /// waits for Redis, and the claim fiber claims nothing while it is down.
    pub mq: mq::Mq,
    pub redis_client: Option<Arc<redis::Client>>,
    pub blob_store: Arc<dyn BlobStore>,
    pub registries: RegistryState,
    pub metrics: common::metrics::Metrics,
    pub prometheus_registry: prometheus::Registry,
    pub dispatcher_permits: DispatcherSemaphore,
    /// Task slots of the live workers, refreshed from their heartbeats.
    pub worker_slots: crate::dispatcher::fanout::WorkerSlots,
    /// What this replica applied of the fleet-wide plugin desired state.
    pub plugin_lifecycle: Arc<crate::plugin_lifecycle::PluginLifecycle>,
    /// The plugins' raw SQL pools, the same the `sql` host functions use.
    pub plugin_sql: crate::plugin_db::PluginSqlPools,
    /// The worker list the system overview last read.
    pub last_workers: crate::handlers::system::LastWorkers,
    /// The answers of shared plugin reads; see
    /// [`crate::services::shared_reads`].
    pub shared_reads: crate::services::shared_reads::SharedReads,
    /// The public clarification threads of each contest, shared by its
    /// viewers; see `handlers::clarification::list_clarifications`.
    pub clarification_reads:
        crate::services::shared_reads::SharedReads<crate::handlers::clarification::PublicThreads>,
    /// This server's live updates; see [`crate::services::live_events`].
    pub live: crate::services::live_events::LiveEvents,
    /// Each contest's results hold rule as this server last read it; see
    /// [`crate::services::results_hold`].
    pub hold_rules: crate::services::results_hold::HoldRules,
    /// This server's room for import jobs; see
    /// [`crate::services::import_job`].
    pub import_jobs: crate::services::import_job::ImportJobs,
}

impl AppState {
    /// Which plugin owns each type a problem or contest has, by the fleet
    /// rule (`registry::TypeProviders`).
    pub fn type_providers(&self) -> crate::registry::TypeProviders {
        crate::registry::TypeProviders::new(
            self.registries.contest_type_registry.clone(),
            self.registries.evaluator_registry.clone(),
            self.registries.checker_stage_registry.clone(),
            self.plugin_lifecycle.clone(),
        )
    }
}

impl AppState {
    /// The `kind` keys work and requests may name: every key a plugin of the
    /// fleet recorded providing, and every one registered here. A key whose
    /// plugin is loaded nowhere or not here is still known, and refused by
    /// why it cannot run (`PluginLifecycle::key_closure`, the submit paths'
    /// `accepting_handler`), never as unknown.
    pub async fn known_keys(
        &self,
        kind: broccoli_api_types::visibility::Provided,
    ) -> crate::providers::KnownKeys {
        let mut known = self.plugin_lifecycle.recorded_keys(kind);
        known.extend(
            crate::providers::Loaded::here(&self.registries)
                .await
                .of(kind)
                .keys()
                .cloned(),
        );
        let (closed, open) = known
            .into_iter()
            .partition(|key| self.plugin_lifecycle.key_closure(kind, key).is_some());
        crate::providers::KnownKeys { open, closed }
    }

    /// The languages work may name ([`Self::known_keys`]).
    pub async fn known_languages(&self) -> crate::providers::KnownKeys {
        self.known_keys(broccoli_api_types::visibility::Provided::Language)
            .await
    }
}
