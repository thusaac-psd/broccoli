use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use common::storage::config::create_blob_store;
use dashmap::DashMap;
use tracing::{info, warn};

use crate::build_router;
use crate::config::{AppConfig, resolve_server_id};
use crate::consumers::{consume_operation_dlq, consume_operation_results};
use crate::dlq::run_stuck_job_detector;
use crate::host_funcs::context::HostFunctionSystemDeps;
use crate::manager::ServerManager;
use crate::serve::serve_with_shutdown;
use crate::state::AppState;
use crate::utils::plugin::sync_plugins;
use common::liveness::NodeRole;
use common::node_identity::{NodeClaim, NodeHeartbeat};

pub struct ServerRuntime {
    listener: tokio::net::TcpListener,
    app: axum::Router,
    addr: SocketAddr,
    dispatcher: crate::dispatcher::Dispatcher,
    /// To release this server's in-flight work after the dispatcher stops.
    db: common::db::DatabaseConnection,
    server_id: String,
    /// For shutdown: refusing and draining plugin calls, stopping the plugin
    /// lifecycle before its replica row is retired.
    state: AppState,
    /// Keeps this replica's ID claim / heartbeat alive; released in [`Self::serve`].
    node_heartbeat: Option<NodeHeartbeat>,
    _telemetry_guard: common::observability::TelemetryGuard,
}

impl ServerRuntime {
    pub async fn build(mut app_config: AppConfig) -> anyhow::Result<Self> {
        let telemetry_guard = common::observability::init_tracing(&app_config.observability);
        common::config::warn_unknown_keys(&app_config.unknown_keys);
        common::config::warn_misnamed_env_settings();

        let server_id = resolve_server_id(&app_config.server.id)?;
        app_config.server.id = server_id.clone();

        info!(server_id = %server_id, "Resolved server identity");

        let (metrics, prometheus_registry) =
            common::observability::init_metrics(&app_config.observability.otlp.service_name);

        let db_session = crate::database::app_session(&app_config.database);
        common::db::wait_until_reachable(&app_config.database.url, &db_session).await?;
        // Redis before the boot lock, so a replica waiting for it does not hold
        // up its peers' boot, and before pool sizing, which reads the fleet.
        let mq_target = common::redact::redact_url(&app_config.mq.url);
        let mq = common::boot::wait_for("Redis", &mq_target, || async {
            mq::Mq::connect(&app_config.mq.url, &app_config.mq.operation_queue_name)
                .await
                .map_err(|e| {
                    if e.is_unreachable() {
                        common::boot::Unreachable::Transient(e)
                    } else {
                        common::boot::Unreachable::Fatal(e)
                    }
                })
        })
        .await?;
        info!("MQ connected to {mq_target}");
        let redis_client = Some(Arc::new(
            redis::Client::open(app_config.mq.url.as_str()).context("Invalid mq.url")?,
        ));

        // Boot-time schema work runs on one session holding a cluster-wide
        // advisory lock, so replicas booting together serialize instead of
        // racing each other's DDL and check-then-insert seeding.
        let boot = crate::database::BootSession::acquire(
            &app_config.database.url,
            &crate::database::app_session(&app_config.database),
        )
        .await?;
        boot.migrate().await?;
        crate::seed::seed_role_permissions(boot.conn()).await?;
        crate::seed::ensure_bootstrap_admin(boot.conn(), &app_config.bootstrap).await?;

        let pools =
            crate::database::PoolSizes::for_host(&app_config, boot.conn(), &server_id).await?;
        info!(?pools, "Database pool sizes");
        let db =
            crate::database::connect_main_pool(&app_config.database.url, pools.main, &db_session)
                .await?;
        boot.release().await?;
        // The host function pool: the SQL the host builds for plugins' host
        // calls runs here, as the app role, apart from the main pool.
        let host_fn_db = crate::database::connect_host_fn_pool(
            &app_config.database.url,
            &crate::database::plugin_pool_spec(pools.host_fn, app_config.plugin.call_timeout()),
            &db_session,
        )
        .await?;
        // Raw plugin SQL: one pool per plugin, logged in as the plugin's own
        // role and sharing the plugin SQL connection budget.
        let plugin_sql = crate::plugin_db::PluginSqlPools::new(
            host_fn_db.clone(),
            &app_config.database.url,
            pools.plugin,
            app_config.plugin.call_timeout(),
            &db_session,
        );
        info!("Initialized the plugin SQL and host function DB pools");
        let blob_store =
            create_blob_store(&app_config.storage, Some(db.clone()), Some(metrics.clone()))
                .await
                .context("Failed to initialize blob storage")?;
        info!(
            "Blob storage initialized (backend: {})",
            app_config.storage.backend
        );

        let clock = crate::clock::PlatformClock::connect(&app_config.database.url)
            .await
            .context("Failed to read the database clock")?;
        // Workers reach no database: they read this clock through Redis.
        if let Some(client) = redis_client.as_deref() {
            // This server's recent log, read by the ops page from any server.
            common::node_logs::spawn_listener(
                client.clone(),
                common::liveness::NodeRole::Server,
                server_id.clone(),
            );
            clock.relay(
                client.clone(),
                common::clock::relay_key(&app_config.mq.operation_queue_name),
            );
        }

        // Claim the server ID before consuming this replica's reply stream or
        // recovering leases under it: a second live replica with the same ID
        // would eat its replies and release its in-flight rows, so it refuses
        // to start instead. The claim owns the reply stream, which therefore
        // expires with this server's liveness key; both are released on
        // graceful shutdown.
        // Created before the claim: losing the reply stream fails every waiter.
        let operation_waiters: crate::registry::OperationWaiters = Arc::new(DashMap::new());
        let node_heartbeat = match redis_client.as_deref() {
            Some(client) => {
                let started_at = clock.now();
                let payload = {
                    let server_id = server_id.clone();
                    let clock = clock.clone();
                    let hostname = hostname::get()
                        .ok()
                        .map(|h| h.to_string_lossy().into_owned());
                    move || {
                        serde_json::json!({
                            "id": server_id,
                            "started_at": started_at,
                            "last_seen": clock.now(),
                            "version": env!("CARGO_PKG_VERSION"),
                            "hostname": hostname,
                            "pid": std::process::id(),
                        })
                    }
                };
                let claim = NodeClaim::claim_at_boot(
                    client.clone(),
                    &app_config.mq.operation_queue_name,
                    NodeRole::Server,
                    &server_id,
                    payload(),
                )
                .await?;
                let waiters = operation_waiters.clone();
                let claim = claim.own_stream(
                    mq.topology().reply(&server_id),
                    mq::REPLY_STREAM_TTL,
                    move || {
                        crate::consumers::operation_result::fail_all_waiters(
                            &waiters,
                            "this server's reply stream was lost; the result cannot arrive",
                        );
                    },
                );
                Some(claim.spawn_heartbeat(payload))
            }
            None => None,
        };

        mq.check_key_types(&[(mq.topology().reply(&server_id), "stream")])
            .await
            .context("Checking this server's reply stream key")?;
        let consumer = mq.dead_letter_consumer(&server_id);
        consumer
            .ensure_groups()
            .await
            .context("Creating the dead-letter consumer group")?;
        tokio::spawn(consume_operation_dlq(db.clone(), consumer));
        info!("Operation DLQ consumer started");

        // NOTE: the stuck job detector is spawned later (after AppState is
        // built) so it can re-dispatch stuck rows via the same dispatcher
        // entry as the lease/steal scanner.

        let contest_type_registry = crate::registry::ContestTypeRegistry::default();
        let evaluator_registry = crate::registry::EvaluatorRegistry::default();
        let checker_stage_registry = crate::registry::CheckerStageRegistry::default();
        let language_resolver_registry = crate::registry::LanguageResolverRegistry::default();
        let operation_batches = crate::registry::OperationBatches::new(Some(metrics.clone()));
        let evaluate_batches = crate::registry::EvaluateBatches::new(Some(metrics.clone()));

        let batch_max_age = Duration::from_secs(app_config.batch_max_age_secs);
        let reaper_mq = mq.clone();
        let operation_waiters_for_reaper = operation_waiters.clone();
        operation_batches.spawn_reaper(batch_max_age, move |_batch_id, correlation_ids| {
            crate::services::operation_batch::release_waiters(
                &operation_waiters_for_reaper,
                correlation_ids,
            );
            for key in correlation_ids {
                let mq = reaper_mq.clone();
                let key = key.clone();
                tokio::spawn(async move {
                    let envelope = common::DlqEnvelope {
                        message_id: key.clone(),
                        message_type: common::DlqMessageType::OperationTask,
                        submission_id: None,
                        payload: serde_json::json!({ "task_id": key }),
                        error_code: common::DlqErrorCode::StuckJob,
                        error_message: "Operation batch timed out".into(),
                        retry_history: vec![],
                    };
                    if let Err(e) = mq.publish_dead_letter(&envelope).await {
                        tracing::error!(%key, error = %e, "Failed to publish stale op to DLQ");
                    }
                });
            }
        });
        evaluate_batches.spawn_reaper(batch_max_age, |_, _| {});

        tokio::spawn(consume_operation_results(
            mq.reply_inbox(&server_id),
            crate::consumers::operation_result::OutstandingCheck {
                mq: mq.clone(),
                server_id: server_id.clone(),
                interval: crate::consumers::operation_result::OUTSTANDING_CHECK_INTERVAL,
            },
            operation_waiters.clone(),
            evaluate_batches.clone(),
            metrics.clone(),
        ));
        info!("Operation result consumer started");

        let plugin_lifecycle: Arc<crate::plugin_lifecycle::PluginLifecycle> = Default::default();
        let hook_registry = crate::hooks::shared_registry_for(plugin_lifecycle.clone());
        // Only a server whose claim fiber listens hears of config changes.
        let plugin_config_cache = if app_config.server.claim_fiber_enabled {
            crate::services::plugin_config_cache::PluginConfigCache::default()
        } else {
            crate::services::plugin_config_cache::PluginConfigCache::uncached()
        };

        let worker_slots = crate::dispatcher::fanout::WorkerSlots::default();
        let judging_sessions = crate::services::judging_sessions::JudgingSessions::default();
        let hold_rules = crate::services::results_hold::HoldRules::default();
        let live = crate::services::live_events::LiveEvents::new(
            redis_client.as_deref().cloned(),
            crate::services::live_events::stream_key(&app_config.mq.operation_queue_name),
        );
        tokio::spawn(crate::services::live_events::run(live.clone(), db.clone()));
        tokio::spawn(crate::services::live_events::hear_database(
            live.clone(),
            app_config.database.url.clone(),
        ));
        if let Some(client) = &redis_client {
            worker_slots.spawn_refresh(client.clone(), app_config.mq.operation_queue_name.clone());
        }
        tokio::spawn(
            crate::consumers::operation_result::hand_back_while_none_accepting(
                worker_slots.clone(),
                operation_waiters.clone(),
                redis_client.clone(),
            ),
        );

        let manager = ServerManager::new(
            app_config.plugin.clone(),
            HostFunctionSystemDeps {
                plugin_lifecycle: plugin_lifecycle.clone(),
                plugin_sql: plugin_sql.clone(),
                host_db: host_fn_db,
                mq: Some(mq.clone()),
                operation_batches: operation_batches.clone(),
                operation_waiters: operation_waiters.clone(),
                contest_type_registry: contest_type_registry.clone(),
                evaluator_registry: evaluator_registry.clone(),
                checker_stage_registry: checker_stage_registry.clone(),
                language_resolver_registry: language_resolver_registry.clone(),
                evaluate_batches: evaluate_batches.clone(),
                blob_store: blob_store.clone(),
                hook_registry: hook_registry.clone(),
                config: app_config.clone(),
                metrics: Some(metrics.clone()),
                redis_client: redis_client.clone(),
                worker_slots: worker_slots.clone(),
                stored_blobs: Default::default(),
                plugin_config_cache: plugin_config_cache.clone(),
                judging_sessions: judging_sessions.clone(),
                live: live.clone(),
                hold_rules: hold_rules.clone(),
            },
            Some(metrics.clone()),
        )
        .context("Failed to initialize plugin manager")?;
        crate::dispatcher::fanout::spawn_admission_sizing(
            worker_slots.clone(),
            plugin_core::traits::PluginInvoker::executor(manager.as_ref())
                .admission()
                .clone(),
        );

        {
            let cleanup_db = db.clone();
            tokio::spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_secs(3600));
                loop {
                    interval.tick().await;
                    common::deadline::bounded(
                        "idempotency.cleanup",
                        common::deadline::BACKGROUND_STEP,
                        crate::middleware::idempotency::cleanup_expired_keys(&cleanup_db),
                    )
                    .await;
                    let swept = common::deadline::bounded(
                        "account_activity.sweep",
                        common::deadline::BACKGROUND_STEP,
                        crate::services::account_activity::sweep_expired(&cleanup_db),
                    )
                    .await;
                    match swept {
                        Some(Ok(0)) | None => {}
                        Some(Ok(deleted)) => {
                            tracing::info!(deleted, "Swept expired account events");
                        }
                        Some(Err(e)) => {
                            tracing::error!(error = ?e, "Failed to sweep expired account events");
                        }
                    }
                }
            });
        }

        let dispatcher_permits = crate::dispatcher::permits::DispatcherSemaphore::new(
            app_config.server.dispatcher_semaphore_enabled,
            app_config.server.dispatcher_concurrency as usize,
            app_config.server.dispatcher_admission_queue_max as usize,
        );

        let state = AppState::from(crate::state::AppStateInner {
            plugins: manager,
            db: db.clone(),
            clock,
            plugin_config_cache,
            visibility_answers: Default::default(),
            config: app_config.clone(),
            mq: mq.clone(),
            redis_client: redis_client.clone(),
            blob_store,
            registries: crate::state::RegistryState {
                contest_type_registry: contest_type_registry.clone(),
                evaluator_registry: evaluator_registry.clone(),
                checker_stage_registry: checker_stage_registry.clone(),
                language_resolver_registry: language_resolver_registry.clone(),
                operation_batches: operation_batches.clone(),
                operation_waiters: operation_waiters.clone(),
                evaluate_batches: evaluate_batches.clone(),
                hook_registry,
                judging_sessions,
                live_dispatches: Default::default(),
            },
            metrics,
            prometheus_registry,
            dispatcher_permits,
            worker_slots,
            plugin_lifecycle,
            plugin_sql,
            last_workers: Default::default(),
            shared_reads: Default::default(),
            hold_rules,
            clarification_reads: Default::default(),
            import_jobs: Default::default(),
            live,
        });

        crate::services::live_events::retire_on_live_signals(&state);
        crate::handlers::system::spawn_queue_depth_sampler(state.clone(), Duration::from_secs(5));
        crate::memory_metrics::register(
            &opentelemetry::global::meter_with_scope(
                opentelemetry::InstrumentationScope::builder(
                    app_config.observability.otlp.service_name.clone(),
                )
                .build(),
            ),
            state.shared_reads.clone(),
            state.visibility_answers.clone(),
        );

        {
            let detector_state = state.clone();
            let detector_config = app_config.mq.dlq.clone();
            tokio::spawn(async move {
                run_stuck_job_detector(detector_state, detector_config).await;
            });
            info!("Stuck job detector started");
        }

        let _failures = sync_plugins(&state).await?;
        // Converge onto plugin lifecycle changes made through any replica,
        // and retry plugins that failed to load here.
        tokio::spawn(crate::plugin_lifecycle::run(state.clone()));
        tokio::spawn(crate::plugin_lifecycle::heartbeat(state.clone()));
        tokio::spawn(crate::services::alert_channels::run(state.clone()));

        // Boot-time orphan recovery: a restart leaves this server's in-flight
        // submissions/judgements/code-runs tagged with our own `server_id`,
        // but the drivers judging them died with the old process. Release
        // them BEFORE spawning the dispatcher, whose first reclaim scan then
        // re-dispatches them: the steal sweeper with lease/steal on, the
        // released-work scan with it off. Releasing also stops them from
        // counting against this server's in-flight budget. Best-effort: a
        // failure here must not block startup.
        release_own_inflight(&db, &server_id, "Startup recovery").await;

        let dispatcher = crate::dispatcher::Dispatcher::spawn(crate::dispatcher::DispatcherDeps {
            state: state.clone(),
            server_id: server_id.clone(),
            config: app_config.server.clone(),
        });

        let shutdown_state = state.clone();
        let app = build_router(state)?;

        let addr_str = format!("{}:{}", app_config.server.host, app_config.server.port);
        let addr: SocketAddr = addr_str
            .parse()
            .with_context(|| format!("Invalid server address: {}", addr_str))?;

        info!("Server running at http://{}", addr);

        let listener = tokio::net::TcpListener::bind(addr)
            .await
            .with_context(|| format!("Failed to bind to {}", addr))?;
        {
            let state = shutdown_state.clone();
            tokio::spawn(async move { crate::plugin_lifecycle::recheck_after_start(&state).await });
        }

        Ok(Self {
            listener,
            app,
            addr,
            dispatcher,
            db,
            server_id,
            state: shutdown_state,
            node_heartbeat,
            _telemetry_guard: telemetry_guard,
        })
    }

    pub async fn serve(mut self) -> anyhow::Result<()> {
        let live = self.state.live.clone();
        let serve_result = serve_with_shutdown(self.listener, self.app, move || live.shut_down())
            .await
            .with_context(|| format!("Server runtime error at http://{}", self.addr));
        self.dispatcher.shutdown().await;
        crate::services::import_job::interrupt_own(&self.state).await;
        // From here on, plugin calls are refused (a clean error, not a call
        // that outlives the runtime).
        let gate = self.state.plugins.call_gate().cloned();
        if let Some(gate) = &gate {
            gate.close();
        }
        // The drivers of this server's in-flight work die with the process:
        // hand the work to the rest of the fleet now instead of leaving it
        // owned by a server that is gone.
        release_own_inflight(&self.db, &self.server_id, "Shutdown").await;
        crate::plugin_lifecycle::stop(&self.state).await;
        if let Err(e) = crate::plugin_fleet::retire(&self.db, &self.server_id).await {
            warn!(error = %e, "Shutdown: failed to remove this replica's plugin report");
        }
        // Calls already running bridge back into this runtime from their
        // blocking threads; let them finish before it is torn down.
        if let Some(gate) = gate
            && !gate.drain(PLUGIN_CALL_DRAIN).await
        {
            warn!(
                in_flight = gate.in_flight(),
                "Shutdown: plugin calls still running after {:?}; exiting anyway",
                PLUGIN_CALL_DRAIN
            );
        }
        // Give up the server ID last, once nothing of this replica is running.
        if let Some(heartbeat) = self.node_heartbeat.as_mut() {
            heartbeat.shutdown().await;
        }
        serve_result
    }
}

/// How long shutdown waits for running plugin calls. Inside the usual 10s
/// stop grace of container supervisors, so a normal stop is not a SIGKILL.
const PLUGIN_CALL_DRAIN: Duration = Duration::from_secs(8);

/// Requeue every in-flight unit this server owns so the fleet dispatches it
/// again (see [`crate::services::judging::release_leases`]).
async fn release_own_inflight(db: &common::db::DatabaseConnection, server_id: &str, phase: &str) {
    match crate::services::judging::release_leases(db, server_id).await {
        Ok(counts) => info!(
            server_id,
            judgements = counts.judgements,
            code_runs = counts.code_runs,
            "{phase}: requeued own in-flight work"
        ),
        Err(e) => warn!(
            server_id,
            error = %e,
            "{phase}: failed to release own in-flight work; it is recovered at this \
             server's next boot or by the stuck-job detector"
        ),
    }
}
