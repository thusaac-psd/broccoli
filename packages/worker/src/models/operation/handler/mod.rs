use super::cache_leader::CacheLeaderElector;
use super::file_cacher::FileCacher;
use super::sandbox::SandboxManager;
use super::task_cache::TaskCacheStore;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

mod box_id;
pub use box_id::{BoxIdError, BoxIds, isolate_num_boxes};
mod box_lock_dir;
pub use box_lock_dir::{BoxLockDirError, box_lock_dir};
mod caching;
mod channels;
mod environment;
mod execution;
mod metrics;
mod paths;
mod start_probe;
mod teardown;

use crate::toolchain_fingerprint::{SharedFingerprint, ToolchainFingerprint};

pub struct OperationHandler {
    sandbox_manager: Arc<dyn SandboxManager + Send + Sync>,
    file_cacher: Arc<dyn FileCacher>,
    cache: CompileCache,
    metrics: common::metrics::Metrics,
    /// Directory holding worker-local platform tools (e.g. `broccoli-compare`).
    /// `MountSource::PlatformTool { name }` resolves to `<tools_dir>/<name>`.
    /// `None` until configured via [`OperationHandler::with_tools_dir`].
    tools_dir: Option<PathBuf>,
    /// The host's box ids.
    box_ids: Arc<BoxIds>,
    /// Removals of earlier operations' sandboxes still running.
    teardown: teardown::Teardown,
    /// The runs this handler times, which work fetched ahead waits out.
    timed_runs: super::timed_runs::TimedRuns,
}

/// How a handler shares cacheable step outputs (compiles) with other
/// workers.
pub struct CompileCache {
    /// Cached outputs, by cache key.
    pub store: Arc<dyn TaskCacheStore>,
    /// Elects one worker to run a key while the others wait for its result.
    pub leader: Arc<dyn CacheLeaderElector>,
    /// How often a waiting follower polls `store` for the leader's result.
    pub follower_poll_interval: Duration,
    /// How long a follower waits on a leader that keeps the key without
    /// storing a result, before running the step itself.
    pub follower_max_wait: Duration,
    /// Part of every cache key, so only matching toolchains share outputs.
    pub toolchain_fingerprint: SharedFingerprint,
    /// The contents of the program each cached step runs, also part of its
    /// key: a compiler no version probe covers still keys its own outputs.
    pub program_hashes: Arc<crate::toolchain_fingerprint::ProgramHashes>,
}

impl CompileCache {
    /// A cache in `store` that no other worker coordinates on.
    pub fn local(
        store: Arc<dyn TaskCacheStore>,
        toolchain_fingerprint: ToolchainFingerprint,
    ) -> Self {
        Self {
            store,
            leader: Arc::new(super::cache_leader::NoopCacheLeaderElector),
            follower_poll_interval: Duration::from_millis(250),
            follower_max_wait: Duration::from_secs(30),
            toolchain_fingerprint: toolchain_fingerprint.into(),
            program_hashes: Default::default(),
        }
    }
}

struct EnvironmentList {
    id: String,
    /// This environment's box id, held until the environment is dropped.
    box_id: box_id::BoxId,
    working_dir: PathBuf,
}

impl EnvironmentList {
    fn new(id: String, box_id: box_id::BoxId, working_dir: PathBuf) -> Self {
        Self {
            id,
            box_id,
            working_dir,
        }
    }
}

struct StepMetricRecord {
    start: std::time::Instant,
    step_kind: &'static str,
    outcome: &'static str,
    sandbox_status: String,
    exit_kind: &'static str,
    killed: bool,
    cg_oom_killed: bool,
}
