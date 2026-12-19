//! The integration app: one server in process, without workers, on its own
//! test database, with the plugins of one directory (the generic fixtures
//! under `packages/server/tests/fixtures` unless the test names another).
//! The server's `tests/integration` tree and the plugins' own tests that
//! drive a server without judging build on it.

// Tests are clients: they read the wall clock the way a contestant's machine
// does. The server itself keeps time by the platform clock.
#![allow(clippy::disallowed_methods)]

use common::db::DatabaseConnection;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use plugin_core::config::PluginConfig;
use plugin_core::error::PluginError;
use plugin_core::host::HostFunctionRegistry;
use plugin_core::i18n::I18nRegistry;
use plugin_core::manifest::PluginManifest;
use plugin_core::registry::PluginRegistry;
use plugin_core::traits::{PluginInvoker, PluginManager};
use reqwest::Client;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectOptions, Database, EntityTrait, QueryFilter, Set,
    TransactionTrait,
};
use serde_json::Value;

use common::storage::config::create_blob_store;
use server::config::{
    AppConfig, AuthConfig, BlobStoreConfig, BootstrapConfig, CorsConfig, DatabaseConfig,
    MqAppConfig, ServerConfig, SubmissionConfig,
};
use server::entity::{role, role_permission, user, user_role};
use server::manager::ServerManager;
use server::registry::{
    CheckerStageRegistry, ContestTypeRegistry, EvaluateBatches, EvaluatorRegistry,
    LanguageResolverEntry, LanguageResolverRegistry, OperationBatches, OperationWaiters,
};
use server::state::AppState;
use server::utils::plugin::sync_plugins;

static DB_COUNTER: AtomicU32 = AtomicU32::new(0);

pub use crate::{DbClock, TestResponse};
use crate::{TestDatabase, close_database_pool, create_test_database};

/// The server crate, whose `tests/fixtures` and `tests/fixtures_config` hold
/// the generic fixture plugins.
pub fn server_dir() -> PathBuf {
    crate::e2e::repo_root().join("packages/server")
}

struct TestPluginManager {
    inner: Arc<ServerManager>,
}

#[async_trait::async_trait]
impl PluginInvoker for TestPluginManager {
    fn get_registry(&self) -> &PluginRegistry {
        self.inner.get_registry()
    }

    fn get_config(&self) -> &PluginConfig {
        self.inner.get_config()
    }

    fn executor(&self) -> &plugin_core::executor::Executor {
        self.inner.executor()
    }

    fn call_gate(&self) -> Option<&plugin_core::call_gate::CallGate> {
        self.inner.call_gate()
    }

    async fn call_raw(
        &self,
        plugin_id: &str,
        func_name: &str,
        input: Vec<u8>,
        options: plugin_core::executor::CallOptions,
    ) -> Result<Vec<u8>, PluginError> {
        if plugin_id == "stand-in" && func_name == "noop" {
            return Ok(br#"{"success":true,"error_message":null}"#.to_vec());
        }

        self.inner
            .call_raw(plugin_id, func_name, input, options)
            .await
    }
}

impl PluginManager for TestPluginManager {
    fn get_host_functions(&self) -> &HostFunctionRegistry {
        self.inner.get_host_functions()
    }

    fn get_i18n_registry(&self) -> &I18nRegistry {
        self.inner.get_i18n_registry()
    }

    fn resolve(&self, manifest: &PluginManifest) -> Option<(String, Vec<String>)> {
        self.inner.resolve(manifest)
    }
}

pub mod routes {
    pub const REGISTER: &str = "/api/v1/auth/register";
    pub const LOGIN: &str = "/api/v1/auth/login";
    pub const REFRESH: &str = "/api/v1/auth/refresh";
    pub const LOGOUT: &str = "/api/v1/auth/logout";
    pub const ME: &str = "/api/v1/auth/me";
    pub const CLI_TOKEN: &str = "/api/v1/auth/cli-token";
    pub const CLI_REFRESH: &str = "/api/v1/auth/cli-refresh";
    pub const DEVICE_CODE: &str = "/api/v1/auth/device-code";
    pub const DEVICE_AUTHORIZE: &str = "/api/v1/auth/device-authorize";
    pub const DEVICE_TOKEN: &str = "/api/v1/auth/device-token";

    pub const USERS: &str = "/api/v1/users";

    pub fn user(id: i32) -> String {
        format!("/api/v1/users/{id}")
    }

    pub fn user_roles(id: i32) -> String {
        format!("/api/v1/users/{id}/roles")
    }

    pub fn user_role(id: i32, role_name: &str) -> String {
        format!("/api/v1/users/{id}/roles/{role_name}")
    }

    pub const ROLES: &str = "/api/v1/roles";

    pub fn role_permissions(role_name: &str) -> String {
        format!("/api/v1/roles/{role_name}/permissions")
    }

    pub fn role_permission(role_name: &str, permission_name: &str) -> String {
        format!("/api/v1/roles/{role_name}/permissions/{permission_name}")
    }

    pub const ADMIN_PLUGINS: &str = "/api/v1/admin/plugins";

    pub fn admin_plugin_details(id: &str) -> String {
        format!("/api/v1/admin/plugins/{id}")
    }

    pub fn admin_plugin_enable(id: &str) -> String {
        format!("/api/v1/admin/plugins/{id}/enable")
    }

    pub fn admin_plugin_disable(id: &str) -> String {
        format!("/api/v1/admin/plugins/{id}/disable")
    }

    pub fn admin_plugin_dependents(id: &str) -> String {
        format!("/api/v1/admin/plugins/{id}/dependents")
    }

    pub fn admin_plugin_reload(id: &str) -> String {
        format!("/api/v1/admin/plugins/{id}/reload")
    }

    pub const ADMIN_PLUGIN_UPLOAD: &str = "/api/v1/admin/plugins/upload";
    pub const ADMIN_PLUGIN_UPLOAD_INSPECT: &str = "/api/v1/admin/plugins/upload/inspect";

    pub fn admin_plugin_upload(id: &str) -> String {
        format!("/api/v1/admin/plugins/{id}/upload")
    }

    /// Remove `id`'s upload, expecting `expect` (`bundle_restored` or
    /// `removed`).
    pub fn admin_plugin_remove_upload(id: &str, expect: &str) -> String {
        format!("/api/v1/admin/plugins/{id}/upload?expect={expect}")
    }

    pub fn plugin_proxy(id: &str, path: &str) -> String {
        let path = path.trim_start_matches('/');
        format!("/api/v1/p/{id}/{path}")
    }

    pub fn plugin_proxy_with_query(id: &str, path: &str, query: &str) -> String {
        let path = path.trim_start_matches('/');
        format!("/api/v1/p/{id}/{path}/?{query}")
    }

    pub fn plugin_asset(id: &str, path: &str) -> String {
        let path = path.trim_start_matches('/');
        format!("/assets/{id}/{path}")
    }

    pub const PROBLEMS: &str = "/api/v1/problems";

    pub fn problem(id: i32) -> String {
        format!("/api/v1/problems/{id}")
    }

    pub fn problem_readiness(problem_id: i32) -> String {
        format!("/api/v1/problems/{problem_id}/readiness")
    }

    pub fn test_cases(problem_id: i32) -> String {
        format!("/api/v1/problems/{problem_id}/test-cases")
    }

    pub fn test_case(problem_id: i32, tc_id: i32) -> String {
        format!("/api/v1/problems/{problem_id}/test-cases/{tc_id}")
    }

    pub fn test_cases_upload(problem_id: i32) -> String {
        format!("/api/v1/problems/{problem_id}/test-cases/upload")
    }

    pub const CONTESTS: &str = "/api/v1/contests";

    pub fn contest(id: i32) -> String {
        format!("/api/v1/contests/{id}")
    }

    pub fn contest_readiness(id: i32) -> String {
        format!("/api/v1/contests/{id}/readiness")
    }

    pub fn contest_problems(id: i32) -> String {
        format!("/api/v1/contests/{id}/problems")
    }

    pub fn contest_problem(id: i32, problem_id: i32) -> String {
        format!("/api/v1/contests/{id}/problems/{problem_id}")
    }

    pub fn contest_problem_samples(id: i32, problem_id: i32) -> String {
        format!("/api/v1/contests/{id}/problems/{problem_id}/samples")
    }

    pub fn contest_problem_sample(id: i32, problem_id: i32, tc_id: i32) -> String {
        format!("/api/v1/contests/{id}/problems/{problem_id}/samples/{tc_id}")
    }

    pub fn contest_attachments(id: i32) -> String {
        format!("/api/v1/contests/{id}/attachments")
    }

    pub fn contest_attachment(id: i32, ref_id: &str) -> String {
        format!("/api/v1/contests/{id}/attachments/{ref_id}")
    }

    pub fn contest_problem_attachments(id: i32, problem_id: i32) -> String {
        format!("/api/v1/contests/{id}/problems/{problem_id}/attachments")
    }

    pub fn contest_problem_attachment(id: i32, problem_id: i32, ref_id: &str) -> String {
        format!("/api/v1/contests/{id}/problems/{problem_id}/attachments/{ref_id}")
    }

    pub fn contest_participants(id: i32) -> String {
        format!("/api/v1/contests/{id}/participants")
    }

    pub fn contest_participant(id: i32, user_id: i32) -> String {
        format!("/api/v1/contests/{id}/participants/{user_id}")
    }

    pub fn contest_problems_reorder(id: i32) -> String {
        format!("/api/v1/contests/{id}/problems/reorder")
    }

    pub fn contest_register(id: i32) -> String {
        format!("/api/v1/contests/{id}/register")
    }

    pub fn contest_my_info(id: i32) -> String {
        format!("/api/v1/contests/{id}/me")
    }

    pub fn test_cases_reorder(problem_id: i32) -> String {
        format!("/api/v1/problems/{problem_id}/test-cases/reorder")
    }

    pub const SUBMISSIONS: &str = "/api/v1/submissions";

    pub fn submission(id: i32) -> String {
        format!("/api/v1/submissions/{id}")
    }

    pub fn submission_rejudge(id: i32) -> String {
        format!("/api/v1/submissions/{id}/rejudge")
    }

    pub fn submission_judgements(id: i32) -> String {
        format!("/api/v1/submissions/{id}/judgements")
    }

    pub fn submission_judgement_apply(id: i32, judgement_id: i32) -> String {
        format!("/api/v1/submissions/{id}/judgements/{judgement_id}/apply")
    }

    pub fn submission_judgement_discard(id: i32, judgement_id: i32) -> String {
        format!("/api/v1/submissions/{id}/judgements/{judgement_id}/discard")
    }

    pub const ADMIN_FAN_OUT_SUBMISSION: &str = "/api/v1/admin/submissions/fan-out";

    pub fn problem_submissions(problem_id: i32) -> String {
        format!("/api/v1/problems/{problem_id}/submissions")
    }

    pub fn contest_submissions(contest_id: i32) -> String {
        format!("/api/v1/contests/{contest_id}/submissions")
    }

    pub fn contest_problem_submissions(contest_id: i32, problem_id: i32) -> String {
        format!("/api/v1/contests/{contest_id}/problems/{problem_id}/submissions")
    }

    pub fn problem_code_runs(problem_id: i32) -> String {
        format!("/api/v1/problems/{problem_id}/code-runs")
    }

    pub fn contest_problem_code_runs(contest_id: i32, problem_id: i32) -> String {
        format!("/api/v1/contests/{contest_id}/problems/{problem_id}/code-runs")
    }

    pub fn code_run(id: i32) -> String {
        format!("/api/v1/code-runs/{id}")
    }

    pub fn contest_clarifications(contest_id: i32) -> String {
        format!("/api/v1/contests/{contest_id}/clarifications")
    }

    pub fn contest_clarification_reply(contest_id: i32, clar_id: i32) -> String {
        format!("/api/v1/contests/{contest_id}/clarifications/{clar_id}/reply")
    }

    pub fn contest_clarification_reply_public(
        contest_id: i32,
        clar_id: i32,
        reply_id: i32,
    ) -> String {
        format!("/api/v1/contests/{contest_id}/clarifications/{clar_id}/replies/{reply_id}/public")
    }

    pub fn contest_clarification_claim(contest_id: i32, clar_id: i32) -> String {
        format!("/api/v1/contests/{contest_id}/clarifications/{clar_id}/claim")
    }

    pub fn contest_clarification_pin(contest_id: i32, clar_id: i32) -> String {
        format!("/api/v1/contests/{contest_id}/clarifications/{clar_id}/pin")
    }

    pub fn contest_clarifications_answer(contest_id: i32) -> String {
        format!("/api/v1/contests/{contest_id}/clarifications/answer")
    }

    pub fn contest_clarification_judges(contest_id: i32) -> String {
        format!("/api/v1/contests/{contest_id}/clarifications/judges")
    }

    pub fn contest_problem_judges(contest_id: i32, problem_id: i32) -> String {
        format!("/api/v1/contests/{contest_id}/clarifications/judges/{problem_id}")
    }

    pub fn contest_clarification_templates(contest_id: i32) -> String {
        format!("/api/v1/contests/{contest_id}/clarifications/templates")
    }

    pub fn contest_clarification_template(contest_id: i32, template_id: i32) -> String {
        format!("/api/v1/contests/{contest_id}/clarifications/templates/{template_id}")
    }

    pub fn contest_clarification_resolve(contest_id: i32, clar_id: i32) -> String {
        format!("/api/v1/contests/{contest_id}/clarifications/{clar_id}/resolve")
    }

    pub const DLQ: &str = "/api/v1/dlq";
    pub const DLQ_STATS: &str = "/api/v1/dlq/stats";

    pub fn dlq_message(id: i32) -> String {
        format!("/api/v1/dlq/{id}")
    }

    pub fn dlq_retry(id: i32) -> String {
        format!("/api/v1/dlq/{id}/retry")
    }

    pub fn test_cases_bulk(problem_id: i32) -> String {
        format!("/api/v1/problems/{problem_id}/test-cases/bulk")
    }

    pub fn contest_problems_bulk(contest_id: i32) -> String {
        format!("/api/v1/contests/{contest_id}/problems/bulk")
    }

    pub fn contest_participants_bulk(contest_id: i32) -> String {
        format!("/api/v1/contests/{contest_id}/participants/bulk")
    }

    pub const DLQ_BULK_RETRY: &str = "/api/v1/dlq/bulk-retry";
    pub const DLQ_BULK: &str = "/api/v1/dlq/bulk";
    pub const SUBMISSIONS_BULK_REJUDGE: &str = "/api/v1/submissions/bulk-rejudge";

    pub const SYSTEM_WORKERS: &str = "/api/v1/admin/system/workers";
    pub const SYSTEM_QUEUES: &str = "/api/v1/admin/system/queues";
    pub const SYSTEM_OVERVIEW: &str = "/api/v1/admin/system/overview";
    pub const SYSTEM_HOLDS: &str = "/api/v1/admin/system/holds";
    pub const SYSTEM_ERRORS: &str = "/api/v1/admin/system/system-errors";
    pub const SYSTEM_CLIENT_ISSUES: &str = "/api/v1/admin/system/client-issues";
    pub const SYSTEM_FLEET: &str = "/api/v1/admin/system/fleet";
    pub const SYSTEM_QUEUE: &str = "/api/v1/admin/system/queue";
    pub const SYSTEM_LOGS: &str = "/api/v1/admin/system/logs";
    pub const TELEMETRY_ISSUES: &str = "/api/v1/telemetry/issues";

    pub fn system_hold(id: i64) -> String {
        format!("/api/v1/admin/system/holds/{id}")
    }

    pub fn system_client_issue_resolve(id: i64) -> String {
        format!("/api/v1/admin/system/client-issues/{id}/resolve")
    }

    pub fn attachments(problem_id: i32) -> String {
        format!("/api/v1/problems/{problem_id}/attachments")
    }

    pub fn attachment(problem_id: i32, ref_id: &str) -> String {
        format!("/api/v1/problems/{problem_id}/attachments/{ref_id}")
    }

    pub fn additional_files(problem_id: i32) -> String {
        format!("/api/v1/problems/{problem_id}/additional-files")
    }

    pub fn additional_file(problem_id: i32, ref_id: &str) -> String {
        format!("/api/v1/problems/{problem_id}/additional-files/{ref_id}")
    }

    pub const PROBLEM_PACKAGES: &str = "/api/v1/problem-packages";

    pub fn problem_package_preview(package: &str) -> String {
        format!("/api/v1/problem-packages/{package}/preview")
    }

    pub fn import_job(id: i32) -> String {
        format!("/api/v1/import-jobs/{id}")
    }

    pub fn problem_package_import(package: &str) -> String {
        format!("/api/v1/problem-packages/{package}/import")
    }

    pub fn problem_config(problem_id: i32) -> String {
        format!("/api/v1/problems/{problem_id}/config")
    }

    pub fn problem_config_ns(problem_id: i32, plugin_id: &str, namespace: &str) -> String {
        format!("/api/v1/problems/{problem_id}/config/{plugin_id}/{namespace}")
    }

    pub fn contest_config(contest_id: i32) -> String {
        format!("/api/v1/contests/{contest_id}/config")
    }

    pub fn contest_config_ns(contest_id: i32, plugin_id: &str, namespace: &str) -> String {
        format!("/api/v1/contests/{contest_id}/config/{plugin_id}/{namespace}")
    }

    pub fn plugin_global_config(plugin_id: &str) -> String {
        format!("/api/v1/admin/plugins/{plugin_id}/config")
    }

    pub fn plugin_global_config_ns(plugin_id: &str, namespace: &str) -> String {
        format!("/api/v1/admin/plugins/{plugin_id}/config/{namespace}")
    }

    pub fn problem_enablement(problem_id: i32, plugin_id: &str) -> String {
        format!("/api/v1/problems/{problem_id}/enablement/{plugin_id}")
    }

    pub fn contest_enablement(contest_id: i32, plugin_id: &str) -> String {
        format!("/api/v1/contests/{contest_id}/enablement/{plugin_id}")
    }

    pub fn contest_problem_enablement(contest_id: i32, problem_id: i32, plugin_id: &str) -> String {
        format!("/api/v1/contests/{contest_id}/problems/{problem_id}/enablement/{plugin_id}")
    }

    pub fn plugin_global_enablement(plugin_id: &str) -> String {
        format!("/api/v1/admin/plugins/{plugin_id}/enablement")
    }

    pub fn contest_problem_config(contest_id: i32, problem_id: i32) -> String {
        format!("/api/v1/contests/{contest_id}/problems/{problem_id}/config")
    }

    pub fn contest_problem_config_ns(
        contest_id: i32,
        problem_id: i32,
        plugin_id: &str,
        namespace: &str,
    ) -> String {
        format!(
            "/api/v1/contests/{contest_id}/problems/{problem_id}/config/{plugin_id}/{namespace}"
        )
    }
}

/// The delivery loop's interval under [`SpawnOptions::manual_timers`]: a
/// year, past any test's lifetime.
const MANUAL_TIMERS_TICK_SECS: u64 = 365 * 24 * 60 * 60;

pub struct TestApp {
    pub addr: SocketAddr,
    pub client: Client,
    pub db: DatabaseConnection,
    /// The pool the host functions run the host's own SQL on: `db`, unless
    /// the app was spawned with [`SpawnOptions::own_host_db`].
    pub host_db: DatabaseConnection,
    /// A clone of the `AppState` the router was built from. Lets a test call
    /// a dispatcher-internal `pub` function directly (e.g.
    /// `dispatcher::plugin_timer::tick_once`) instead of going through HTTP.
    pub state: AppState,
    /// The test database this app runs on; pass it as
    /// [`SpawnOptions::shared_db`] to spawn another replica on it. Dropped
    /// with the last app on it.
    pub database: TestDatabase,
    /// This app's own plugin cache (`plugin.cache_dir`): replicas never
    /// share one.
    pub plugin_cache: tempfile::TempDir,
    /// The platform clock of every replica on this database, resynced when
    /// the test moves the database clock.
    platform_clocks: Arc<std::sync::Mutex<Vec<server::clock::PlatformClock>>>,
    /// Whether this app loaded the plugins; its replicas do the same.
    load_plugins: bool,
    server_handle: Option<tokio::task::JoinHandle<()>>,
    /// This replica's heartbeat, which keeps its `plugin_replica` row live
    /// as a running server's does; `None` when the test drives it itself.
    heartbeat: Option<tokio::task::JoinHandle<()>>,
    dispatcher: Option<server::dispatcher::Dispatcher>,
}

impl Drop for TestApp {
    fn drop(&mut self) {
        if let Some(handle) = self.server_handle.take() {
            handle.abort();
        }
        if let Some(heartbeat) = self.heartbeat.take() {
            heartbeat.abort();
        }
        if let Some(mut dispatcher) = self.dispatcher.take() {
            dispatcher.abort();
        }
        close_database_pool(self.db.clone());
        close_database_pool(self.host_db.clone());
    }
}

fn fixtures_dir() -> PathBuf {
    server_dir().join("tests/fixtures")
}

/// The plugins directory an app runs with: the test's own, or the shared
/// fixtures. Only an app that loads the fixtures needs their WASM built, so a
/// plugin-less app runs where the plugins were never built.
fn plugins_dir(load_plugins: bool, chosen: Option<PathBuf>, fixtures: PathBuf) -> PathBuf {
    match chosen {
        Some(dir) => dir,
        None if load_plugins => crate::require_built_plugins(fixtures),
        None => fixtures,
    }
}

#[test]
fn only_an_app_that_loads_the_fixtures_needs_them_built() {
    let unbuilt = tempfile::tempdir().unwrap();
    let plugin = unbuilt.path().join("unbuilt-plugin");
    std::fs::create_dir(&plugin).unwrap();
    std::fs::write(
        plugin.join("plugin.toml"),
        "[server]\nentry = \"target/plugin.wasm\"\n",
    )
    .unwrap();
    let fixtures = unbuilt.path().to_path_buf();

    assert_eq!(plugins_dir(false, None, fixtures.clone()), fixtures);
    let loaded = std::panic::catch_unwind(|| plugins_dir(true, None, fixtures.clone()));
    assert!(loaded.is_err(), "loading unbuilt fixtures must refuse");
}

/// Read a matching JSON snapshot without losing frames split across HTTP chunks.
pub async fn sse_snapshot(
    response: &mut reqwest::Response,
    buffer: &mut Vec<u8>,
    matches: impl Fn(&Value) -> bool,
) -> Value {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            if let Some(end) = buffer.windows(2).position(|bytes| bytes == b"\n\n") {
                let frame: Vec<_> = buffer.drain(..end + 2).collect();
                let frame = std::str::from_utf8(&frame).unwrap();
                if let Some(data) = frame.lines().find_map(|line| line.strip_prefix("data: ")) {
                    let snapshot = serde_json::from_str(data).unwrap();
                    if matches(&snapshot) {
                        return snapshot;
                    }
                }
            } else {
                buffer.extend(
                    response
                        .chunk()
                        .await
                        .unwrap()
                        .expect("SSE ended before the expected snapshot"),
                );
            }
        }
    })
    .await
    .expect("snapshot should arrive promptly")
}

/// Per-test config knobs that diverge from the default fixture in
/// `Self::spawn_internal`. Add a field here when a test needs to
/// observe a non-default `ServerConfig` value rather than copy-pasting
/// the entire fixture in the test.
#[derive(Debug, Default, Clone)]
pub struct SpawnOptions {
    /// Start with no live worker. The fixture otherwise starts with one live
    /// worker that takes work ([`worker_heartbeat`]), so the claim fiber
    /// claims; nothing refreshes the fleet afterwards, so a test changes it
    /// with `state.worker_slots.observe`.
    pub no_workers: bool,
    /// Cap on durable `Queued` rows accepted at POST time.
    /// `Some(0)` (the fixture default) disables the cap; `Some(n)`
    /// trips backpressure once depth reaches `n`. `None` keeps the
    /// fixture default (disabled).
    pub max_queued_submissions: Option<u32>,
    /// Disable the claim fiber. Required for backpressure
    /// tests that pre-stage `Queued` rows directly - otherwise the
    /// fiber drains them before the test can observe the cap.
    pub disable_claim_fiber: bool,
    /// Start the claim fiber in this integration fixture. Most
    /// handler tests assert API commit state only; claim-fiber tests
    /// opt in so the shared test database is not hammered by hundreds
    /// of background pollers during parallel integration runs.
    pub start_dispatcher: bool,
    /// Plugin timers are delivered only by the test, through
    /// `server::dispatcher::plugin_timer::tick_once`: the dispatcher's own
    /// delivery loop never ticks after it starts. A test that moves the clock
    /// past a timer and delivers it by hand needs this, or the loop can take
    /// the delivery first and still be running it when the test reads its
    /// effects.
    pub manual_timers: bool,
    /// Wire a real Redis connection into `AppState.redis_client`. The
    /// fixture defaults to `None` (no Redis), which makes
    /// `handlers::system::live_worker_ids` always return an empty set -
    /// fine for the overwhelming majority of tests, but it means any
    /// endpoint that requires a live worker heartbeat (`system:admin`
    /// `target_worker_id` overrides, `admin_fan_out_submission`) can never
    /// reach its success path under the plain fixture. A test that needs
    /// that path starts its own `testcontainers_modules::redis::Redis`
    /// (mirroring `scaling.rs`), writes a heartbeat key, and passes the
    /// container's URL here.
    pub redis_url: Option<String>,
    /// `auth.login_failure_limit`. The fixture default, `None`, turns the
    /// failed sign-in quota off, so tests that sign in with wrong passwords
    /// on purpose never trip it.
    pub login_failure_limit: Option<u32>,
    /// Cross-origin frontends the server allows (`server.cors.allow_origins`).
    pub cors_origins: Vec<String>,
    /// Overrides `PluginConfig.plugins_dir` (default: the shared
    /// `tests/fixtures`). Used to isolate a plugin whose activation is
    /// EXPECTED to fail (e.g. an unresolved host-function import from a
    /// missing permission) from the shared fixtures directory, so it does
    /// not fail every other test that loads `tests/fixtures`.
    pub plugins_dir: Option<PathBuf>,
    /// When `false` (the default), `spawn_internal` hard-asserts that every
    /// discovered plugin activated successfully - the right default, since
    /// an unexpected activation failure almost always means a fixture is
    /// broken. A test that deliberately loads a plugin whose activation
    /// cannot succeed (see `plugins_dir` above) sets this to `true` instead
    /// of weakening that assertion for everyone else.
    pub allow_plugin_activation_failures: bool,
    /// Join an existing test database instead of creating a fresh one: the
    /// spawned app is another server replica of the app whose `database` this
    /// is (same Postgres, own process-local state). See [`TestApp::spawn_replica`].
    pub shared_db: Option<TestDatabase>,
    /// Sets `plugin.uploads_enabled = false`.
    pub plugin_uploads_disabled: bool,
    /// `server.downloads_dir`: the tool downloads to serve.
    pub downloads_dir: Option<PathBuf>,
    /// Submissions and code runs per user per minute; `None` keeps the
    /// fixture default (no limit tested).
    pub rate_limit_per_minute: Option<u32>,
    /// `server.max_system_error_retries`; `None` keeps the fixture default
    /// (50). A test that owns the fate of a `SystemError` submission sets
    /// `Some(0)` so the dispatcher's retry reaper never re-judges it behind
    /// the test's back.
    pub max_system_error_retries: Option<u32>,
    /// Point the server's message queue at an address nothing listens on, as
    /// if Redis were down.
    pub mq_unreachable: bool,
    /// Leave self-registration as a fresh install has it, closed. Otherwise
    /// it is opened, since most tests create their users by registering.
    pub registration_closed: bool,
    /// Run no heartbeat for this replica: the test touches or ages its
    /// `plugin_replica` row itself. Otherwise the row stays live for as long
    /// as the app runs, as a running server's does.
    pub no_heartbeat: bool,
    /// Give the host functions a pool of their own, as production does, so
    /// a test can take the database away from them alone
    /// ([`TestApp::host_db`]).
    pub own_host_db: bool,
}

impl TestApp {
    /// This test's database clock, which the test advances instead of
    /// sleeping.
    pub fn clock(&self) -> DbClock {
        let replicas = self.platform_clocks.lock().unwrap().clone();
        DbClock::new(&self.db).following(replicas)
    }

    pub async fn spawn() -> Self {
        Self::spawn_internal(false, SpawnOptions::default()).await
    }

    pub async fn spawn_with_plugins() -> Self {
        Self::spawn_internal(true, SpawnOptions::default()).await
    }

    pub async fn spawn_with_options(options: SpawnOptions) -> Self {
        Self::spawn_internal(false, options).await
    }

    pub async fn spawn_with_plugins_and_options(options: SpawnOptions) -> Self {
        Self::spawn_internal(true, options).await
    }

    /// A plugin-less app that knows the manifests under
    /// `tests/fixtures_config`, so plugin config writes have schemas to be
    /// checked against: `test-plugin` declares namespaces at the resource
    /// scopes, `my-plugin` at the plugin scope. They are web-only, so
    /// nothing needs to be built or run.
    pub async fn spawn_with_config_schemas() -> Self {
        let app = Self::spawn().await;
        let dir = server_dir().join("tests/fixtures_config");
        let mut registry = app.state.plugins.get_registry().write().unwrap();
        for id in ["test-plugin", "my-plugin"] {
            let mut entry = plugin_core::registry::PluginEntry::from_dir(&dir.join(id))
                .expect("config fixture manifest loads");
            entry.status = plugin_core::registry::PluginStatus::Loaded;
            registry.insert(id.to_string(), entry);
        }
        drop(registry);
        app
    }

    /// Another server replica of `self`: same database, its own plugin
    /// registry, dispatcher state and HTTP listener.
    pub async fn spawn_replica(&self, mut options: SpawnOptions) -> Self {
        options.shared_db = Some(self.database.clone());
        let mut replica = Self::spawn_internal(self.load_plugins, options).await;
        let clocks = self.platform_clocks.clone();
        clocks
            .lock()
            .unwrap()
            .extend(replica.platform_clocks.lock().unwrap().drain(..));
        replica.platform_clocks = clocks;
        replica
    }

    async fn spawn_internal(load_plugins: bool, options: SpawnOptions) -> Self {
        let database = match options.shared_db.clone() {
            Some(existing) => existing,
            None => {
                let db_name = format!("test_{}", DB_COUNTER.fetch_add(1, Ordering::Relaxed));
                create_test_database(&db_name).await
            }
        };
        let db_url = database.url().to_string();
        let mut opts = ConnectOptions::new(&db_url);
        opts.max_connections(2)
            .min_connections(0)
            .idle_timeout(std::time::Duration::from_secs(2));
        let db = DatabaseConnection::from(
            Database::connect(opts)
                .await
                .expect("Failed to connect to test database"),
        );

        let host_db = if options.own_host_db {
            let mut opts = ConnectOptions::new(&db_url);
            opts.max_connections(2)
                .min_connections(0)
                .idle_timeout(std::time::Duration::from_secs(2));
            DatabaseConnection::from(
                Database::connect(opts)
                    .await
                    .expect("Failed to connect to test database"),
            )
        } else {
            db.clone()
        };

        if !options.registration_closed {
            server::services::registration::set_open(&db, true)
                .await
                .expect("open self-registration");
        }

        let blob_store = create_blob_store(&BlobStoreConfig::default(), Some(db.clone()), None)
            .await
            .expect("Failed to initialize blob store");

        // The queue the server's own MQ handle uses (health, queue depths, the
        // claim fiber's reachability check); plugin operations get no
        // publisher, as no worker runs here. Replicas share the namespace.
        let mq_url = match (&options.redis_url, options.mq_unreachable) {
            (_, true) => "redis://127.0.0.1:1".to_string(),
            (Some(url), false) => url.clone(),
            (None, false) => format!("redis://127.0.0.1:{}", crate::shared_redis_port().await),
        };
        // A test with its own Redis (`redis_url`) has it to itself and keeps
        // the default namespace; on the shared one each database gets its own.
        let mq_namespace = match options.redis_url {
            Some(_) => common::config::default_operation_queue_name(),
            None => database.name().to_string(),
        };
        let mq = mq::Mq::lazy(&mq_url, &mq_namespace).expect("valid redis url");
        let hold_rules = server::services::results_hold::HoldRules::default();
        let live = server::services::live_events::LiveEvents::new(
            Some(redis::Client::open(mq_url.as_str()).expect("valid redis url")),
            server::services::live_events::stream_key(&mq_namespace),
        );
        tokio::spawn(server::services::live_events::run(live.clone(), db.clone()));
        tokio::spawn(server::services::live_events::hear_database(
            live.clone(),
            db_url.clone(),
        ));

        let plugin_cache = crate::plugin_cache_dir();
        let mut app_config = AppConfig {
            server: ServerConfig {
                host: "127.0.0.1".to_string(),
                port: 0,
                cors: CorsConfig {
                    allow_origins: options.cors_origins.clone(),
                    max_age: 3600,
                },
                public_base_url: None,
                frontend_dist: PathBuf::from("/srv/dist"),
                downloads_dir: options.downloads_dir.clone(),
                trusted_proxies: vec![],
                // Unique per spawned app: replicas sharing a database
                // (`spawn_replica`) must report under distinct server ids.
                id: format!(
                    "test-{}-{}",
                    database.name(),
                    DB_COUNTER.fetch_add(1, Ordering::Relaxed)
                ),
                dispatcher_lease_steal_enabled: false,
                dispatcher_semaphore_enabled: false,
                dispatcher_concurrency: 1,
                dispatcher_admission_queue_max: 0,
                // 0 disables the durable Queued-depth cap so the
                // bulk of integration tests don't have to reason about
                // backpressure. Tests that exercise the cap call
                // `spawn_with_options(SpawnOptions { max_queued_submissions: ... })`.
                max_queued_submissions: Some(0),
                lease_ttl_secs: 60,
                lease_refresh_interval_secs: 10,
                steal_scan_interval_secs: 15,
                steal_batch_size: 8,
                max_dispatch_retries: 5,
                max_system_error_retries: options.max_system_error_retries.unwrap_or(50),
                cancel_primitive_enabled: false,
                // Enable the claim fiber by default so integration
                // tests that rely on the `Queued`-on-POST flow see the
                // row transition all the way to dispatch.
                claim_fiber_enabled: true,
                // The loop's first tick comes at spawn, before any plugin
                // has scheduled a timer; with manual timers its next one
                // never comes in a test's lifetime.
                plugin_timer_tick_interval_secs: if options.manual_timers {
                    MANUAL_TIMERS_TICK_SECS
                } else {
                    1
                },
                plugin_timer_batch: 64,
                plugin_timer_max_attempts: 5,
            },
            database: DatabaseConfig {
                url: db_url.clone(),
                ..Default::default()
            },
            auth: AuthConfig {
                jwt_secret: "test-secret-for-integration-tests".to_string(),
                login_failure_limit: options.login_failure_limit.unwrap_or(0),
                login_failure_window_secs: 60,
            },
            plugin: PluginConfig {
                plugins_dir: plugins_dir(load_plugins, options.plugins_dir.clone(), fixtures_dir()),
                cache_dir: plugin_cache.path().to_path_buf(),
                uploads_enabled: !options.plugin_uploads_disabled,
                ..Default::default()
            },
            submission: SubmissionConfig {
                rate_limit_per_minute: options
                    .rate_limit_per_minute
                    .unwrap_or_else(|| SubmissionConfig::default().rate_limit_per_minute),
                ..SubmissionConfig::default()
            },
            storage: BlobStoreConfig::default(),
            mq: MqAppConfig {
                url: mq_url.clone(),
                operation_queue_name: mq_namespace.clone(),
                ..Default::default()
            },
            observability: common::config::ObservabilityConfig::default(),
            batch_max_age_secs: 600,
            bootstrap: BootstrapConfig::default(),
            unknown_keys: Vec::new(),
        };

        if let Some(cap) = options.max_queued_submissions {
            app_config.server.max_queued_submissions = Some(cap);
        }
        if options.disable_claim_fiber {
            app_config.server.claim_fiber_enabled = false;
        }

        let contest_type_registry: ContestTypeRegistry = Default::default();
        let evaluator_registry: EvaluatorRegistry = Default::default();
        let checker_stage_registry: CheckerStageRegistry = Default::default();
        let language_resolver_registry: LanguageResolverRegistry = Default::default();
        let operation_batches = OperationBatches::default();
        let operation_waiters: OperationWaiters = Arc::new(dashmap::DashMap::new());
        let evaluate_batches = EvaluateBatches::default();
        let plugin_lifecycle: std::sync::Arc<server::plugin_lifecycle::PluginLifecycle> =
            Default::default();
        let hook_registry = server::hooks::shared_registry_for(plugin_lifecycle.clone());
        let judging_sessions = server::services::judging_sessions::JudgingSessions::default();
        let (test_metrics, test_prom_registry) =
            common::observability::init_metrics("broccoli-test");

        let plugin_config_cache =
            server::services::plugin_config_cache::PluginConfigCache::default();
        let plugin_sql = server::plugin_db::PluginSqlPools::new(
            db.clone(),
            &db_url,
            8,
            std::time::Duration::from_secs(30),
            &server::database::app_session(&app_config.database),
        );
        let server_plugins = ServerManager::new(
            app_config.plugin.clone(),
            server::host_funcs::context::HostFunctionSystemDeps {
                plugin_lifecycle: plugin_lifecycle.clone(),
                // Plugin SQL runs as each plugin's own role, as in production;
                // the host function pool shares the app pool.
                plugin_sql: plugin_sql.clone(),
                host_db: host_db.clone(),
                mq: None,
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
                metrics: Some(test_metrics.clone()),
                redis_client: None,
                worker_slots: Default::default(),
                stored_blobs: Default::default(),
                plugin_config_cache: plugin_config_cache.clone(),
                judging_sessions: judging_sessions.clone(),
                live: live.clone(),
                hold_rules: hold_rules.clone(),
            },
            Some(test_metrics.clone()),
        )
        .expect("Failed to initialize plugin manager");
        let plugins: Arc<dyn PluginManager> = Arc::new(TestPluginManager {
            inner: server_plugins,
        });

        if !load_plugins {
            evaluator_registry.write().await.insert(
                "standard".into(),
                server::registry::EvaluatorHandler {
                    plugin_id: "stand-in".into(),
                    functions: server::registry::EvaluatorFunctions::Direct {
                        function: "noop".into(),
                    },
                    uses_checker: true,
                    samples: broccoli_server_sdk::types::SampleCheck::StdioDiff,
                },
            );
            {
                let mut stage = checker_stage_registry.write().await;
                for fmt in ["exact", "lines", "none"] {
                    stage.insert(
                        fmt.into(),
                        server::registry::CheckerStageHandlers {
                            plugin_id: "stand-in".into(),
                            resolve_fn: "noop".into(),
                            interpret_fn: "noop".into(),
                        },
                    );
                }
            }
            // The stand-in plugin's manifest, for what the host reads from a
            // checker plugin's manifest (its default checker format).
            {
                let dir = server_dir().join("tests/fixtures_config/stand-in");
                let entry = plugin_core::registry::PluginEntry::from_dir(&dir)
                    .expect("the stand-in plugin's manifest loads");
                plugins
                    .get_registry()
                    .write()
                    .unwrap()
                    .insert("stand-in".into(), entry);
            }
            contest_type_registry.write().await.insert(
                "standard".into(),
                server::registry::ContestTypeHandlers {
                    plugin_id: "stand-in".into(),
                    submission_fn: "noop".into(),
                    code_run_fn: "noop".into(),
                    submission_admission: false,
                    follows_contest_clock: true,
                    pass_fail: false,
                },
            );
            let mut languages = language_resolver_registry.write().await;
            for (id, display_name, default_filename, extensions) in [
                ("c", "C", "main.c", vec!["c".to_string()]),
                (
                    "cpp",
                    "C++",
                    "main.cpp",
                    vec!["cpp".to_string(), "cc".to_string(), "cxx".to_string()],
                ),
                ("java", "Java", "Main.java", vec!["java".to_string()]),
                ("python3", "Python 3", "main.py", vec!["py".to_string()]),
            ] {
                languages.insert(
                    id.to_string(),
                    LanguageResolverEntry {
                        plugin_id: "stand-in".into(),
                        function_name: "noop".into(),
                        display_name: display_name.into(),
                        default_filename: default_filename.into(),
                        extensions,
                        template: String::new(),
                    },
                );
            }
        }

        let redis_client = options
            .redis_url
            .as_ref()
            .map(|url| Arc::new(redis::Client::open(url.clone()).expect("valid redis url")));

        let clock = server::clock::PlatformClock::connect(&db_url)
            .await
            .expect("read the database clock");
        let state = AppState::from(server::state::AppStateInner {
            plugins,
            db: db.clone(),
            clock: clock.clone(),
            plugin_config_cache,
            visibility_answers: Default::default(),
            config: app_config,
            mq,
            redis_client,
            blob_store,
            registries: server::state::RegistryState {
                contest_type_registry,
                evaluator_registry,
                checker_stage_registry,
                language_resolver_registry,
                operation_batches,
                operation_waiters,
                evaluate_batches,
                hook_registry,
                judging_sessions,
                live_dispatches: Default::default(),
            },
            metrics: test_metrics.clone(),
            prometheus_registry: test_prom_registry.clone(),
            dispatcher_permits: server::dispatcher::permits::DispatcherSemaphore::default(),
            worker_slots: Default::default(),
            plugin_lifecycle,
            plugin_sql,
            last_workers: Default::default(),
            shared_reads: Default::default(),
            hold_rules,
            clarification_reads: Default::default(),
            import_jobs: Default::default(),
            live,
        });
        if !options.no_workers {
            state
                .worker_slots
                .observe(&[worker_heartbeat(common::worker::Intake::Accepting)], 1);
        }
        server::services::live_events::retire_on_live_signals(&state);
        let dispatcher = options.start_dispatcher.then(|| {
            server::dispatcher::Dispatcher::spawn(server::dispatcher::DispatcherDeps {
                state: state.clone(),
                server_id: "integration-test-server".to_string(),
                config: state.config.server.clone(),
            })
        });
        if load_plugins {
            let failures = sync_plugins(&state).await.expect("Failed to sync plugins");
            if !options.allow_plugin_activation_failures {
                assert!(
                    failures.is_empty(),
                    "Plugin activations failed: {}",
                    failures
                        .iter()
                        .map(|f| format!("{}: {}", f.plugin_id, f.error))
                        .collect::<Vec<_>>()
                        .join("; ")
                );
            }
            // Contests require a registered contest type. When the loaded
            // plugins register none (visibility fixtures, for example), give
            // the harness the same stub "standard" type the plugin-less spawn
            // has, so `create_contest` works the same in both.
            let mut contest_types = state.registries.contest_type_registry.write().await;
            if contest_types.is_empty() {
                contest_types.insert(
                    "standard".into(),
                    server::registry::ContestTypeHandlers {
                        plugin_id: "stand-in".into(),
                        submission_fn: "noop".into(),
                        code_run_fn: "noop".into(),
                        submission_admission: false,
                        follows_contest_clock: true,
                        pass_fail: false,
                    },
                );
            }
        }

        let heartbeat = (!options.no_heartbeat)
            .then(|| tokio::spawn(server::plugin_lifecycle::heartbeat(state.clone())));
        let state_for_app = state.clone();
        let app = server::build_router(state).expect("router");

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("Failed to bind to random port");
        let addr = listener.local_addr().unwrap();

        let server_handle = tokio::spawn(async move {
            server::serve::serve_with_graceful_shutdown(
                listener,
                app,
                server::serve::pending_shutdown_signal(),
            )
            .await
            .unwrap();
        });

        Self {
            addr,
            client: Client::builder()
                .no_proxy()
                .cookie_store(true)
                .build()
                .expect("Failed to build reqwest client"),
            db,
            host_db,
            state: state_for_app,
            database,
            plugin_cache,
            server_handle: Some(server_handle),
            heartbeat,
            dispatcher,
            platform_clocks: Arc::new(std::sync::Mutex::new(vec![clock])),
            load_plugins,
        }
    }

    /// Waits until a session of this app's database is listening for claim
    /// notifications.
    pub async fn wait_until_claim_listening(&self) {
        use sea_orm::{ConnectionTrait, DbBackend, Statement};
        let sql = format!(
            "SELECT COUNT(*)::bigint AS n FROM pg_stat_activity \
             WHERE datname = current_database() AND query ILIKE 'LISTEN%{}%'",
            server::services::judging::CLAIM_CHANNEL
        );
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            loop {
                let row = self
                    .db
                    .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.clone()))
                    .await
                    .unwrap()
                    .unwrap();
                if row.try_get::<i64>("", "n").unwrap() > 0 {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the claim fiber listens");
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    pub async fn post_with_token(&self, path: &str, body: &Value, token: &str) -> TestResponse {
        let res = self
            .client
            .post(self.url(path))
            .header("Authorization", format!("Bearer {token}"))
            .json(body)
            .send()
            .await
            .expect("Failed to send POST request");

        TestResponse::from_response(res).await
    }

    pub async fn post_without_token(&self, path: &str, body: &Value) -> TestResponse {
        let res = self
            .client
            .post(self.url(path))
            .json(body)
            .send()
            .await
            .expect("Failed to send POST request");

        TestResponse::from_response(res).await
    }

    pub async fn get_with_token(&self, path: &str, token: &str) -> TestResponse {
        let res = self
            .client
            .get(self.url(path))
            .header("Authorization", format!("Bearer {token}"))
            .send()
            .await
            .expect("Failed to send GET request");

        TestResponse::from_response(res).await
    }

    pub async fn get_without_token(&self, path: &str) -> TestResponse {
        let res = self
            .client
            .get(self.url(path))
            .send()
            .await
            .expect("Failed to send GET request");

        TestResponse::from_response(res).await
    }

    pub async fn patch_with_token(&self, path: &str, body: &Value, token: &str) -> TestResponse {
        let res = self
            .client
            .patch(self.url(path))
            .header("Authorization", format!("Bearer {token}"))
            .json(body)
            .send()
            .await
            .expect("Failed to send PATCH request");

        TestResponse::from_response(res).await
    }

    pub async fn put_with_token(&self, path: &str, body: &Value, token: &str) -> TestResponse {
        let res = self
            .client
            .put(self.url(path))
            .header("Authorization", format!("Bearer {token}"))
            .json(body)
            .send()
            .await
            .expect("Failed to send PUT request");

        TestResponse::from_response(res).await
    }

    pub async fn delete_with_token(&self, path: &str, token: &str) -> TestResponse {
        let res = self
            .client
            .delete(self.url(path))
            .header("Authorization", format!("Bearer {token}"))
            .send()
            .await
            .expect("Failed to send DELETE request");

        TestResponse::from_response(res).await
    }

    pub async fn delete_with_body_and_token(
        &self,
        path: &str,
        body: &Value,
        token: &str,
    ) -> TestResponse {
        let res = self
            .client
            .delete(self.url(path))
            .header("Authorization", format!("Bearer {token}"))
            .json(body)
            .send()
            .await
            .expect("Failed to send DELETE request with body");

        TestResponse::from_response(res).await
    }

    /// POST a plugin archive as the `plugin` form field, after the text
    /// `fields`.
    pub async fn post_plugin_archive(
        &self,
        path: &str,
        archive: Vec<u8>,
        fields: &[(&str, &str)],
        token: &str,
    ) -> TestResponse {
        let part = reqwest::multipart::Part::bytes(archive)
            .file_name("plugin.tar.gz")
            .mime_str("application/gzip")
            .expect("Failed to set MIME type");
        let mut form = reqwest::multipart::Form::new();
        for (name, value) in fields {
            form = form.text(name.to_string(), value.to_string());
        }
        let res = self
            .client
            .post(self.url(path))
            .header("Authorization", format!("Bearer {token}"))
            .multipart(form.part("plugin", part))
            .send()
            .await
            .expect("Failed to send plugin archive");
        TestResponse::from_response(res).await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn upload_with_token(
        &self,
        path: &str,
        file_name: &str,
        file_bytes: Vec<u8>,
        input_format: Option<&str>,
        output_format: Option<&str>,
        strategy: Option<&str>,
        token: &str,
    ) -> TestResponse {
        let part = reqwest::multipart::Part::bytes(file_bytes)
            .file_name(file_name.to_string())
            .mime_str("application/zip")
            .expect("Failed to set MIME type");
        let mut form = reqwest::multipart::Form::new().part("file", part);
        if let Some(input_format) = input_format {
            form = form.text("input_format", input_format.to_string());
        }
        if let Some(output_format) = output_format {
            form = form.text("output_format", output_format.to_string());
        }
        if let Some(s) = strategy {
            form = form.text("strategy", s.to_string());
        }

        let res = self
            .client
            .post(self.url(path))
            .header("Authorization", format!("Bearer {token}"))
            .multipart(form)
            .send()
            .await
            .expect("Failed to send multipart upload request");

        let started = TestResponse::from_response(res).await;
        self.settle_import(started, token).await
    }

    /// What the import `started` (a request's answer) ends with: the answer
    /// itself unless it started a job (202), else the job's once it ends
    /// ([`TestResponse::of_import_job`]).
    pub async fn settle_import(&self, started: TestResponse, token: &str) -> TestResponse {
        if started.status != 202 {
            return started;
        }
        let id = started.id();
        self.state
            .import_jobs
            .ended(&self.state, id)
            .await
            .expect("the import job ends");
        let job = self
            .get_with_token(&format!("/api/v1/import-jobs/{id}"), token)
            .await;
        assert_eq!(job.status, 200, "{}", job.text);
        TestResponse::of_import_job(&job.body)
    }

    pub async fn create_authenticated_user(&self, username: &str, password: &str) -> String {
        let body = serde_json::json!({
            "username": username,
            "password": password,
        });

        let reg = self.post_without_token(routes::REGISTER, &body).await;
        assert_eq!(reg.status, 201, "Registration failed: {}", reg.text);

        let res = self.post_without_token(routes::LOGIN, &body).await;
        assert_eq!(res.status, 200, "Login failed: {}", res.text);

        res.body["token"]
            .as_str()
            .expect("Login response should contain a token")
            .to_string()
    }

    pub async fn create_problem(&self, token: &str, title: &str) -> i32 {
        let res = self
            .post_with_token(
                routes::PROBLEMS,
                &serde_json::json!({
                    "title": title,
                    "content": "## Description\nSolve this.",
                    "time_limit": 1000,
                    "memory_limit": 262144,
                    "problem_type": "standard",
                    "default_contest_type": "standard",
                    "checker_format": "exact",
                    // Public so a contestant can read/submit to the standalone
                    // problem; `decide_standalone_problem_access` (correctly) hides
                    // non-public problems. Tests that specifically exercise the
                    // hiding behavior use `create_hidden_problem` instead.
                    "is_public": true,
                }),
                token,
            )
            .await;
        assert_eq!(res.status, 201, "create_problem failed: {}", res.text);
        res.id()
    }

    /// Insert a public, standalone-submittable problem directly via the DB.
    ///
    /// [`Self::create_problem`] goes through the real HTTP handler, which
    /// validates `problem_type`/`checker_format` against the in-memory
    /// evaluator registry. That registry is only seeded with the `"stand-in"`
    /// noop handlers under plain `TestApp::spawn()`; `spawn_with_plugins()`
    /// leaves it empty, so `create_problem` would 400 there. Tests that need
    /// only the problem's existence and `is_public` flag use this instead.
    pub async fn insert_public_problem(&self, title: &str) -> i32 {
        use sea_orm::{ActiveModelTrait, Set};
        use server::entity::problem;

        let now = chrono::Utc::now();
        let problem = problem::ActiveModel {
            title: Set(title.into()),
            content: Set("## Description\nSolve this.".into()),
            time_limit: Set(1000),
            memory_limit: Set(262144),
            problem_type: Set("standard".into()),
            checker_format: Set("exact".into()),
            default_contest_type: Set("standard".into()),
            show_test_details: Set(false),
            is_public: Set(true),
            submission_format: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
            deleted_at: Set(None),
            ..Default::default()
        }
        .insert(&self.db)
        .await
        .expect("insert public problem");
        problem.id
    }

    /// Like [`Self::create_problem`] but non-public, for tests that assert a
    /// contestant cannot reach a hidden/unreleased problem.
    pub async fn create_hidden_problem(&self, token: &str, title: &str) -> i32 {
        let res = self
            .post_with_token(
                routes::PROBLEMS,
                &serde_json::json!({
                    "title": title,
                    "content": "## Description\nSolve this.",
                    "time_limit": 1000,
                    "memory_limit": 262144,
                    "problem_type": "standard",
                    "default_contest_type": "standard",
                    "checker_format": "exact",
                    "is_public": false,
                }),
                token,
            )
            .await;
        assert_eq!(
            res.status, 201,
            "create_hidden_problem failed: {}",
            res.text
        );
        res.id()
    }

    pub async fn create_test_case(&self, problem_id: i32, token: &str) -> i32 {
        let res = self
            .post_with_token(
                &routes::test_cases(problem_id),
                &serde_json::json!({
                    "input": "5\n1 2 3 4 5",
                    "expected_output": "15",
                    "score": 10,
                    "is_sample": true,
                }),
                token,
            )
            .await;
        assert_eq!(res.status, 201, "create_test_case failed: {}", res.text);
        res.id()
    }

    pub async fn create_contest(
        &self,
        token: &str,
        title: &str,
        is_public: bool,
        submissions_visible: bool,
    ) -> i32 {
        let res = self
            .post_with_token(
                routes::CONTESTS,
                &serde_json::json!({
                    "title": title,
                    "description": "Contest description",
                    "activate_time": "2020-01-01T00:00:00Z",
                    "start_time": "2020-01-01T00:00:00Z",
                    "end_time": "2099-01-02T00:00:00Z",
                    "is_public": is_public,
                    "submissions_visible": submissions_visible,
                    "contest_type": "standard",
                }),
                token,
            )
            .await;
        assert_eq!(res.status, 201, "create_contest failed: {}", res.text);
        res.id()
    }

    pub async fn create_submission(
        &self,
        problem_id: i32,
        token: &str,
        language: &str,
        code: &str,
    ) -> i32 {
        let filename = match language {
            "cpp" => "main.cpp",
            "c" => "main.c",
            "java" => "Main.java",
            "python3" => "solution.py",
            "javascript" => "solution.js",
            _ => "main.txt",
        };
        let res = self
            .post_with_token(
                &routes::problem_submissions(problem_id),
                &serde_json::json!({
                    "files": [{"filename": filename, "content": code}],
                    "language": language,
                }),
                token,
            )
            .await;
        assert_eq!(res.status, 201, "create_submission failed: {}", res.text);
        res.id()
    }

    /// Inserts `new` with its first judgement, as the submit handlers do.
    pub async fn insert_submission(
        &self,
        new: server::entity::submission::ActiveModel,
    ) -> server::entity::submission::Model {
        let txn = self.db.begin().await.expect("begin");
        let (sub, _) = server::services::judging::create_submission(&txn, new)
            .await
            .expect("insert submission");
        txn.commit().await.expect("commit");
        sub
    }

    /// The submission's current judgement.
    pub async fn current_judgement(
        &self,
        submission_id: i32,
    ) -> server::entity::submission_judgement::Model {
        use server::entity::submission_judgement;
        submission_judgement::Entity::find()
            .filter(submission_judgement::Column::SubmissionId.eq(submission_id))
            .filter(submission_judgement::Column::IsCurrent.eq(true))
            .one(&self.db)
            .await
            .expect("query judgement")
            .expect("current judgement")
    }

    /// Puts a submission's current judgement in flight as `owner` would have
    /// left it: `status`, owned, with the given lease stamps. The submission
    /// cache follows.
    pub async fn put_in_flight(
        &self,
        submission_id: i32,
        status: common::SubmissionStatus,
        owner: &str,
        lease_heartbeat_at: Option<chrono::DateTime<chrono::Utc>>,
        leased_at: Option<chrono::DateTime<chrono::Utc>>,
    ) {
        use sea_orm::sea_query::Expr;
        use server::entity::{submission, submission_judgement};
        submission_judgement::Entity::update_many()
            .col_expr(
                submission_judgement::Column::Status,
                Expr::value(status.to_string()),
            )
            .col_expr(
                submission_judgement::Column::OwnerServerId,
                Expr::value(Some(owner.to_string())),
            )
            .col_expr(
                submission_judgement::Column::LeaseHeartbeatAt,
                Expr::value(lease_heartbeat_at),
            )
            .col_expr(
                submission_judgement::Column::LeasedAt,
                Expr::value(leased_at),
            )
            .filter(submission_judgement::Column::SubmissionId.eq(submission_id))
            .filter(submission_judgement::Column::IsCurrent.eq(true))
            .exec(&self.db)
            .await
            .expect("put judgement in flight");
        submission::Entity::update_many()
            .col_expr(submission::Column::Status, Expr::value(status.to_string()))
            .filter(submission::Column::Id.eq(submission_id))
            .exec(&self.db)
            .await
            .expect("put submission in flight");
    }

    pub async fn add_problem_to_contest(&self, contest_id: i32, problem_id: i32, token: &str) {
        let res = self
            .post_with_token(
                &routes::contest_problems(contest_id),
                &serde_json::json!({
                    "problem_id": problem_id,
                    "label": "A",
                }),
                token,
            )
            .await;
        assert_eq!(
            res.status, 201,
            "add_problem_to_contest failed: {}",
            res.text
        );
    }

    pub async fn register_for_contest(&self, contest_id: i32, token: &str) {
        let res = self
            .post_with_token(
                &routes::contest_register(contest_id),
                &serde_json::json!({}),
                token,
            )
            .await;
        assert_eq!(res.status, 201, "register_for_contest failed: {}", res.text);
    }

    pub async fn upload_attachment(
        &self,
        problem_id: i32,
        file_name: &str,
        file_bytes: Vec<u8>,
        path: Option<&str>,
        token: &str,
    ) -> TestResponse {
        let part = reqwest::multipart::Part::bytes(file_bytes)
            .file_name(file_name.to_string())
            .mime_str("application/octet-stream")
            .expect("Failed to set MIME type");
        let mut form = reqwest::multipart::Form::new().part("file", part);
        if let Some(p) = path {
            form = form.text("path", p.to_string());
        }

        let res = self
            .client
            .post(self.url(&routes::attachments(problem_id)))
            .header("Authorization", format!("Bearer {token}"))
            .multipart(form)
            .send()
            .await
            .expect("Failed to send attachment upload request");

        TestResponse::from_response(res).await
    }

    pub async fn upload_contest_attachment(
        &self,
        contest_id: i32,
        file_name: &str,
        file_bytes: Vec<u8>,
        token: &str,
    ) -> TestResponse {
        let part = reqwest::multipart::Part::bytes(file_bytes)
            .file_name(file_name.to_string())
            .mime_str("application/octet-stream")
            .expect("Failed to set MIME type");
        let form = reqwest::multipart::Form::new().part("file", part);

        let res = self
            .client
            .post(self.url(&routes::contest_attachments(contest_id)))
            .header("Authorization", format!("Bearer {token}"))
            .multipart(form)
            .send()
            .await
            .expect("Failed to send contest attachment upload request");

        TestResponse::from_response(res).await
    }

    pub async fn upload_additional_file(
        &self,
        problem_id: i32,
        file_name: &str,
        file_bytes: Vec<u8>,
        language: &str,
        token: &str,
    ) -> TestResponse {
        let part = reqwest::multipart::Part::bytes(file_bytes)
            .file_name(file_name.to_string())
            .mime_str("application/octet-stream")
            .expect("Failed to set MIME type");
        let form = reqwest::multipart::Form::new()
            .part("file", part)
            .text("language", language.to_string());

        let res = self
            .client
            .post(self.url(&routes::additional_files(problem_id)))
            .header("Authorization", format!("Bearer {token}"))
            .multipart(form)
            .send()
            .await
            .expect("Failed to send additional file upload request");

        TestResponse::from_response(res).await
    }

    pub async fn download_raw(&self, path: &str, token: &str) -> reqwest::Response {
        self.client
            .get(self.url(path))
            .header("Authorization", format!("Bearer {token}"))
            .send()
            .await
            .expect("Failed to send download request")
    }

    pub async fn create_user_with_role(
        &self,
        username: &str,
        password: &str,
        role: &str,
    ) -> String {
        let body = serde_json::json!({
            "username": username,
            "password": password,
        });

        let reg = self.post_without_token(routes::REGISTER, &body).await;
        assert_eq!(reg.status, 201, "Registration failed: {}", reg.text);

        let db_user = user::Entity::find()
            .filter(user::Column::Username.eq(username))
            .one(&self.db)
            .await
            .expect("DB query failed")
            .expect("User not found after registration");

        let txn = self.db.begin().await.expect("Failed to begin transaction");

        user_role::Entity::delete_many()
            .filter(user_role::Column::UserId.eq(db_user.id))
            .exec(&txn)
            .await
            .expect("Failed to clear existing user roles");

        user_role::ActiveModel {
            user_id: Set(db_user.id),
            role: Set(role.to_string()),
        }
        .insert(&txn)
        .await
        .expect("Failed to update user role");

        txn.commit().await.expect("Failed to commit transaction");

        let res = self.post_without_token(routes::LOGIN, &body).await;
        assert_eq!(res.status, 200, "Login failed: {}", res.text);

        res.body["token"]
            .as_str()
            .expect("Login response should contain a token")
            .to_string()
    }

    /// Creates a user and a brand-new role carrying EXACTLY the given
    /// permissions - not one of the seeded `DEFAULT_MAPPINGS` roles ("admin",
    /// "problem_setter", "contestant"), which each bundle several permissions
    /// together. Use this when a test needs to isolate ONE permission's
    /// effect from another that a stock role would always grant alongside it
    /// (e.g. `admin` holds both `contest:manage` and `submission:view_all`,
    /// so it cannot tell apart which one a given bypass actually checks).
    pub async fn create_user_with_permissions(
        &self,
        username: &str,
        password: &str,
        permissions: &[&str],
    ) -> String {
        let role_name = format!("{username}_role");
        role::ActiveModel {
            name: Set(role_name.clone()),
        }
        .insert(&self.db)
        .await
        .expect("Failed to insert custom role");

        for permission in permissions {
            role_permission::ActiveModel {
                role: Set(role_name.clone()),
                permission: Set(permission.to_string()),
            }
            .insert(&self.db)
            .await
            .expect("Failed to insert custom role permission");
        }

        self.create_user_with_role(username, password, &role_name)
            .await
    }
}

/// The heartbeat of a live worker with `intake`, for a test to show the
/// server a fleet (`state.worker_slots.observe`).
pub fn worker_heartbeat(intake: common::worker::Intake) -> common::worker::HeartbeatPayload {
    common::worker::HeartbeatPayload {
        id: "w".into(),
        started_at: chrono::Utc::now(),
        last_seen: chrono::Utc::now(),
        in_flight: 0,
        max_concurrency: Some(1),
        fairness_mode: "unknown".into(),
        sandbox_backend: "test".into(),
        version: "test".into(),
        hostname: None,
        ip_addresses: Vec::new(),
        os: None,
        arch: None,
        cpu_count: None,
        pid: None,
        intake,
        database_connections: 0,
    }
}

/// The real problem ids visible to `token` in the contest's problem list -
/// the ONE HTTP path (`list_contest_problems`) that calls
/// `kernel.fetch_visible_batch`, i.e. the one path that actually proves the
/// host asked the plugin's `decide_visibility` and honoured the answer. A
/// denied problem is OMITTED from the response array entirely (no
/// placeholder), so absence from this list IS the denial signal.
pub async fn visible_problem_ids(app: &TestApp, contest_id: i32, token: &str) -> Vec<i64> {
    let res = app
        .get_with_token(&routes::contest_problems(contest_id), token)
        .await;
    assert_eq!(
        res.status, 200,
        "list_contest_problems failed: {}",
        res.text
    );
    res.body
        .as_array()
        .expect("contest problems response should be an array")
        .iter()
        .map(|p| {
            p["problem_id"]
                .as_i64()
                .expect("each entry should carry problem_id")
        })
        .collect()
}
