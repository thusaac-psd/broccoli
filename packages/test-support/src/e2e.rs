//! The end-to-end harness: a server and its workers in process, booted on
//! the shared Postgres and Redis containers with a plugin set and a sandbox
//! backend the test chooses, and driven through the HTTP API.
//!
//! The harness names no plugin. A test hands it the plugin directories to
//! load ([`PluginSet`]) and the identifiers its helpers create problems,
//! contests and submissions with ([`JudgingProfile`]). A plugin's own
//! end-to-end tests live next to the plugin (`plugins/<plugin>/e2e`) and
//! name the plugins they need there; the server's tests load either no
//! plugin, with the stand-in registrations of [`JudgingProfile::stand_in`],
//! or the generic fixture plugins under `packages/server/tests/fixtures`.
//!
//! Set `E2E_SERVER_URL` (and `E2E_DATABASE_URL`) to run the same tests
//! against a running stack instead; that stack's plugin set is its own.

// Tests are clients: they read the wall clock the way a contestant's machine
// does. The server itself keeps time by the platform clock.
#![allow(clippy::disallowed_methods)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use common::db::DatabaseConnection;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use common::worker::Executor;
use plugin_core::config::PluginConfig;
use reqwest::Client;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectOptions, Database, EntityTrait, QueryFilter, Set,
    TransactionTrait,
};
use serde_json::Value;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use worker::consumer::Settlement;
use worker::models::operation::OperationTaskExecutor;
use worker::models::operation::executor::{PlatformTools, derived_tools_dir};
use worker::models::operation::sandbox::BOX_SYSTEM_DIRS;
use worker::models::operation::sandbox::isolate::IsolateSandboxManager;
use worker::models::operation::sandbox::mock::MockSandboxManager;

use server::config::{
    AppConfig, AuthConfig, BlobStoreConfig, BootstrapConfig, CorsConfig, DatabaseConfig,
    MqAppConfig, ServerConfig, SubmissionConfig,
};
use server::consumers::consume_operation_results;
use server::entity::{role, role_permission, user, user_role};
use server::manager::ServerManager;
use server::registry::{
    CheckerStageRegistry, ContestTypeRegistry, EvaluateBatches, EvaluatorRegistry,
    LanguageResolverRegistry, OperationBatches, OperationWaiters,
};
use server::state::AppState;
use server::utils::plugin::sync_plugins;

use crate::{
    TestDatabase, TestResponse, close_database_pool, create_test_database, shared_redis_port,
};

static TEST_COUNTER: AtomicU32 = AtomicU32::new(0);

/// The repository root, two levels above this crate.
pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repository root")
}

// ---------------------------------------------------------------------------
// Sandbox backend
// ---------------------------------------------------------------------------

/// Whether a program at `path` on this host runs in a sandbox box: it and
/// every symlink on the way to it lie in the host directories a box sees
/// ([`BOX_SYSTEM_DIRS`]), since the box resolves the links itself.
pub fn runs_in_a_box(path: &Path) -> bool {
    let seen = |path: &Path| BOX_SYSTEM_DIRS.iter().any(|dir| path.starts_with(dir));
    let mut path = path.to_path_buf();
    for _ in 0..40 {
        if !seen(&path) {
            return false;
        }
        match std::fs::read_link(&path) {
            Ok(target) => {
                path = match path.parent() {
                    Some(parent) => parent.join(target),
                    None => target,
                }
            }
            Err(_) => return path.exists(),
        }
    }
    false
}

/// The sandbox the in-process workers judge in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SandboxBackend {
    /// Runs each step as a plain child process: no limits are enforced.
    Mock,
    /// The isolate sandbox, as production judges.
    Isolate,
}

impl SandboxBackend {
    /// `E2E_SANDBOX_BACKEND`: `mock` selects [`Self::Mock`], any other value
    /// [`Self::Isolate`]; unset, isolate on Linux and the mock elsewhere.
    pub fn from_env() -> Self {
        match std::env::var("E2E_SANDBOX_BACKEND") {
            Ok(backend) if backend.eq_ignore_ascii_case("mock") => Self::Mock,
            Ok(_) => Self::Isolate,
            Err(_) if cfg!(target_os = "linux") => Self::Isolate,
            Err(_) => Self::Mock,
        }
    }

    /// The host's box ids, taken as a worker takes them:
    /// `BROCCOLI__WORKER__BOX_ID_LOCK_DIR` and `BROCCOLI__WORKER__ISOLATE_CONFIG`
    /// set them as they set a worker's `[worker] box_id_lock_dir` and
    /// `isolate_config` (see [`Self::box_ids_at`]).
    fn box_ids(self) -> Arc<worker::models::operation::handler::BoxIds> {
        static REPORTED: std::sync::Once = std::sync::Once::new();
        REPORTED.call_once(|| {
            let chosen_by = std::env::var("E2E_SANDBOX_BACKEND")
                .map_or_else(|_| "unset".to_string(), |value| format!("{value:?}"));
            eprintln!(
                "e2e: the in-process workers judge on the {self:?} sandbox \
                 (E2E_SANDBOX_BACKEND is {chosen_by})"
            );
        });
        let lock_dir = std::env::var_os("BROCCOLI__WORKER__BOX_ID_LOCK_DIR").map(PathBuf::from);
        let isolate_config = std::env::var("BROCCOLI__WORKER__ISOLATE_CONFIG")
            .unwrap_or_else(|_| worker::config::WorkerConfig::default().isolate_config);
        self.box_ids_at(lock_dir.as_deref(), &isolate_config)
    }

    /// The host's box ids locked in `lock_dir`, numbered from the isolate
    /// config at `isolate_config` on isolate, through the worker's own check:
    /// on isolate in a container, a lock dir the host's other containers do
    /// not share fails the test, saying what to set, instead of judging in
    /// boxes another container may be using.
    fn box_ids_at(
        self,
        lock_dir: Option<&Path>,
        isolate_config: &str,
    ) -> Arc<worker::models::operation::handler::BoxIds> {
        OperationTaskExecutor::host_box_ids(self == Self::Mock, lock_dir, isolate_config)
            .unwrap_or_else(|e| panic!("the e2e workers' box ids: {e:#}"))
    }

    fn manager(self) -> Box<dyn worker::models::operation::sandbox::SandboxManager + Send + Sync> {
        match self {
            Self::Mock => Box::new(MockSandboxManager::default()),
            Self::Isolate => Box::new(IsolateSandboxManager::new("isolate".into(), true)),
        }
    }
}

/// Fails the test unless submissions are judged in a real sandbox: a running
/// stack (`E2E_SERVER_URL`), or the in-process worker on isolate. Every test
/// that compiles and runs real programs calls this first, so a misconfigured
/// run fails instead of passing vacuously. These tests are `#[ignore]`d and
/// run in the `sandbox` CI job (`just test-sandbox`).
pub fn require_real_sandbox() {
    if std::env::var("E2E_SERVER_URL").is_ok() {
        return;
    }
    assert_eq!(
        SandboxBackend::from_env(),
        SandboxBackend::Isolate,
        "this test judges real programs; set E2E_SANDBOX_BACKEND=isolate"
    );
    assert!(
        std::process::Command::new("isolate")
            .arg("--version")
            .status()
            .is_ok_and(|status| status.success()),
        "E2E_SANDBOX_BACKEND selects isolate, but `isolate --version` fails"
    );
}

// ---------------------------------------------------------------------------
// Plugin set
// ---------------------------------------------------------------------------

/// The plugins an in-process server loads: built plugin directories, each
/// holding a `plugin.toml` and the WASM module its `[server] entry` names.
///
/// The server reads them from a directory of its own that links each one,
/// so a test loads exactly the plugins it names and nothing else under
/// `plugins/`.
#[derive(Clone, Debug, Default)]
pub struct PluginSet {
    dirs: Vec<PathBuf>,
}

impl PluginSet {
    /// No plugin: the server runs with the stand-in registrations of
    /// [`JudgingProfile::stand_in`] and judges nothing.
    pub fn none() -> Self {
        Self::default()
    }

    /// The plugins in `dirs`.
    pub fn dirs<I, P>(dirs: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: Into<PathBuf>,
    {
        Self {
            dirs: dirs.into_iter().map(Into::into).collect(),
        }
    }

    /// The repository's plugins under `plugins/` named by directory.
    pub fn repo<I, S>(names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let root = repo_root().join("plugins");
        Self::dirs(names.into_iter().map(|name| root.join(name.as_ref())))
    }

    /// Adds the plugin in `dir`.
    pub fn with(mut self, dir: impl Into<PathBuf>) -> Self {
        self.dirs.push(dir.into());
        self
    }

    pub fn is_empty(&self) -> bool {
        self.dirs.is_empty()
    }

    pub fn dirs_ref(&self) -> &[PathBuf] {
        &self.dirs
    }

    /// A directory holding each plugin under its directory name, for the
    /// server's `plugins_dir`: its files hard-linked (copied where a link
    /// fails), since plugin discovery reads only real directories. Panics
    /// unless each plugin is built.
    fn materialize(&self) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("plugins tempdir");
        for plugin in &self.dirs {
            let plugin = plugin
                .canonicalize()
                .unwrap_or_else(|e| panic!("plugin directory {}: {e}", plugin.display()));
            crate::require_built_plugin(&plugin);
            let name = plugin.file_name().expect("a plugin directory name");
            link_tree(&plugin, &dir.path().join(name))
                .unwrap_or_else(|e| panic!("stage {}: {e}", plugin.display()));
        }
        dir
    }
}

/// What a plugin directory holds that the server never reads: build output,
/// installed packages and the plugin's own tests and their data.
const NOT_SERVED: [&str; 4] = ["target", "node_modules", "e2e", "tests"];

fn link_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if source.is_dir() {
            if !NOT_SERVED.iter().any(|name| entry.file_name() == *name) {
                link_tree(&source, &target)?;
            }
        } else if std::fs::hard_link(&source, &target).is_err() {
            std::fs::copy(&source, &target)?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Judging profile
// ---------------------------------------------------------------------------

/// The identifiers the harness's helpers create problems, contests and
/// submissions with. A plugin's tests build the profile of the plugins they
/// load; the plugin-less server uses [`Self::stand_in`].
#[derive(Clone, Debug)]
pub struct JudgingProfile {
    /// The contest type of [`E2eTestApp::create_contest`] and the default
    /// contest type of every problem the helpers create.
    pub contest_type: String,
    /// The problem type of every problem the helpers create.
    pub problem_type: String,
    /// The checker format of [`E2eTestApp::create_problem`].
    pub checker_format: String,
    /// The file name a submission in a language is sent as, by language;
    /// `main.txt` for a language not listed.
    pub source_files: BTreeMap<String, String>,
}

impl JudgingProfile {
    /// Identifiers the plugin-less server registers itself, as stand-ins
    /// that judge nothing (see [`PluginSet::none`]).
    pub fn stand_in() -> Self {
        Self {
            contest_type: STAND_IN_CONTEST_TYPE.into(),
            problem_type: STAND_IN_PROBLEM_TYPE.into(),
            checker_format: STAND_IN_CHECKER_FORMATS[0].into(),
            source_files: BTreeMap::new(),
        }
    }

    pub fn new(contest_type: &str, problem_type: &str, checker_format: &str) -> Self {
        Self {
            contest_type: contest_type.into(),
            problem_type: problem_type.into(),
            checker_format: checker_format.into(),
            source_files: BTreeMap::new(),
        }
    }

    /// Sends a submission in `language` as `filename`.
    pub fn source_file(mut self, language: &str, filename: &str) -> Self {
        self.source_files.insert(language.into(), filename.into());
        self
    }

    pub fn filename(&self, language: &str) -> &str {
        self.source_files
            .get(language)
            .map(String::as_str)
            .unwrap_or("main.txt")
    }
}

use crate::stand_in::{
    CHECKER_FORMATS as STAND_IN_CHECKER_FORMATS, CONTEST_TYPE as STAND_IN_CONTEST_TYPE,
    PLUGIN as STAND_IN_PLUGIN, PROBLEM_TYPE as STAND_IN_PROBLEM_TYPE,
};

// ---------------------------------------------------------------------------
// Options
// ---------------------------------------------------------------------------

/// How [`E2eTestApp::start`] boots the in-process server.
#[derive(Clone, Debug)]
pub struct E2eOptions {
    pub plugins: PluginSet,
    pub profile: JudgingProfile,
    pub sandbox: SandboxBackend,
    /// The app pool's size (see [`E2eOptions::db_pool`]).
    pub db_max_connections: u32,
    /// One in-process worker per entry, each reading its platform tools from
    /// that directory. Empty with no plugins, since nothing is judged.
    pub worker_tools: Vec<Option<PathBuf>>,
    /// Whether the worker sits in a remote lab, reaching Redis and its blob
    /// store across [`WorkerLinks`] the test steers.
    pub remote_worker: bool,
    /// `server.downloads_dir`: the tool downloads the server serves.
    pub downloads_dir: Option<PathBuf>,
}

impl E2eOptions {
    /// Per-test databases and Postgres backend slots are finite.
    pub const DEFAULT_DB_MAX_CONNECTIONS: u32 = 3;

    /// The server with `plugins`, judged by one healthy worker on the
    /// backend `E2E_SANDBOX_BACKEND` selects.
    pub fn new(plugins: PluginSet, profile: JudgingProfile) -> Self {
        Self {
            plugins,
            profile,
            sandbox: SandboxBackend::from_env(),
            db_max_connections: Self::DEFAULT_DB_MAX_CONNECTIONS,
            worker_tools: vec![E2eTestApp::platform_tools_dir()],
            remote_worker: false,
            downloads_dir: None,
        }
    }

    /// The server without plugins (see [`PluginSet::none`]).
    pub fn without_plugins() -> Self {
        Self {
            worker_tools: Vec::new(),
            ..Self::new(PluginSet::none(), JudgingProfile::stand_in())
        }
    }

    /// A larger app pool. The harness routes plugin host-function DB calls
    /// through the pool the HTTP handlers use, and a submission handler holds
    /// its transaction open across the `before_submission` hook, so every
    /// in-flight submission needs two pooled connections at once: tests that
    /// fire many submissions concurrently size the pool for
    /// `2 x concurrency`.
    pub fn db_pool(mut self, max_connections: u32) -> Self {
        self.db_max_connections = max_connections;
        self
    }

    /// One in-process worker per entry of `tools`.
    pub fn workers(mut self, tools: Vec<Option<PathBuf>>) -> Self {
        self.worker_tools = tools;
        self
    }

    pub fn sandbox(mut self, sandbox: SandboxBackend) -> Self {
        self.sandbox = sandbox;
        self
    }

    /// Put the worker in a remote lab (see [`E2eTestApp::worker_links`]).
    pub fn remote_worker(mut self) -> Self {
        self.remote_worker = true;
        self
    }

    /// Serve the tool downloads in `dir` at `/downloads`.
    pub fn downloads(mut self, dir: PathBuf) -> Self {
        self.downloads_dir = Some(dir);
        self
    }
}

/// The in-process worker's platform tools (`broccoli-compare`, ...). Judging
/// fuses a `check` step that runs `broccoli-compare` as a
/// `MountSource::PlatformTool`, in the mock sandbox as in isolate, so a
/// worker without it fails the job. The harness builds the tools once per run
/// ([`common::test_util::platform_tools_build_dir`]) and finds them there by
/// the worker's own rule ([`derived_tools_dir`]).
fn worker_tools_dir() -> Option<PathBuf> {
    derived_tools_dir(&common::test_util::platform_tools_build_dir().join("worker"))
}

/// A submission [`E2eTestApp::seed_judged_submission`] inserts.
#[derive(Debug, Clone)]
pub struct JudgedSeed {
    pub user_id: i32,
    pub problem_id: i32,
    pub contest_id: i32,
    pub contest_type: String,
    /// `Judged` with a verdict, or a status that ends judging without one
    /// (`CompilationError`).
    pub status: common::SubmissionStatus,
    pub verdict: Option<common::Verdict>,
    pub score: f64,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

#[allow(dead_code)]
pub struct E2eTestApp {
    pub base_url: String,
    pub client: Client,
    pub db: DatabaseConnection,
    server_handle: Option<JoinHandle<()>>,
    /// The in-process server's replica heartbeat, which keeps its
    /// `plugin_replica` row live as a running server's does.
    replica_heartbeat: Option<JoinHandle<()>>,
    claim_cancel: Option<watch::Sender<bool>>,
    claim_handle: Option<JoinHandle<()>>,
    /// The in-process workers' consume loops, which stop once
    /// `worker_shutdown` is set.
    worker_handles: Vec<JoinHandle<()>>,
    _worker_heartbeats: Vec<worker::heartbeat::HeartbeatHandle>,
    worker_shutdown: Option<Arc<AtomicBool>>,
    /// Holds the in-process workers before its next read while `true` (see
    /// [`E2eTestApp::pause_worker`]). `None` against an external server.
    worker_paused: Option<watch::Sender<bool>>,
    result_consumer_handle: Option<JoinHandle<()>>,
    /// The in-process server's liveness key; dropping it releases the key
    /// and the reply stream. `None` against an external server.
    _node_heartbeat: Option<common::node_identity::NodeHeartbeat>,
    /// The in-process server's plugin cache (`plugin.cache_dir`), so a test
    /// never writes into the source tree. `None` against an external server.
    _plugin_cache: Option<tempfile::TempDir>,
    /// This server's own test database, dropped with it. `None` against an
    /// external server.
    _database: Option<TestDatabase>,
    /// The in-process server's detached judging sessions (see
    /// [`E2eTestApp::judging_idle`]). `None` against an external server.
    judging_sessions: Option<server::services::judging_sessions::JudgingSessions>,
    /// The in-process server's state (see [`E2eTestApp::reconcile_plugins`]).
    /// `None` against an external server.
    state: Option<AppState>,
    /// The identifiers this server's helpers create with.
    pub profile: JudgingProfile,
    /// The directory linking the loaded plugins (see [`PluginSet`]). `None`
    /// against an external server.
    _plugins_dir: Option<tempfile::TempDir>,
    /// The remote worker's links (see [`E2eOptions::remote_worker`]).
    worker_links: Option<WorkerLinks>,
}

/// What a worker in a remote lab crosses to reach the cloud: one link to
/// Redis, one to the database holding its blobs.
pub struct WorkerLinks {
    pub redis: common::test_util::link::Link,
    pub database: common::test_util::link::Link,
}

impl WorkerLinks {
    /// How long a task a worker holds outlives a partition before another
    /// worker may take it over ([`mq::CLAIM_IDLE`]).
    pub const TAKEOVER_AFTER: Duration = mq::CLAIM_IDLE;

    /// Every link delays each byte `one_way`.
    pub fn set_one_way_delay(&self, one_way: Duration) {
        self.redis.set_one_way_delay(one_way);
        self.database.set_one_way_delay(one_way);
    }

    /// Every `every`-th chunk on every link waits `extra` more.
    pub fn set_stalls(&self, every: u64, extra: Duration) {
        self.redis.set_stalls(every, extra);
        self.database.set_stalls(every, extra);
    }

    pub fn reset(&self) {
        self.redis.reset();
        self.database.reset();
    }

    pub fn partition(&self) {
        self.redis.partition();
        self.database.partition();
    }

    pub fn heal(&self) {
        self.redis.heal();
        self.database.heal();
    }
}

impl Drop for E2eTestApp {
    fn drop(&mut self) {
        if let Some(h) = self.server_handle.take() {
            h.abort();
        }
        if let Some(h) = self.replica_heartbeat.take() {
            h.abort();
        }
        if let Some(tx) = self.claim_cancel.take() {
            let _ = tx.send(true);
        }
        if let Some(h) = self.claim_handle.take() {
            h.abort();
        }
        if let Some(shutdown) = self.worker_shutdown.take() {
            shutdown.store(true, Ordering::Relaxed);
        }
        if let Some(h) = self.result_consumer_handle.take() {
            h.abort();
        }
        close_database_pool(self.db.clone());
    }
}

/// The production consumer, holding each task unrun while the test pauses
/// the worker (see [`E2eTestApp::pause_worker`]).
#[derive(Clone)]
struct Pausable {
    consumer: worker::consumer::WorkerConsumer,
    paused: watch::Receiver<bool>,
}

impl worker::runtime::TaskHandler for Pausable {
    fn prepare(&self, delivery: &mq::Delivery<common::worker::Task>) {
        self.consumer.prepare(delivery);
    }

    fn run(
        &self,
        delivery: mq::Delivery<common::worker::Task>,
        slot: worker::runtime::Slot,
    ) -> impl std::future::Future<Output = Settlement> + Send + 'static {
        let (consumer, mut paused) = (self.consumer.clone(), self.paused.clone());
        async move {
            if paused.wait_for(|paused| !*paused).await.is_err() {
                return Settlement::Abandon;
            }
            consumer.run(delivery, slot).await
        }
    }
}

/// One in-process worker as production runs it, but without a sandbox
/// preflight or metrics: the worker's own consume loop and heartbeat around
/// an executor that runs each task and replies. While `paused` is `true` a
/// task it reads waits unrun.
#[allow(clippy::too_many_arguments)]
async fn spawn_worker(
    worker_id: &str,
    mq: &mq::Mq,
    redis: &redis::Client,
    namespace: &str,
    db_url: &str,
    blob_store: Arc<dyn common::storage::BlobStore>,
    metrics: common::metrics::Metrics,
    tools_dir: Option<PathBuf>,
    paused: watch::Receiver<bool>,
    shutdown: Arc<AtomicBool>,
    sandbox: SandboxBackend,
) -> (JoinHandle<()>, worker::heartbeat::HeartbeatHandle) {
    let tools = PlatformTools::new(tools_dir.clone());
    let executor = Arc::new(
        OperationTaskExecutor::new_with_sandbox_manager_and_blob_store(
            sandbox.manager(),
            blob_store,
            redis.clone(),
            namespace,
            std::env::temp_dir().join(format!("broccoli-e2e-worker-cache-{worker_id}")),
            metrics.clone(),
            tools_dir,
        )
        .await
        .expect("Failed to initialize e2e operation executor")
        .with_box_ids(sandbox.box_ids()),
    );
    let clock = common::clock::PlatformClock::connect(db_url)
        .await
        .expect("read the database clock");
    let in_flight = worker::heartbeat::InFlightCounter::new();
    let started_at = clock.now();
    let heartbeat = worker::heartbeat::HeartbeatConfig {
        worker_id: worker_id.to_string(),
        sandbox_backend: "e2e".into(),
        max_concurrency: Some(1),
        fairness_mode: "unknown".into(),
        system_info: worker::system_info::SystemInfo::detect(),
        tools: tools.clone(),
        clock: clock.clone(),
        // Its blobs are the server's store, on the server's pool.
        database_connections: 0,
    };
    let claim = common::node_identity::NodeClaim::claim_at_boot(
        redis.clone(),
        namespace,
        common::liveness::NodeRole::Worker,
        worker_id,
        heartbeat.payload(started_at, &in_flight),
    )
    .await
    .expect("claim the e2e worker id");
    let heartbeat = worker::heartbeat::spawn(claim, heartbeat, started_at, in_flight.clone());

    let tasks = mq.task_consumer(worker_id);
    tasks
        .ensure_groups()
        .await
        .expect("create the worker groups");
    // The production consumer: cancel checks, execution retries and the
    // result's publish, as a worker runs them. A short backoff keeps a
    // failing operation's retries quick.
    let consumer = worker::consumer::WorkerConsumer::new(worker::consumer::WorkerConsumerDeps {
        worker: Arc::new(worker::models::worker::Worker::new([(
            "operation".to_string(),
            executor as Arc<dyn Executor>,
        )])),
        mq: mq.clone(),
        dlq_config: common::DlqConfig {
            base_delay_ms: 10,
            max_delay_ms: 50,
            ..common::DlqConfig::default()
        },
        retry_tracker: Arc::new(tokio::sync::Mutex::new(
            common::retry::RetryTracker::default(),
        )),
        cancel_checker: Some(Arc::new(common::cancel::RedisCancelChecker::new(
            redis.clone(),
        ))),
        metrics: metrics.clone(),
        worker_id: worker_id.to_string(),
        clock: clock.clone(),
    });
    let handle = tokio::spawn(worker::runtime::run_consume_loop(
        mq.clone(),
        tasks,
        1,
        tools,
        in_flight,
        shutdown,
        Duration::from_secs(1),
        Pausable { consumer, paused },
    ));
    (handle, heartbeat)
}

#[allow(dead_code)]
impl E2eTestApp {
    /// Completes once the in-process server runs no judging session: every
    /// submission it judged has finalized its judgement and run its
    /// after-judging hooks. A submission reads `Judged` before its hooks run,
    /// so a test that counts or inspects what judging did waits for this.
    pub async fn judging_idle(&self) {
        self.judging_sessions
            .as_ref()
            .expect("judging_idle needs the in-process server")
            .idle()
            .await;
    }

    /// Records every status a submission or judgement row takes from now on,
    /// in order (see [`Self::logged_statuses`]), so a test sees a transient
    /// status no poll would catch.
    pub async fn log_statuses(&self) {
        use sea_orm::ConnectionTrait;
        self.db
            .execute_unprepared(
                "CREATE TABLE status_log (seq BIGSERIAL PRIMARY KEY, tbl TEXT NOT NULL, \
                 status TEXT NOT NULL); \
                 CREATE FUNCTION log_status() RETURNS trigger LANGUAGE plpgsql AS $$ \
                 BEGIN INSERT INTO status_log (tbl, status) VALUES (TG_TABLE_NAME, NEW.status::text); \
                 RETURN NEW; END $$; \
                 CREATE TRIGGER log_submission_status AFTER INSERT OR UPDATE OF status ON submission \
                 FOR EACH ROW EXECUTE FUNCTION log_status(); \
                 CREATE TRIGGER log_judgement_status AFTER INSERT OR UPDATE OF status \
                 ON submission_judgement FOR EACH ROW EXECUTE FUNCTION log_status();",
            )
            .await
            .expect("install the status log");
    }

    /// Every `(table, status)` [`Self::log_statuses`] recorded, in order.
    pub async fn logged_statuses(&self) -> Vec<(String, String)> {
        use sea_orm::{ConnectionTrait, DbBackend, Statement};
        self.db
            .query_all_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT tbl, status FROM status_log ORDER BY seq",
            ))
            .await
            .expect("read the status log")
            .iter()
            .map(|r| {
                (
                    r.try_get("", "tbl").unwrap(),
                    r.try_get("", "status").unwrap(),
                )
            })
            .collect()
    }

    /// A bundle of this server's `selection`, as `broccoli-server bundle
    /// export` writes it.
    pub async fn export_bundle(&self, selection: server::bundle::Selection) -> Vec<u8> {
        let state = self
            .state
            .as_ref()
            .expect("export_bundle needs the in-process server");
        let mut archive = Vec::new();
        server::bundle::export(
            &self.db,
            &*state.blob_store,
            &state.config.plugin.plugins_dir,
            &server::bundle::ExportOptions {
                selection,
                with_secrets: false,
            },
            &mut archive,
        )
        .await
        .expect("export the bundle");
        archive
    }

    /// Restores `archive` onto this server, as `broccoli-server bundle
    /// import` does.
    pub async fn import_bundle(&self, archive: &[u8], options: server::bundle::ImportOptions) {
        let state = self
            .state
            .as_ref()
            .expect("import_bundle needs the in-process server");
        server::bundle::import(&self.db, state.blob_store.clone(), options, archive)
            .await
            .expect("import the bundle");
    }

    /// Forgets every shared read answer this server holds, as their
    /// `max_age_ms` passing does: what a test that changed their data with
    /// its own statements reads next is computed from that data.
    pub fn forget_shared_reads(&self) {
        self.state
            .as_ref()
            .expect("forgetting shared reads needs the in-process server")
            .shared_reads
            .clear();
    }

    /// Resolves once the in-process server serves live updates (an admin
    /// turned them on and its reader caught up), so a stream opened after it
    /// hears every later change. Against an external server it returns at
    /// once.
    pub async fn live_updates_serving(&self) {
        if let Some(state) = &self.state {
            state.live.serving().await;
        }
    }

    /// Converges this server onto the fleet's plugin table now, as its
    /// periodic reconcile does: what a change another replica published does
    /// here.
    pub async fn reconcile_plugins(&self) {
        let failed = self.reconcile_plugins_failing().await;
        assert!(failed.is_empty(), "reconcile failed to apply {failed:?}");
    }

    /// [`Self::reconcile_plugins`], returning the plugins it could not load.
    pub async fn reconcile_plugins_failing(&self) -> Vec<String> {
        let state = self
            .state
            .as_ref()
            .expect("reconcile_plugins needs the in-process server");
        server::plugin_lifecycle::reconcile(state)
            .await
            .expect("reconcile the plugin table")
            .into_iter()
            .map(|failure| failure.plugin_id)
            .collect()
    }

    /// The in-process server's state, for a test that reads what it loaded.
    pub fn state(&self) -> &AppState {
        self.state.as_ref().expect("the in-process server's state")
    }

    /// Takes a sample burst on the in-process server's platform clock, as
    /// its resample timer does.
    pub async fn resample_clock(&self) {
        self.state
            .as_ref()
            .expect("resample_clock needs the in-process server")
            .clock
            .sync()
            .await
            .expect("sample the database clock");
    }

    /// Runs this server's start-up plugin sync again: what its next start
    /// does with the plugins and data it finds.
    pub async fn restart_plugins(&self) {
        let state = self
            .state
            .as_ref()
            .expect("restart_plugins needs the in-process server");
        let failures = sync_plugins(state).await.expect("sync the plugins");
        assert!(failures.is_empty(), "a plugin failed to load");
        server::plugin_lifecycle::recheck_after_start(state).await;
    }

    /// The problem's `config_issues` flag, as stored: what judging copies
    /// onto the judgements it claims.
    pub async fn config_issues_flag(&self, problem_id: i32) -> bool {
        use sea_orm::EntityTrait;
        server::entity::problem::Entity::find_by_id(problem_id)
            .one(&self.db)
            .await
            .unwrap()
            .expect("the problem")
            .config_issues
    }

    /// Sets the flag directly, as a stale value a recheck must correct.
    pub async fn set_config_issues_flag(&self, problem_id: i32, value: bool) {
        use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
        server::entity::problem::Entity::update_many()
            .col_expr(
                server::entity::problem::Column::ConfigIssues,
                sea_orm::sea_query::Expr::value(value),
            )
            .filter(server::entity::problem::Column::Id.eq(problem_id))
            .exec(&self.db)
            .await
            .unwrap();
    }

    /// Boots the server `options` describe, or connects to the running stack
    /// `E2E_SERVER_URL` names, whose plugin set is its own.
    pub async fn start(options: E2eOptions) -> Self {
        if let Ok(server_url) = std::env::var("E2E_SERVER_URL") {
            Self::connect(&server_url, options.profile).await
        } else {
            Self::spawn_internal(options).await
        }
    }

    /// [`Self::start`] with [`E2eOptions::without_plugins`].
    pub async fn spawn_without_plugins() -> Self {
        Self::start(E2eOptions::without_plugins()).await
    }

    /// The platform tools directory of a healthy worker.
    pub fn platform_tools_dir() -> Option<PathBuf> {
        worker_tools_dir()
    }

    /// A fresh, empty tools directory: a worker given it lacks every
    /// platform tool.
    pub fn empty_tools_dir() -> PathBuf {
        tempfile::tempdir().expect("tools tempdir").keep()
    }

    async fn connect(server_url: &str, profile: JudgingProfile) -> Self {
        let db_url = std::env::var("E2E_DATABASE_URL")
            .unwrap_or_else(|_| "postgres://postgres:password@127.0.0.1:5433/broccoli".into());

        let mut opts = ConnectOptions::new(&db_url);
        opts.max_connections(3)
            .min_connections(0)
            .idle_timeout(Duration::from_secs(5));
        let db = DatabaseConnection::from(
            Database::connect(opts)
                .await
                .expect("Failed to connect to Docker database"),
        );

        let base_url = server_url.trim_end_matches('/').to_string();

        let client = Client::builder()
            .no_proxy()
            .cookie_store(true)
            .build()
            .expect("Failed to build reqwest client");

        let health_url = format!("{base_url}/api-docs/openapi.json");
        let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
        loop {
            if let Ok(res) = client.get(&health_url).send().await
                && res.status().is_success()
            {
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "Docker server at {base_url} did not become healthy within 60s"
            );
            tokio::time::sleep(Duration::from_millis(500)).await;
        }

        Self {
            base_url,
            client,
            db,
            server_handle: None,
            replica_heartbeat: None,
            claim_cancel: None,
            claim_handle: None,
            worker_handles: Vec::new(),
            _worker_heartbeats: Vec::new(),
            worker_shutdown: None,
            worker_paused: None,
            result_consumer_handle: None,
            _node_heartbeat: None,
            _plugin_cache: None,
            _database: None,
            judging_sessions: None,
            state: None,
            profile,
            _plugins_dir: None,
            worker_links: None,
        }
    }

    async fn spawn_internal(options: E2eOptions) -> Self {
        let E2eOptions {
            plugins,
            profile,
            sandbox,
            db_max_connections,
            worker_tools,
            remote_worker,
            downloads_dir,
        } = options;
        let load_plugins = !plugins.is_empty();
        let test_id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let plugin_cache = crate::plugin_cache_dir();
        let plugins_dir = plugins.materialize();

        let db_name = format!("e2e_{test_id}");
        let (database, redis_port) =
            tokio::join!(create_test_database(&db_name), shared_redis_port());
        let db_url = database.url().to_string();
        let mut opts = ConnectOptions::new(&db_url);
        opts.max_connections(db_max_connections)
            .min_connections(0)
            .idle_timeout(Duration::from_secs(3));
        let db = DatabaseConnection::from(
            Database::connect(opts)
                .await
                .expect("Failed to connect to test database"),
        );

        let redis_url = format!("redis://127.0.0.1:{redis_port}");

        let operation_queue = format!("e2e_{test_id}_ops");
        let server_id = format!("e2e-{test_id}");

        let mq = mq::Mq::connect(&redis_url, &operation_queue)
            .await
            .expect("Failed to initialize MQ");
        // The server's liveness key, owning its reply stream, as at boot.
        let node_heartbeat = common::node_identity::NodeClaim::claim_at_boot(
            redis::Client::open(redis_url.as_str()).expect("redis client"),
            &operation_queue,
            common::liveness::NodeRole::Server,
            &server_id,
            serde_json::json!({}),
        )
        .await
        .expect("claim the e2e server id")
        .own_stream(mq.topology().reply(&server_id), mq::REPLY_STREAM_TTL, || {})
        .spawn_heartbeat(|| serde_json::json!({}));

        // Tests create their users by registering.
        server::services::registration::set_open(&db, true)
            .await
            .expect("open self-registration");

        let blob_store = common::storage::config::create_blob_store(
            &BlobStoreConfig::default(),
            Some(db.clone()),
            None,
        )
        .await
        .expect("Failed to initialize blob store");

        let app_config = AppConfig {
            server: ServerConfig {
                host: "127.0.0.1".to_string(),
                port: 0,
                cors: CorsConfig {
                    allow_origins: vec![],
                    max_age: 3600,
                },
                public_base_url: None,
                frontend_dist: PathBuf::from("/srv/dist"),
                downloads_dir,
                trusted_proxies: vec![],
                id: server_id.clone(),
                dispatcher_lease_steal_enabled: false,
                dispatcher_semaphore_enabled: false,
                dispatcher_concurrency: 1,
                dispatcher_admission_queue_max: 0,
                // Disable durable Queued-depth backpressure in e2e
                // by default; tests opt in if they need to exercise it.
                max_queued_submissions: Some(0),
                lease_ttl_secs: 60,
                lease_refresh_interval_secs: 10,
                steal_scan_interval_secs: 15,
                steal_batch_size: 8,
                max_dispatch_retries: 5,
                // No system-error retries: a SystemError stands as soon as
                // the reaper below confirms it.
                max_system_error_retries: 0,
                cancel_primitive_enabled: false,
                claim_fiber_enabled: true,
                plugin_timer_tick_interval_secs: 1,
                plugin_timer_batch: 64,
                plugin_timer_max_attempts: 5,
            },
            database: DatabaseConfig {
                url: db_url.clone(),
                ..Default::default()
            },
            auth: AuthConfig {
                jwt_secret: "e2e-test-jwt-secret".to_string(),
                login_failure_limit: 0,
                login_failure_window_secs: 60,
            },
            plugin: PluginConfig {
                plugins_dir: plugins_dir.path().to_path_buf(),
                cache_dir: plugin_cache.path().to_path_buf(),
                ..Default::default()
            },
            submission: SubmissionConfig::default(),
            storage: BlobStoreConfig::default(),
            mq: MqAppConfig {
                url: redis_url.clone(),
                operation_queue_name: operation_queue.clone(),
                ..Default::default()
            },
            observability: common::config::ObservabilityConfig::default(),
            batch_max_age_secs: 600,
            bootstrap: BootstrapConfig::default(),
            unknown_keys: Vec::new(),
        };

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
        let plugin_config_cache =
            server::services::plugin_config_cache::PluginConfigCache::default();
        let worker_slots = server::dispatcher::fanout::WorkerSlots::default();
        let plugin_sql = server::plugin_db::PluginSqlPools::new(
            db.clone(),
            &db_url,
            8,
            std::time::Duration::from_secs(30),
            &server::database::app_session(&app_config.database),
        );
        // A plugin's first query on a fresh stack can take longer than a
        // request waits on a loaded machine; these tests check what a
        // contest type answers, and the server's own tests the deadline.
        let hold_rules = server::services::results_hold::HoldRules::answering_within(
            std::time::Duration::from_secs(10),
        );
        let live = server::services::live_events::LiveEvents::new(
            Some(redis::Client::open(redis_url.as_str()).expect("redis client")),
            server::services::live_events::stream_key(&operation_queue),
        );
        tokio::spawn(server::services::live_events::run(live.clone(), db.clone()));
        let plugins = ServerManager::new(
            app_config.plugin.clone(),
            server::host_funcs::context::HostFunctionSystemDeps {
                plugin_lifecycle: plugin_lifecycle.clone(),
                // Plugin SQL runs as each plugin's own role, as in production;
                // the host function pool shares the app pool.
                plugin_sql: plugin_sql.clone(),
                host_db: db.clone(),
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
                metrics: None,
                redis_client: None,
                worker_slots: worker_slots.clone(),
                stored_blobs: Default::default(),
                plugin_config_cache: plugin_config_cache.clone(),
                judging_sessions: judging_sessions.clone(),
                live: live.clone(),
                hold_rules: hold_rules.clone(),
            },
            None,
        )
        .expect("Failed to initialize ServerManager");

        let (e2e_metrics, e2e_prom_registry) =
            common::observability::init_metrics("broccoli-e2e-test");

        let clock = server::clock::PlatformClock::connect(&db_url)
            .await
            .expect("read the database clock");
        let state = AppState::from(server::state::AppStateInner {
            plugins,
            db: db.clone(),
            clock,
            plugin_config_cache,
            visibility_answers: Default::default(),
            config: app_config,
            mq: mq.clone(),
            redis_client: Some(Arc::new(
                redis::Client::open(redis_url.as_str()).expect("redis client"),
            )),
            blob_store: blob_store.clone(),
            registries: server::state::RegistryState {
                contest_type_registry,
                evaluator_registry,
                checker_stage_registry,
                language_resolver_registry,
                operation_batches,
                operation_waiters: operation_waiters.clone(),
                evaluate_batches: evaluate_batches.clone(),
                hook_registry,
                judging_sessions: judging_sessions.clone(),
                live_dispatches: Default::default(),
            },
            metrics: e2e_metrics.clone(),
            prometheus_registry: e2e_prom_registry,
            dispatcher_permits: server::dispatcher::permits::DispatcherSemaphore::default(),
            worker_slots: worker_slots.clone(),
            plugin_lifecycle,
            plugin_sql,
            last_workers: Default::default(),
            shared_reads: Default::default(),
            hold_rules,
            clarification_reads: Default::default(),
            import_jobs: Default::default(),
            live,
        });

        let mut result_consumer_handle_opt = None;
        server::services::live_events::retire_on_live_signals(&state);
        let mut claim_cancel_opt = None;
        let mut claim_handle_opt = None;
        let mut worker_handles = Vec::new();
        let mut worker_links = None;
        let mut worker_heartbeats = Vec::new();
        let worker_shutdown = Arc::new(AtomicBool::new(false));
        let (worker_paused, worker_paused_rx) = watch::channel(false);

        if load_plugins {
            let failures = sync_plugins(&state).await.expect("Failed to sync plugins");
            assert!(
                failures.is_empty(),
                "Plugin activations failed: {}",
                failures
                    .iter()
                    .map(|f| format!("{}: {}", f.plugin_id, f.error))
                    .collect::<Vec<_>>()
                    .join("; ")
            );

            result_consumer_handle_opt = Some(tokio::spawn(consume_operation_results(
                mq.reply_inbox(&server_id),
                server::consumers::operation_result::OutstandingCheck {
                    mq: mq.clone(),
                    server_id: server_id.clone(),
                    interval: server::consumers::operation_result::OUTSTANDING_CHECK_INTERVAL,
                },
                operation_waiters.clone(),
                evaluate_batches.clone(),
                e2e_metrics.clone(),
            )));

            let (claim_cancel_tx, claim_cancel_rx) = watch::channel(false);
            claim_cancel_opt = Some(claim_cancel_tx);
            claim_handle_opt = Some(tokio::spawn(server::dispatcher::claim::run(
                state.clone(),
                server_id.clone(),
                claim_cancel_rx.clone(),
            )));
            // As in production: the reaper decides every SystemError, which
            // the submission shows only once it stands.
            tokio::spawn(server::dispatcher::system_error_retry::run(
                state.clone(),
                server_id.clone(),
                0,
                claim_cancel_rx.clone(),
            ));
            // As in production: a rejudge that finished on any path replaces
            // the result it runs beside.
            tokio::spawn(server::dispatcher::apply_when_final::run(
                state.clone(),
                server_id.clone(),
                claim_cancel_rx,
            ));

            let redis = redis::Client::open(redis_url.as_str()).expect("redis client");
            let worker_ids: Vec<String> = (0..worker_tools.len())
                .map(|i| format!("e2e-worker-{test_id}-{i}"))
                .collect();
            // A remote worker reaches Redis and its blobs across links of its
            // own, as a Redis user of its own (`mq::acl::worker`); an
            // in-cloud one shares the server's.
            let (worker_conns, worker_db_url, worker_blobs) = if remote_worker {
                let pg_port = crate::shared_pg_port().await;
                let links = WorkerLinks {
                    redis: common::test_util::link::Link::start(
                        ([127, 0, 0, 1], redis_port).into(),
                    )
                    .await,
                    database: common::test_util::link::Link::start(
                        ([127, 0, 0, 1], pg_port).into(),
                    )
                    .await,
                };
                let redis_url = links.redis.url_for(&redis_url, redis_port);
                let db_url = links.database.url_for(&db_url, pg_port);
                let blob_db = DatabaseConnection::from(
                    Database::connect(ConnectOptions::new(&db_url))
                        .await
                        .expect("connect the remote worker's blob database"),
                );
                let blobs = common::storage::config::create_blob_store(
                    &BlobStoreConfig::default(),
                    Some(blob_db),
                    None,
                )
                .await
                .expect("the remote worker's blob store");
                let mut admin = redis
                    .get_multiplexed_async_connection()
                    .await
                    .expect("connect to create the remote worker's Redis user");
                let mut conns = Vec::new();
                for worker_id in &worker_ids {
                    let mut setuser = redis::cmd("ACL");
                    setuser
                        .arg("SETUSER")
                        .arg(worker_id)
                        .arg("on")
                        .arg(">lab-secret");
                    for rule in mq::acl::worker(&operation_queue, Some(worker_id)) {
                        setuser.arg(rule);
                    }
                    let () = setuser
                        .query_async(&mut admin)
                        .await
                        .expect("create the remote worker's Redis user");
                    let url = redis_url.replacen(
                        "redis://",
                        &format!("redis://{worker_id}:lab-secret@"),
                        1,
                    );
                    let mq = mq::Mq::connect(&url, &operation_queue)
                        .await
                        .expect("the remote worker's MQ");
                    conns.push((mq, redis::Client::open(url.as_str()).expect("redis client")));
                }
                worker_links = Some(links);
                (conns, db_url, blobs)
            } else {
                (
                    worker_ids
                        .iter()
                        .map(|_| (mq.clone(), redis.clone()))
                        .collect::<Vec<_>>(),
                    db_url.clone(),
                    blob_store.clone(),
                )
            };
            for ((tools_dir, worker_id), (worker_mq, worker_redis)) in
                worker_tools.into_iter().zip(&worker_ids).zip(&worker_conns)
            {
                let (handle, heartbeat) = spawn_worker(
                    worker_id,
                    worker_mq,
                    worker_redis,
                    &operation_queue,
                    &worker_db_url,
                    worker_blobs.clone(),
                    e2e_metrics.clone(),
                    tools_dir,
                    worker_paused_rx.clone(),
                    worker_shutdown.clone(),
                    sandbox,
                )
                .await;
                worker_handles.push(handle);
                worker_heartbeats.push(heartbeat);
            }
            // The fleet as the claim fiber sees it, read once before any test
            // submits and then kept current as in production.
            worker_slots
                .refresh(
                    &redis,
                    &operation_queue,
                    server::dispatcher::fanout::SLOTS_REFRESH,
                )
                .await;
            worker_slots.spawn_refresh(Arc::new(redis.clone()), operation_queue.clone());
            tokio::spawn(
                server::consumers::operation_result::hand_back_while_none_accepting(
                    worker_slots.clone(),
                    operation_waiters.clone(),
                    Some(Arc::new(redis)),
                ),
            );
        } else {
            state.registries.evaluator_registry.write().await.insert(
                STAND_IN_PROBLEM_TYPE.into(),
                server::registry::EvaluatorHandler {
                    plugin_id: STAND_IN_PLUGIN.into(),
                    functions: server::registry::EvaluatorFunctions::Direct {
                        function: "noop".into(),
                    },
                    uses_checker: true,
                    samples: broccoli_server_sdk::types::SampleCheck::StdioDiff,
                },
            );
            {
                let mut stage = state.registries.checker_stage_registry.write().await;
                for fmt in STAND_IN_CHECKER_FORMATS {
                    stage.insert(
                        fmt.into(),
                        server::registry::CheckerStageHandlers {
                            plugin_id: STAND_IN_PLUGIN.into(),
                            resolve_fn: "noop".into(),
                            interpret_fn: "noop".into(),
                        },
                    );
                }
            }
            state.registries.contest_type_registry.write().await.insert(
                STAND_IN_CONTEST_TYPE.into(),
                server::registry::ContestTypeHandlers {
                    plugin_id: STAND_IN_PLUGIN.into(),
                    submission_fn: "noop".into(),
                    code_run_fn: "noop".into(),
                    submission_admission: false,
                    follows_contest_clock: true,
                    pass_fail: false,
                },
            );
        }

        let replica_heartbeat = tokio::spawn(server::plugin_lifecycle::heartbeat(state.clone()));
        let app = server::build_router(state.clone()).expect("router");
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

        tokio::task::yield_now().await;

        Self {
            base_url: format!("http://{addr}"),
            client: Client::builder()
                .no_proxy()
                .cookie_store(true)
                .build()
                .expect("Failed to build reqwest client"),
            db,
            server_handle: Some(server_handle),
            replica_heartbeat: Some(replica_heartbeat),
            claim_cancel: claim_cancel_opt,
            claim_handle: claim_handle_opt,
            worker_handles,
            _worker_heartbeats: worker_heartbeats,
            worker_shutdown: Some(worker_shutdown),
            worker_paused: Some(worker_paused),
            result_consumer_handle: result_consumer_handle_opt,
            _node_heartbeat: Some(node_heartbeat),
            _plugin_cache: Some(plugin_cache),
            _database: Some(database),
            judging_sessions: Some(judging_sessions),
            state: Some(state),
            profile,
            _plugins_dir: Some(plugins_dir),
            worker_links,
        }
    }

    /// The links between the remote worker and the services it reaches.
    pub fn worker_links(&self) -> &WorkerLinks {
        self.worker_links
            .as_ref()
            .expect("started with E2eOptions::remote_worker")
    }

    /// Stop the in-process worker from running tasks until
    /// [`Self::resume_worker`]: every task it reads meanwhile waits unrun.
    pub fn pause_worker(&self) {
        self.worker_paused
            .as_ref()
            .expect("pausing needs the in-process worker")
            .send_replace(true);
    }

    pub fn resume_worker(&self) {
        self.worker_paused
            .as_ref()
            .expect("resuming needs the in-process worker")
            .send_replace(false);
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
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

    /// Gives `user_ids` of `contest_id` the team picture `bytes` as `kind`
    /// (`logo` or `photo`), through `setTeamImages`.
    pub async fn set_team_image(
        &self,
        contest_id: i32,
        kind: &str,
        user_ids: &[i32],
        bytes: &[u8],
        token: &str,
    ) -> TestResponse {
        let mut form = reqwest::multipart::Form::new().text("kind", kind.to_string());
        for id in user_ids {
            form = form.text("user_id", id.to_string());
        }
        form = form.part(
            "file",
            reqwest::multipart::Part::bytes(bytes.to_vec()).file_name("picture"),
        );
        let res = self
            .client
            .post(self.url(&format!(
                "/api/v1/contests/{contest_id}/participants/images"
            )))
            .header("Authorization", format!("Bearer {token}"))
            .multipart(form)
            .send()
            .await
            .expect("Failed to send team picture upload");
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

    /// Decides whether a plugin runs at the scope of `config_path`, a config
    /// route (`/api/v1/problems/1/config/{plugin}/{namespace}`, a contest's,
    /// a contest problem's, or `/api/v1/admin/plugins/{plugin}/config/{namespace}`),
    /// through that scope's enablement route, as the config holds no switch.
    /// `None` leaves it to the scope above. Panics unless the route takes it.
    pub async fn set_enablement(&self, config_path: &str, enabled: Option<bool>, token: &str) {
        let path = enablement_path(config_path);
        let res = self
            .put_with_token(&path, &serde_json::json!({ "enabled": enabled }), token)
            .await;
        assert_eq!(res.status, 200, "PUT {path} failed: {}", res.text);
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
            .expect("Failed to send DELETE request");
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
        if let Some(v) = input_format {
            form = form.text("input_format", v.to_string());
        }
        if let Some(v) = output_format {
            form = form.text("output_format", v.to_string());
        }
        if let Some(v) = strategy {
            form = form.text("strategy", v.to_string());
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
    /// ([`TestResponse::of_import_job`]). In process it waits for the job to
    /// end; against an external server it follows the job's row.
    pub async fn settle_import(&self, started: TestResponse, token: &str) -> TestResponse {
        if started.status != 202 {
            return started;
        }
        let id = started.id();
        let path = format!("/api/v1/import-jobs/{id}");
        loop {
            if let Some(state) = &self.state {
                state
                    .import_jobs
                    .ended(state, id)
                    .await
                    .expect("the import job ends");
            }
            let job = self.get_with_token(&path, token).await;
            assert_eq!(job.status, 200, "{}", job.text);
            if matches!(job.body["status"].as_str(), Some("done" | "failed")) {
                return TestResponse::of_import_job(&job.body);
            }
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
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
            .post(self.url(&format!("/api/v1/problems/{problem_id}/attachments")))
            .header("Authorization", format!("Bearer {token}"))
            .multipart(form)
            .send()
            .await
            .expect("Failed to send attachment upload request");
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

    pub async fn create_authenticated_user(&self, username: &str, password: &str) -> String {
        let body = serde_json::json!({ "username": username, "password": password });
        let reg = self
            .post_without_token("/api/v1/auth/register", &body)
            .await;
        assert_eq!(reg.status, 201, "Registration failed: {}", reg.text);
        let res = self.post_without_token("/api/v1/auth/login", &body).await;
        assert_eq!(res.status, 200, "Login failed: {}", res.text);
        res.body["token"]
            .as_str()
            .expect("Login response should contain a token")
            .to_string()
    }

    pub async fn create_user_with_role(
        &self,
        username: &str,
        password: &str,
        role: &str,
    ) -> String {
        let body = serde_json::json!({ "username": username, "password": password });
        let reg = self
            .post_without_token("/api/v1/auth/register", &body)
            .await;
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
        .expect("Failed to insert user role");
        txn.commit().await.expect("Failed to commit transaction");

        let res = self.post_without_token("/api/v1/auth/login", &body).await;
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

    /// Creates a hidden-draft problem (`is_public = false`, the server
    /// default): unprivileged users can only reach it through a contest.
    pub async fn create_problem(&self, token: &str, title: &str) -> i32 {
        let format = self.profile.checker_format.clone();
        self.create_problem_with(token, title, &format, false).await
    }

    /// Creates a problem published to the standalone problemset
    /// (`is_public = true`): any authenticated user can read and submit to it
    /// without a contest. Use this when a test's plain user legitimately
    /// submits outside a contest.
    pub async fn create_public_problem(&self, token: &str, title: &str) -> i32 {
        let format = self.profile.checker_format.clone();
        self.create_problem_with(token, title, &format, true).await
    }

    pub async fn create_problem_with_checker_format(
        &self,
        token: &str,
        title: &str,
        checker_format: &str,
    ) -> i32 {
        self.create_problem_with(token, title, checker_format, false)
            .await
    }

    async fn create_problem_with(
        &self,
        token: &str,
        title: &str,
        checker_format: &str,
        is_public: bool,
    ) -> i32 {
        let res = self
            .post_with_token(
                "/api/v1/problems",
                &serde_json::json!({
                    "title": title,
                    "content": "## Description\nSolve this.",
                    "time_limit": 2000,
                    "memory_limit": 262144,
                    "problem_type": self.profile.problem_type,
                    "default_contest_type": self.profile.contest_type,
                    "checker_format": checker_format,
                    "is_public": is_public,
                }),
                token,
            )
            .await;
        assert_eq!(res.status, 201, "create_problem failed: {}", res.text);
        res.id()
    }

    /// A sample test case for a sum problem: input `5\n1 2 3 4 5`, answer
    /// `15\n`, final newline included, so a byte-exact checker accepts what a
    /// correct solution prints.
    pub async fn create_test_case(&self, problem_id: i32, token: &str) -> i32 {
        self.create_test_case_with(problem_id, "5\n1 2 3 4 5", "15\n", 10, true, token)
            .await
    }

    pub async fn create_test_case_with(
        &self,
        problem_id: i32,
        input: &str,
        expected_output: &str,
        score: i32,
        is_sample: bool,
        token: &str,
    ) -> i32 {
        let res = self
            .post_with_token(
                &format!("/api/v1/problems/{problem_id}/test-cases"),
                &serde_json::json!({
                    "input": input,
                    "expected_output": expected_output,
                    "score": score,
                    "is_sample": is_sample,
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
                "/api/v1/contests",
                &serde_json::json!({
                    "title": title,
                    "description": "Contest description",
                    "activate_time": "2020-01-01T00:00:00Z",
                    "start_time": "2020-01-01T00:00:00Z",
                    "end_time": "2099-01-02T00:00:00Z",
                    "is_public": is_public,
                    "submissions_visible": submissions_visible,
                    "contest_type": self.profile.contest_type,
                }),
                token,
            )
            .await;
        assert_eq!(res.status, 201, "create_contest failed: {}", res.text);
        res.id()
    }

    /// Inserts a submission to `seed.contest_id` already judged, with its
    /// current judgement, as if made at `seed.created_at` and judged two
    /// seconds later: a contest's history without judging it, at the times
    /// a test needs. Returns its id.
    pub async fn seed_judged_submission(&self, seed: JudgedSeed) -> i32 {
        use sea_orm::{ActiveModelTrait, Set};
        use server::entity::{submission, submission_judgement};
        let judged_at = seed.created_at + chrono::Duration::seconds(2);
        let row = submission::ActiveModel {
            files: Set(serde_json::json!([{ "filename": "main.cpp", "content": "int main() {}" }])),
            language: Set("cpp".into()),
            user_id: Set(seed.user_id),
            problem_id: Set(seed.problem_id),
            contest_id: Set(Some(seed.contest_id)),
            contest_type: Set(seed.contest_type.clone()),
            status: Set(seed.status),
            verdict: Set(seed.verdict.clone()),
            score: Set(Some(seed.score)),
            judge_epoch: Set(1),
            max_judge_epoch: Set(1),
            created_at: Set(seed.created_at),
            judged_at: Set(Some(judged_at)),
            ..Default::default()
        }
        .insert(&self.db)
        .await
        .expect("insert a judged submission");
        submission_judgement::ActiveModel {
            submission_id: Set(row.id),
            version: Set(1),
            is_current: Set(true),
            is_finalized: Set(true),
            triggered_by_user_id: Set(None),
            status: Set(seed.status),
            verdict: Set(seed.verdict),
            score: Set(Some(seed.score)),
            judge_epoch: Set(1),
            created_at: Set(seed.created_at),
            finalized_at: Set(Some(judged_at)),
            ..Default::default()
        }
        .insert(&self.db)
        .await
        .expect("insert its judgement");
        row.id
    }

    pub async fn create_typed_contest(
        &self,
        token: &str,
        title: &str,
        contest_type: &str,
        is_public: bool,
        submissions_visible: bool,
    ) -> i32 {
        let res = self
            .post_with_token(
                "/api/v1/contests",
                &serde_json::json!({
                    "title": title,
                    "description": "Contest description",
                    "activate_time": "2020-01-01T00:00:00Z",
                    "start_time": "2020-01-01T00:00:00Z",
                    "end_time": "2099-01-02T00:00:00Z",
                    "is_public": is_public,
                    "submissions_visible": submissions_visible,
                    "contest_type": contest_type,
                }),
                token,
            )
            .await;
        assert_eq!(res.status, 201, "create_typed_contest failed: {}", res.text);
        res.id()
    }

    pub async fn add_problem_to_contest(&self, contest_id: i32, problem_id: i32, token: &str) {
        self.add_problem_to_contest_with_label(contest_id, problem_id, "A", token)
            .await;
    }

    pub async fn add_problem_to_contest_with_label(
        &self,
        contest_id: i32,
        problem_id: i32,
        label: &str,
        token: &str,
    ) {
        let res = self
            .post_with_token(
                &format!("/api/v1/contests/{contest_id}/problems"),
                &serde_json::json!({ "problem_id": problem_id, "label": label }),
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
                &format!("/api/v1/contests/{contest_id}/register"),
                &serde_json::json!({}),
                token,
            )
            .await;
        assert_eq!(res.status, 201, "register_for_contest failed: {}", res.text);
    }

    pub async fn create_submission(
        &self,
        problem_id: i32,
        token: &str,
        language: &str,
        code: &str,
    ) -> i32 {
        let filename = self.profile.filename(language);
        let res = self
            .post_with_token(
                &format!("/api/v1/problems/{problem_id}/submissions"),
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

    pub async fn create_contest_submission(
        &self,
        contest_id: i32,
        problem_id: i32,
        token: &str,
        language: &str,
        code: &str,
    ) -> i32 {
        let filename = self.profile.filename(language);
        let res = self
            .post_with_token(
                &format!("/api/v1/contests/{contest_id}/problems/{problem_id}/submissions"),
                &serde_json::json!({
                    "files": [{"filename": filename, "content": code}],
                    "language": language,
                }),
                token,
            )
            .await;
        assert_eq!(
            res.status, 201,
            "create_contest_submission failed: {}",
            res.text
        );
        res.id()
    }

    pub async fn wait_for_submission_terminal(
        &self,
        submission_id: i32,
        token: &str,
        timeout_secs: u64,
    ) -> TestResponse {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_secs);
        loop {
            let res = self
                .get_with_token(&format!("/api/v1/submissions/{submission_id}"), token)
                .await;
            assert_eq!(res.status, 200, "Failed to get submission: {}", res.text);

            let status = res.body["status"].as_str().unwrap_or("");
            if matches!(status, "Judged" | "CompilationError" | "SystemError") {
                return res;
            }

            assert!(
                tokio::time::Instant::now() < deadline,
                "Submission {submission_id} did not reach terminal state within {timeout_secs}s. \
                 Last status: {status}, body: {}",
                res.text
            );

            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// Waits until the submission's latest judgement, the one its last
    /// rejudge opened, is its current one and the submission shows its
    /// result, and returns the submission. A rejudge of a submission that
    /// shows a result keeps showing that result until the new judgement is
    /// final, so waiting for a terminal status alone would read the old one.
    pub async fn wait_for_rejudge_applied(
        &self,
        submission_id: i32,
        token: &str,
        timeout_secs: u64,
    ) -> TestResponse {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_secs);
        loop {
            let judgements = self
                .get_with_token(
                    &format!("/api/v1/submissions/{submission_id}/judgements"),
                    token,
                )
                .await;
            assert_eq!(
                judgements.status, 200,
                "Failed to list judgements: {}",
                judgements.text
            );
            let latest_is_current = judgements
                .body
                .as_array()
                .and_then(|all| all.iter().max_by_key(|j| j["version"].as_i64()))
                .is_some_and(|j| j["is_current"].as_bool() == Some(true));
            let res = self
                .get_with_token(&format!("/api/v1/submissions/{submission_id}"), token)
                .await;
            assert_eq!(res.status, 200, "Failed to get submission: {}", res.text);
            let status = res.body["status"].as_str().unwrap_or("");
            if latest_is_current && matches!(status, "Judged" | "CompilationError" | "SystemError")
            {
                return res;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "Submission {submission_id}'s rejudge was not applied within {timeout_secs}s. \
                 Judgements: {}, submission: {}",
                judgements.text,
                res.text
            );
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    pub async fn wait_for_code_run_terminal(
        &self,
        code_run_id: i32,
        token: &str,
        timeout_secs: u64,
    ) -> TestResponse {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_secs);
        loop {
            let res = self
                .get_with_token(&format!("/api/v1/code-runs/{code_run_id}"), token)
                .await;
            assert_eq!(res.status, 200, "Failed to get code run: {}", res.text);

            let status = res.body["status"].as_str().unwrap_or("");
            if matches!(status, "Judged" | "CompilationError" | "SystemError") {
                return res;
            }

            assert!(
                tokio::time::Instant::now() < deadline,
                "Code run {code_run_id} did not reach terminal state within {timeout_secs}s. \
                 Last status: {status}, body: {}",
                res.text
            );

            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
}

/// Each kind of key a plugin names in its own packs, with the kind as its
/// identifier keys write it (`identifier.<kind>.<key>`). A language and a
/// checker language carry the display name their resolver registers, so no
/// pack names them.
const NAMED_BY_PACKS: [(broccoli_api_types::visibility::Provided, &str); 3] = [
    (
        broccoli_api_types::visibility::Provided::ContestType,
        "contestType",
    ),
    (
        broccoli_api_types::visibility::Provided::ProblemType,
        "problemType",
    ),
    (
        broccoli_api_types::visibility::Provided::CheckerFormat,
        "checker",
    ),
];

/// Asserts that every contest type, problem type and checker format
/// `plugin_id` registers on this server has its `identifier.<kind>.<key>`
/// text in every pack the plugin ships, so no picker or page shows a raw key
/// in any language. Panics if the plugin registers none of them.
pub async fn assert_provided_keys_named(app: &E2eTestApp, plugin_id: &str) {
    let state = app.state();
    let loaded = server::providers::Loaded::here(&state.registries).await;
    let registry = state.plugins.get_registry().read().unwrap();
    let entry = registry
        .get(plugin_id)
        .unwrap_or_else(|| panic!("{plugin_id} is not loaded"));

    let mut keys = 0;
    let mut missing = Vec::new();
    for (kind, kind_key) in NAMED_BY_PACKS {
        for (key, plugin_ids) in loaded.of(kind) {
            if !plugin_ids.iter().any(|id| id == plugin_id) {
                continue;
            }
            keys += 1;
            let text = format!("identifier.{kind_key}.{key}");
            if entry.translations.is_empty() {
                missing.push(format!("{plugin_id} ships no pack to name {text}"));
            }
            for (locale, pack) in &entry.translations {
                if pack.get(&text).is_none() {
                    missing.push(format!("{plugin_id} ({locale}) has no {text}"));
                }
            }
        }
    }
    assert!(keys > 0, "{plugin_id} registers no named key");
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An in-process worker locks its box ids where a worker is told to, not
    /// in a temp dir of its own.
    #[test]
    fn an_e2e_worker_locks_its_box_ids_where_a_worker_is_told_to() {
        let dir = tempfile::tempdir().unwrap();
        let lock_dir = dir.path().join("box-ids");
        SandboxBackend::Mock.box_ids_at(Some(&lock_dir), "/nonexistent/isolate");
        assert!(lock_dir.join("probe.lock").is_file());
    }
}

/// The enablement route of the scope `config_path` configures a plugin at.
fn enablement_path(config_path: &str) -> String {
    let (scope, rest) = config_path
        .split_once("/config/")
        .unwrap_or_else(|| panic!("{config_path} is not a config route"));
    if scope.starts_with("/api/v1/admin/plugins/") {
        return format!("{scope}/enablement");
    }
    let plugin = rest
        .split('/')
        .next()
        .filter(|plugin| !plugin.is_empty())
        .unwrap_or_else(|| panic!("{config_path} names no plugin"));
    format!("{scope}/enablement/{plugin}")
}

#[cfg(test)]
mod enablement_path_tests {
    use super::enablement_path;

    #[test]
    fn each_config_route_has_its_scope_s_enablement_route() {
        assert_eq!(
            enablement_path("/api/v1/problems/3/config/sample-a/limits"),
            "/api/v1/problems/3/enablement/sample-a"
        );
        assert_eq!(
            enablement_path("/api/v1/contests/2/problems/3/config/sample-b/scoring"),
            "/api/v1/contests/2/problems/3/enablement/sample-b"
        );
        assert_eq!(
            enablement_path("/api/v1/admin/plugins/sample-c/config/sample-c"),
            "/api/v1/admin/plugins/sample-c/enablement"
        );
    }
}
