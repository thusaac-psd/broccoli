use super::super::models::{Step, StepCacheConfig, TaskExecutionResult};
use super::super::sandbox::ExecutionResult;
use super::super::task_cache::{TaskCachePutOutcome, compute_cache_key};
use super::metrics::{cached_output_materialization_path_kind, step_kind};
use super::paths::{BoxFile, box_files, safe_join};
use super::{EnvironmentList, OperationHandler};
use anyhow::{Context, Result};
use opentelemetry::KeyValue;
use std::collections::HashMap;
use std::path::Path;
use tracing::{debug, info, warn};

impl OperationHandler {
    pub(super) async fn ensure_cache_key(
        &self,
        step: &Step,
        environments: &HashMap<String, EnvironmentList>,
        cache_spec: &StepCacheConfig,
        cache_key_cache: &mut Option<String>,
    ) -> Option<String> {
        if let Some(k) = cache_key_cache {
            return Some(k.clone());
        }
        let env = environments.get(&step.env_ref)?;
        match self
            .build_cache_key(&env.working_dir, &step.argv, &cache_spec.key_inputs)
            .await
        {
            Ok(key) => {
                *cache_key_cache = Some(key.clone());
                Some(key)
            }
            Err(e) => {
                debug!(step_id = %step.id, error = %e, "Failed to compute cache key");
                None
            }
        }
    }

    /// Restore cached outputs from the task cache outputs map into the env's
    /// working directory. Returns `Some(TaskExecutionResult)` on success, or
    /// `None` if any file restore failed (in which case the caller should
    /// fall through to normal execution).
    async fn restore_cached_outputs(
        &self,
        step: &Step,
        env: &EnvironmentList,
        cached_outputs: HashMap<String, String>,
        cache_key: &str,
    ) -> Option<TaskExecutionResult> {
        for (filename, content_hash) in &cached_outputs {
            let dest = match safe_join(&env.working_dir, filename) {
                Ok(p) => p,
                Err(e) => {
                    warn!(step_id = %step.id, error = %e, "Unsafe cached output path");
                    return None;
                }
            };
            if let Some(parent) = dest.parent()
                && let Err(e) = tokio::fs::create_dir_all(parent).await
            {
                warn!(step_id = %step.id, error = %e, "Failed to create parent dir for cached output");
                return None;
            }
            let materialization_start = std::time::Instant::now();
            if let Err(e) = self.file_cacher.fetch_to_path(content_hash, &dest).await {
                warn!(
                    step_id = %step.id,
                    file = %filename,
                    error = %e,
                    "Failed to restore cached output, falling back to execution"
                );
                return None;
            }
            self.metrics.file_materialization_copy_seconds.record(
                materialization_start.elapsed().as_secs_f64(),
                &[
                    KeyValue::new("source.kind", "blob"),
                    KeyValue::new("path_kind", cached_output_materialization_path_kind()),
                    KeyValue::new("outcome", "success"),
                ],
            );
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                // Restore the cached compile output as 0o755 (owner rwx + world
                // r-x) - never a mode that lacks the execute bit. fetch_to_path
                // hard-links `dest` to the content-addressed on-disk blob, so in
                // an nproc>=2 op (or under concurrent judging) the SAME binary is
                // shared by one inode across boxes. chmod acts on the inode, not
                // the path: if any op drives that shared inode through a no-exec
                // state (e.g. 0o644) while another box is exec'ing it, the run
                // fails with `execve(...): Permission denied` (exit 127) -> a
                // spurious RuntimeError. Keeping every cache/restore perm
                // execute-inclusive (see file_cacher::ensure_world_readable, also
                // 0o755) keeps the shared inode owner-x at all times, closing the
                // race window. Reproduced at 56% failure with a no-x (0o644)
                // lifecycle; 0% once every perm retains the execute bit.
                if let Err(e) =
                    std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755))
                {
                    warn!(path = %dest.display(), error = %e, "Failed to set permissions on cached output file");
                }
            }
        }

        info!(step_id = %step.id, cache_key = %cache_key, "Cache hit — skipped execution");
        Some(TaskExecutionResult {
            task_id: step.id.clone(),
            success: true,
            sandbox_result: ExecutionResult::default(),
            collected_outputs: cached_outputs,
        })
    }

    pub(super) async fn try_cache_hit(
        &self,
        step: &Step,
        environments: &HashMap<String, EnvironmentList>,
        cache_spec: &StepCacheConfig,
        cache_key_cache: &mut Option<String>,
    ) -> Option<TaskExecutionResult> {
        let env = environments.get(&step.env_ref)?;
        let cache_key = self
            .ensure_cache_key(step, environments, cache_spec, cache_key_cache)
            .await?;

        let cache_start = std::time::Instant::now();
        let cached_outputs = match self.cache.store.get(&cache_key).await {
            Ok(Some(outputs)) => {
                self.record_task_cache_metric(cache_start, "get", "hit");
                outputs
            }
            Ok(None) => {
                self.record_task_cache_metric(cache_start, "get", "miss");
                debug!(step_id = %step.id, cache_key = %cache_key, "Cache miss");
                return None;
            }
            Err(e) => {
                self.record_task_cache_metric(cache_start, "get", "error");
                warn!(step_id = %step.id, error = %e, "Cache lookup failed, executing normally");
                return None;
            }
        };

        self.restore_cached_outputs(step, env, cached_outputs, &cache_key)
            .await
    }

    /// As a follower, poll task_cache for the leader's stored entry while the
    /// leader still holds its lock. Returns `Some(TaskExecutionResult)` if we
    /// restored the cached outputs; `None` once the leader is gone without
    /// storing anything, on timeout, or on any failure (caller then executes
    /// the step itself).
    pub(super) async fn follower_poll_loop(
        &self,
        step: &Step,
        environments: &HashMap<String, EnvironmentList>,
        cache_key: &str,
    ) -> Option<TaskExecutionResult> {
        let env = environments.get(&step.env_ref)?;
        let deadline = tokio::time::Instant::now() + self.cache.follower_max_wait;
        loop {
            tokio::time::sleep(self.cache.follower_poll_interval).await;
            // Read the lock before the cache: a leader stores before it
            // releases, so a lock already gone means its entry, if any, is
            // in the cache by the time we read it.
            let leader_running = match self.cache.leader.is_held(cache_key).await {
                Ok(held) => held,
                Err(e) => {
                    warn!(step_id = %step.id, error = %e, "Follower could not see the cache leader");
                    return None;
                }
            };
            let cache_start = std::time::Instant::now();
            match self.cache.store.get(cache_key).await {
                Ok(Some(outputs)) => {
                    self.record_task_cache_metric(cache_start, "get", "follower_hit");
                    return self
                        .restore_cached_outputs(step, env, outputs, cache_key)
                        .await;
                }
                Ok(None) => {
                    self.record_task_cache_metric(cache_start, "get", "follower_miss");
                }
                Err(e) => {
                    self.record_task_cache_metric(cache_start, "get", "follower_error");
                    warn!(step_id = %step.id, error = %e, "Follower cache poll failed");
                    return None;
                }
            }
            if !leader_running {
                debug!(step_id = %step.id, cache_key = %cache_key, "cache-leader: leader finished without storing a result");
                return None;
            }
            if tokio::time::Instant::now() >= deadline {
                warn!(step_id = %step.id, cache_key = %cache_key, "cache-leader: follower timed out");
                return None;
            }
        }
    }

    pub(super) async fn store_in_cache(
        &self,
        step: &Step,
        environments: &HashMap<String, EnvironmentList>,
        cache_spec: &StepCacheConfig,
        existing_hashes: &HashMap<String, String>,
        cache_key_cache: &mut Option<String>,
    ) {
        let env = match environments.get(&step.env_ref) {
            Some(e) => e,
            None => return,
        };

        let cache_key = match self
            .ensure_cache_key(step, environments, cache_spec, cache_key_cache)
            .await
        {
            Some(k) => k,
            None => {
                warn!(step_id = %step.id, "Failed to compute cache key for storage");
                return;
            }
        };

        let mut files = Vec::new();
        for output in &cache_spec.outputs {
            match box_files(&env.working_dir, output).await {
                Ok(found) if found.is_empty() => {
                    debug!(step_id = %step.id, ?output, "Cache output not found, skipping cache store");
                    return;
                }
                Ok(found) => files.extend(found),
                Err(e) => {
                    warn!(step_id = %step.id, error = %e, "Could not resolve a cache output");
                    return;
                }
            }
        }
        let mut output_hashes = HashMap::new();
        for BoxFile { relative, real } in files {
            if let Some(hash) = existing_hashes.get(&relative) {
                output_hashes.insert(relative, hash.clone());
                continue;
            }
            match self.file_cacher.upload_from_path(&real).await {
                Ok(hash) => {
                    output_hashes.insert(relative, hash);
                }
                Err(e) => {
                    warn!(step_id = %step.id, file = %relative, error = %e, "Failed to upload output for cache");
                    return;
                }
            }
        }

        let cache_start = std::time::Instant::now();
        match self.cache.store.put(&cache_key, output_hashes).await {
            Ok(TaskCachePutOutcome::Inserted) => {
                self.record_task_cache_metric(cache_start, "put", "success");
                info!(step_id = %step.id, cache_key = %cache_key, "Stored step outputs in task cache");
            }
            Ok(TaskCachePutOutcome::AlreadyExists) => {
                self.record_task_cache_metric(cache_start, "put", "already_exists");
                self.metrics
                    .worker_compile_cache_redundancy_total
                    .add(1, &[KeyValue::new("step.kind", step_kind(step))]);
                info!(step_id = %step.id, cache_key = %cache_key, "Skipped redundant compile-cache store");
            }
            Err(e) => {
                self.record_task_cache_metric(cache_start, "put", "error");
                warn!(step_id = %step.id, error = %e, "Failed to store task cache entry");
            }
        }
    }

    async fn build_cache_key(
        &self,
        working_dir: &Path,
        argv: &[String],
        key_inputs: &[String],
    ) -> Result<String> {
        let fingerprint = self.cache.toolchain_fingerprint.current();
        let fingerprint = fingerprint
            .cache_key_part()
            .context("Toolchain fingerprint is unreliable; compile cache disabled")?;
        let program = self.cache.program_hashes.of_command(argv).await;
        let fingerprint = format!("{fingerprint}\0{program}");
        let mut input_files = Vec::new();
        for filename in key_inputs {
            let path = safe_join(working_dir, filename)?;
            let content = tokio::fs::read(&path)
                .await
                .with_context(|| format!("Failed to read cache key input: {}", path.display()))?;
            input_files.push((filename.clone(), content));
        }
        Ok(compute_cache_key(&fingerprint, argv, &input_files))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::operation::file_cacher::NoopFileCacher;
    use crate::models::operation::sandbox::mock::MockSandboxManager;
    use crate::models::operation::task_cache::NoopTaskCacheStore;
    use crate::toolchain_fingerprint::ToolchainFingerprint;

    fn handler(fingerprint: ToolchainFingerprint) -> OperationHandler {
        let (metrics, _provider) =
            common::observability::init_metrics_local("broccoli-worker-test");
        OperationHandler::new(
            Box::new(MockSandboxManager::new(std::env::temp_dir())),
            Box::new(NoopFileCacher),
            Box::new(NoopTaskCacheStore),
            fingerprint,
            metrics,
        )
    }

    /// A compile step whose runs are counted in `runs`, outside its box.
    fn counted_build(runs: &Path) -> crate::models::operation::models::OperationTask {
        use crate::models::operation::models::{
            Environment, IOConfig, OperationTask, OutputSpec, RunOptions, SessionFile, Step,
            StepKind,
        };
        let script = format!("echo run >> {}; echo built > out.bin", runs.display());
        OperationTask {
            environments: vec![Environment {
                id: "env".into(),
                files_in: vec![(
                    "main.c".into(),
                    SessionFile::Content {
                        content: "int main() {}".into(),
                    },
                )],
            }],
            tasks: vec![Step {
                id: "build".into(),
                kind: StepKind::Compile,
                env_ref: "env".into(),
                argv: vec!["sh".into(), "-c".into(), script],
                conf: RunOptions::default(),
                io: IOConfig::default(),
                collect: vec![OutputSpec::file("out.bin")],
                depends_on: vec![],
                cache: Some(StepCacheConfig {
                    key_inputs: vec!["main.c".into()],
                    outputs: vec![OutputSpec::file("out.bin")],
                }),
                mounts: vec![],
                start_failure: None,
            }],
            channels: vec![],
            target_worker_id: None,
            evaluate_batch_id: None,
            test_case_id: None,
            arbiter: None,
        }
    }

    #[tokio::test]
    async fn a_memoized_hit_whose_blob_is_gone_runs_the_step_again() {
        use crate::models::operation::file_cacher::BlobStoreFileCacher;
        use crate::models::operation::task_cache::MemoizedTaskCacheStore;
        use common::storage::{BlobStore, ContentHash, filesystem::FilesystemBlobStore};

        let dir = tempfile::tempdir().unwrap();
        let cache_dir = dir.path().join("cache");
        let store = std::sync::Arc::new(
            FilesystemBlobStore::new(dir.path().join("blobs"), 1_000_000)
                .await
                .unwrap(),
        );
        let file_cacher =
            BlobStoreFileCacher::new(store.clone(), cache_dir.clone(), 1_000_000, None)
                .await
                .unwrap();
        let (metrics, _provider) =
            common::observability::init_metrics_local("broccoli-worker-test");
        let handler = OperationHandler::new(
            Box::new(MockSandboxManager::new(dir.path().join("boxes"))),
            Box::new(file_cacher),
            Box::new(MemoizedTaskCacheStore::new(NoopTaskCacheStore)),
            ToolchainFingerprint::Known("fp".into()),
            metrics,
        );
        let runs = dir.path().join("runs");
        let op = counted_build(&runs);
        let run_count = || std::fs::read_to_string(&runs).unwrap().lines().count();

        let first = handler.execute(&op).await.unwrap();
        let hash = first.task_results["build"].collected_outputs["out.bin"].clone();
        assert!(handler.execute(&op).await.unwrap().success);
        assert_eq!(run_count(), 1, "the second build is a memoized hit");

        store
            .delete(&ContentHash::from_hex(&hash).unwrap())
            .await
            .unwrap();
        std::fs::remove_file(cache_dir.join(&hash)).unwrap();
        assert!(handler.execute(&op).await.unwrap().success);
        assert_eq!(run_count(), 2, "a hit whose blob is gone runs the step");

        assert!(handler.execute(&op).await.unwrap().success);
        assert_eq!(run_count(), 2, "the fresh outputs are memoized again");
    }

    /// A compile that writes class files whose names its language declares
    /// only as a glob, as `javac` does.
    fn counted_class_build(runs: &Path) -> crate::models::operation::models::OperationTask {
        use crate::models::operation::models::OutputSpec;
        let mut op = counted_build(runs);
        let step = &mut op.tasks[0];
        step.argv[2] = format!(
            "echo run >> {}; echo main > Main.class; echo inner > 'Main$Inner.class'",
            runs.display()
        );
        step.collect = vec![OutputSpec::Glob("*.class".into())];
        step.cache.as_mut().unwrap().outputs = vec![OutputSpec::Glob("*.class".into())];
        op
    }

    #[tokio::test]
    async fn a_compile_whose_outputs_are_a_glob_is_collected_and_cached() {
        use crate::models::operation::file_cacher::BlobStoreFileCacher;
        use crate::models::operation::task_cache::MemoizedTaskCacheStore;
        use common::storage::filesystem::FilesystemBlobStore;

        let dir = tempfile::tempdir().unwrap();
        let store = std::sync::Arc::new(
            FilesystemBlobStore::new(dir.path().join("blobs"), 1_000_000)
                .await
                .unwrap(),
        );
        let file_cacher =
            BlobStoreFileCacher::new(store, dir.path().join("cache"), 1_000_000, None)
                .await
                .unwrap();
        let (metrics, _provider) =
            common::observability::init_metrics_local("broccoli-worker-test");
        let handler = OperationHandler::new(
            Box::new(MockSandboxManager::new(dir.path().join("boxes"))),
            Box::new(file_cacher),
            Box::new(MemoizedTaskCacheStore::new(NoopTaskCacheStore)),
            ToolchainFingerprint::Known("fp".into()),
            metrics,
        );
        let runs = dir.path().join("runs");
        let op = counted_class_build(&runs);
        let run_count = || std::fs::read_to_string(&runs).unwrap().lines().count();

        let first = handler.execute(&op).await.unwrap();
        assert!(first.success);
        let mut collected: Vec<_> = first.task_results["build"]
            .collected_outputs
            .keys()
            .cloned()
            .collect();
        collected.sort();
        assert_eq!(collected, ["Main$Inner.class", "Main.class"]);

        let second = handler.execute(&op).await.unwrap();
        assert!(second.success);
        assert_eq!(run_count(), 1, "the second compile is a cache hit");
        assert_eq!(
            second.task_results["build"].collected_outputs,
            first.task_results["build"].collected_outputs,
            "the hit restores every class file the glob matched"
        );
    }

    /// Elects among the handlers of one process, so a test can run a leader
    /// and its followers side by side. It counts the polls of the followers,
    /// the only callers of `is_held`.
    #[derive(Default)]
    struct OneHostElector {
        held: std::sync::Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
        polls: std::sync::atomic::AtomicUsize,
        polled: tokio::sync::Notify,
    }

    #[async_trait::async_trait]
    impl crate::models::operation::cache_leader::CacheLeaderElector for OneHostElector {
        async fn acquire(
            &self,
            cache_key: &str,
        ) -> Result<crate::models::operation::cache_leader::LeaderRole, String> {
            use crate::models::operation::cache_leader::{LeaderLease, LeaderRole};
            if !self.held.lock().unwrap().insert(cache_key.to_string()) {
                return Ok(LeaderRole::Follower);
            }
            let held = self.held.clone();
            let key = cache_key.to_string();
            Ok(LeaderRole::Leader(LeaderLease::releasing_with(move || {
                held.lock().unwrap().remove(&key);
            })))
        }

        async fn is_held(&self, cache_key: &str) -> Result<bool, String> {
            self.polls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.polled.notify_one();
            Ok(self.held.lock().unwrap().contains(cache_key))
        }
    }

    /// A task cache the handlers of one test share.
    #[derive(Default)]
    struct SharedTaskCache(std::sync::Mutex<HashMap<String, HashMap<String, String>>>);

    #[async_trait::async_trait]
    impl crate::models::operation::task_cache::TaskCacheStore for SharedTaskCache {
        async fn get(&self, cache_key: &str) -> Result<Option<HashMap<String, String>>, String> {
            Ok(self.0.lock().unwrap().get(cache_key).cloned())
        }

        async fn put(
            &self,
            cache_key: &str,
            outputs: HashMap<String, String>,
        ) -> Result<crate::models::operation::task_cache::TaskCachePutOutcome, String> {
            use crate::models::operation::task_cache::TaskCachePutOutcome;
            let mut entries = self.0.lock().unwrap();
            if entries.contains_key(cache_key) {
                return Ok(TaskCachePutOutcome::AlreadyExists);
            }
            entries.insert(cache_key.to_string(), outputs);
            Ok(TaskCachePutOutcome::Inserted)
        }
    }

    /// Long enough that a follower reaching it has plainly waited for a
    /// result that never came.
    const FOLLOWER_MAX_WAIT: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

    /// The gate every run of a [`GatedSandbox`] waits at until the test opens
    /// it.
    struct Gate {
        runs: std::sync::atomic::AtomicUsize,
        entered: tokio::sync::Notify,
        open: tokio::sync::watch::Sender<bool>,
    }

    impl Gate {
        fn closed() -> std::sync::Arc<Self> {
            std::sync::Arc::new(Self {
                runs: Default::default(),
                entered: Default::default(),
                open: tokio::sync::watch::channel(false).0,
            })
        }
    }

    /// A sandbox whose runs wait at `gate`, then end with `exit_code` without
    /// running anything.
    struct GatedSandbox {
        boxes: MockSandboxManager,
        gate: std::sync::Arc<Gate>,
        exit_code: i32,
    }

    #[async_trait::async_trait]
    impl crate::models::operation::sandbox::SandboxManager for GatedSandbox {
        async fn create_sandbox(
            &self,
            id: Option<&str>,
        ) -> Result<std::path::PathBuf, crate::models::operation::sandbox::error::SandboxError>
        {
            self.boxes.create_sandbox(id).await
        }

        async fn remove_sandbox(
            &self,
            id: &str,
        ) -> Result<(), crate::models::operation::sandbox::error::SandboxError> {
            self.boxes.remove_sandbox(id).await
        }

        async fn execute_until(
            &self,
            _box_id: &str,
            _argv: Vec<String>,
            _run_options: &crate::models::operation::sandbox::RunOptions,
            _stop: crate::models::operation::sandbox::Stop,
        ) -> Result<ExecutionResult, crate::models::operation::sandbox::error::SandboxError>
        {
            self.gate
                .runs
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.gate.entered.notify_one();
            let mut open = self.gate.open.subscribe();
            open.wait_for(|open| *open).await.unwrap();
            Ok(ExecutionResult {
                exit_code: Some(self.exit_code),
                ..ExecutionResult::default()
            })
        }
    }

    /// What two workers that ran one step side by side did.
    struct SideBySide {
        succeeded: [bool; 2],
        runs: usize,
        follower_polls: usize,
        slowest: std::time::Duration,
    }

    /// Runs `op` on two workers that share one elector and one task cache: the
    /// first leads, held at its sandbox's gate, the second starts once the
    /// first is running and follows, and the gate opens once the follower has
    /// polled. Every run ends with `exit_code`.
    async fn run_on_two_workers(
        dir: &Path,
        op: &crate::models::operation::models::OperationTask,
        exit_code: i32,
    ) -> SideBySide {
        use super::super::CompileCache;
        use crate::models::operation::file_cacher::BlobStoreFileCacher;
        use common::storage::filesystem::FilesystemBlobStore;

        let elector = std::sync::Arc::new(OneHostElector::default());
        let task_cache = std::sync::Arc::new(SharedTaskCache::default());
        let gate = Gate::closed();
        let blobs = std::sync::Arc::new(
            FilesystemBlobStore::new(dir.join("blobs"), 1_000_000)
                .await
                .unwrap(),
        );
        let mut handlers = Vec::new();
        for worker in ["leader", "follower"] {
            let file_cacher = BlobStoreFileCacher::new(
                blobs.clone(),
                dir.join(worker).join("cache"),
                1_000_000,
                None,
            )
            .await
            .unwrap();
            let (metrics, _provider) =
                common::observability::init_metrics_local("broccoli-worker-test");
            handlers.push(OperationHandler::with_compile_cache(
                Box::new(GatedSandbox {
                    boxes: MockSandboxManager::new(dir.join(worker).join("boxes")),
                    gate: gate.clone(),
                    exit_code,
                }),
                std::sync::Arc::new(file_cacher),
                CompileCache {
                    store: task_cache.clone(),
                    leader: elector.clone(),
                    follower_poll_interval: std::time::Duration::from_millis(250),
                    follower_max_wait: FOLLOWER_MAX_WAIT,
                    toolchain_fingerprint: ToolchainFingerprint::Known("fp".into()).into(),
                    program_hashes: Default::default(),
                },
                metrics,
            ));
        }
        let started = tokio::time::Instant::now();
        let leader = async {
            let result = handlers[0].execute(op).await.unwrap();
            (result.success, started.elapsed())
        };
        let follower = async {
            gate.entered.notified().await;
            let result = handlers[1].execute(op).await.unwrap();
            (result.success, started.elapsed())
        };
        // The paused clock reaches this bound only once every handler is
        // idle, so a second worker that never follows fails the test instead
        // of leaving both runs at the gate.
        let opener = async {
            let _ = tokio::time::timeout(FOLLOWER_MAX_WAIT, elector.polled.notified()).await;
            gate.open.send_replace(true);
        };
        let (leader, follower, ()) = tokio::join!(leader, follower, opener);
        SideBySide {
            succeeded: [leader.0, follower.0],
            runs: gate.runs.load(std::sync::atomic::Ordering::SeqCst),
            follower_polls: elector.polls.load(std::sync::atomic::Ordering::SeqCst),
            slowest: leader.1.max(follower.1),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_follower_whose_leader_fails_runs_the_step_without_waiting_out_its_wait() {
        let dir = tempfile::tempdir().unwrap();
        let op = counted_build(&dir.path().join("runs"));

        let ran = run_on_two_workers(dir.path(), &op, 1).await;

        assert_eq!(ran.succeeded, [false, false]);
        assert!(ran.follower_polls >= 1, "the second worker followed");
        assert_eq!(ran.runs, 2, "the follower runs the step itself");
        assert!(
            ran.slowest < FOLLOWER_MAX_WAIT,
            "the follower stops once the leader is gone, took {:?}",
            ran.slowest
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_follower_whose_leader_stores_nothing_runs_the_step_without_waiting_out_its_wait() {
        use crate::models::operation::models::OutputSpec;
        let dir = tempfile::tempdir().unwrap();
        let mut op = counted_build(&dir.path().join("runs"));
        op.tasks[0].cache.as_mut().unwrap().outputs = vec![OutputSpec::Glob("*.none".into())];

        let ran = run_on_two_workers(dir.path(), &op, 0).await;

        assert_eq!(ran.succeeded, [true, true]);
        assert!(ran.follower_polls >= 1, "the second worker followed");
        assert_eq!(ran.runs, 2, "the follower runs the step itself");
        assert!(
            ran.slowest < FOLLOWER_MAX_WAIT,
            "the follower stops once the leader is gone, took {:?}",
            ran.slowest
        );
    }

    /// A handler whose task cache the test can read back.
    async fn inspectable_handler(
        dir: &Path,
    ) -> (OperationHandler, std::sync::Arc<SharedTaskCache>) {
        use super::super::CompileCache;
        use crate::models::operation::file_cacher::BlobStoreFileCacher;
        use common::storage::filesystem::FilesystemBlobStore;

        let store = std::sync::Arc::new(
            FilesystemBlobStore::new(dir.join("blobs"), 1_000_000)
                .await
                .unwrap(),
        );
        let file_cacher = BlobStoreFileCacher::new(store, dir.join("cache"), 1_000_000, None)
            .await
            .unwrap();
        let task_cache = std::sync::Arc::new(SharedTaskCache::default());
        let (metrics, _provider) =
            common::observability::init_metrics_local("broccoli-worker-test");
        let handler = OperationHandler::with_compile_cache(
            Box::new(MockSandboxManager::new(dir.join("boxes"))),
            std::sync::Arc::new(file_cacher),
            CompileCache::local(task_cache.clone(), ToolchainFingerprint::Known("fp".into())),
            metrics,
        );
        (handler, task_cache)
    }

    /// The names of every file each cache entry holds, sorted.
    fn cached_names(cache: &SharedTaskCache) -> Vec<Vec<String>> {
        cache
            .0
            .lock()
            .unwrap()
            .values()
            .map(|outputs| {
                let mut names: Vec<_> = outputs.keys().cloned().collect();
                names.sort();
                names
            })
            .collect()
    }

    /// A compile whose script is `script`, collecting and caching `outputs`.
    fn build_with(
        runs: &Path,
        script: &str,
        outputs: Vec<crate::models::operation::models::OutputSpec>,
    ) -> crate::models::operation::models::OperationTask {
        let mut op = counted_build(runs);
        let step = &mut op.tasks[0];
        step.argv[2] = format!("echo run >> {}; {script}", runs.display());
        step.collect = outputs.clone();
        step.cache.as_mut().unwrap().outputs = outputs;
        op
    }

    /// Runs `op` once, bounded so a step that wedges on an output fails the
    /// test instead of hanging it.
    async fn execute_bounded(
        handler: &OperationHandler,
        op: &crate::models::operation::models::OperationTask,
    ) -> crate::models::operation::models::OperationResult {
        tokio::time::timeout(std::time::Duration::from_secs(60), handler.execute(op))
            .await
            .expect("resolving the step's outputs never blocks")
            .unwrap()
    }

    #[tokio::test]
    async fn a_file_output_symlinked_out_of_the_box_is_neither_collected_nor_cached() {
        use crate::models::operation::models::OutputSpec;
        let dir = tempfile::tempdir().unwrap();
        let secret = dir.path().join("secret");
        std::fs::write(&secret, "host secret").unwrap();
        let runs = dir.path().join("runs");
        let op = build_with(
            &runs,
            &format!("ln -s {} out.bin", secret.display()),
            vec![OutputSpec::file("out.bin")],
        );
        let (handler, cache) = inspectable_handler(dir.path()).await;

        let result = execute_bounded(&handler, &op).await;

        assert!(result.success);
        assert!(result.task_results["build"].collected_outputs.is_empty());
        assert!(
            cached_names(&cache).is_empty(),
            "a cache entry missing its output is never stored"
        );
    }

    #[tokio::test]
    async fn a_glob_match_symlinked_out_of_the_box_is_neither_collected_nor_cached() {
        use crate::models::operation::models::OutputSpec;
        let dir = tempfile::tempdir().unwrap();
        let secret = dir.path().join("secret");
        std::fs::write(&secret, "host secret").unwrap();
        let runs = dir.path().join("runs");
        let op = build_with(
            &runs,
            &format!(
                "echo main > Main.class; ln -s {} Evil.class",
                secret.display()
            ),
            vec![OutputSpec::Glob("*.class".into())],
        );
        let (handler, cache) = inspectable_handler(dir.path()).await;

        let result = execute_bounded(&handler, &op).await;

        assert!(result.success);
        let collected: Vec<_> = result.task_results["build"]
            .collected_outputs
            .keys()
            .cloned()
            .collect();
        assert_eq!(collected, ["Main.class"]);
        assert_eq!(cached_names(&cache), [["Main.class"]]);
    }

    #[tokio::test]
    async fn a_fifo_a_glob_matches_is_neither_collected_nor_cached() {
        use crate::models::operation::models::OutputSpec;
        let dir = tempfile::tempdir().unwrap();
        let runs = dir.path().join("runs");
        let op = build_with(
            &runs,
            "echo main > Main.class; mkfifo Pipe.class",
            vec![OutputSpec::Glob("*.class".into())],
        );
        let (handler, cache) = inspectable_handler(dir.path()).await;

        let result = execute_bounded(&handler, &op).await;

        assert!(result.success);
        let collected: Vec<_> = result.task_results["build"]
            .collected_outputs
            .keys()
            .cloned()
            .collect();
        assert_eq!(collected, ["Main.class"]);
        assert_eq!(cached_names(&cache), [["Main.class"]]);
    }

    #[tokio::test]
    async fn a_glob_matches_no_hidden_file_unless_it_names_the_leading_dot() {
        use crate::models::operation::models::OutputSpec;
        let dir = tempfile::tempdir().unwrap();
        let runs = dir.path().join("runs");
        let op = build_with(
            &runs,
            "echo main > Main.class; echo hidden > .Hidden.class; echo dot > .dot",
            vec![
                OutputSpec::Glob("*.class".into()),
                OutputSpec::Glob(".d?t".into()),
            ],
        );
        let (handler, _cache) = inspectable_handler(dir.path()).await;

        let result = execute_bounded(&handler, &op).await;

        let mut collected: Vec<_> = result.task_results["build"]
            .collected_outputs
            .keys()
            .cloned()
            .collect();
        collected.sort();
        assert_eq!(collected, [".dot", "Main.class"]);
    }

    #[tokio::test]
    async fn a_malformed_output_glob_fails_the_step_before_it_runs_and_is_not_retried() {
        use crate::models::operation::models::OutputSpec;
        use crate::models::operation::sandbox::SandboxStatus;
        for (collect, cached) in [
            (OutputSpec::Glob("[".into()), OutputSpec::file("out.bin")),
            (OutputSpec::file("out.bin"), OutputSpec::Glob("**".into())),
            (OutputSpec::file("out.bin"), OutputSpec::Glob("a/[".into())),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let runs = dir.path().join("runs");
            let mut op = counted_build(&runs);
            op.tasks[0].collect = vec![collect.clone()];
            op.tasks[0].cache.as_mut().unwrap().outputs = vec![cached.clone()];
            let (handler, _cache) = inspectable_handler(dir.path()).await;

            let result = execute_bounded(&handler, &op).await;

            let step = &result.task_results["build"];
            assert!(!step.success, "{collect:?} / {cached:?}");
            assert_ne!(
                step.sandbox_result.sandbox_status,
                SandboxStatus::InternalError,
                "a malformed output is the operation's fault, never retried: {collect:?} / {cached:?}"
            );
            assert!(
                !runs.exists(),
                "the step never runs: {collect:?} / {cached:?}"
            );
        }
    }

    #[tokio::test]
    async fn an_unreliable_toolchain_fingerprint_builds_no_cache_key() {
        let argv = vec!["g++".to_string()];
        let dir = std::env::temp_dir();
        assert!(
            handler(ToolchainFingerprint::Unreliable)
                .build_cache_key(&dir, &argv, &[])
                .await
                .is_err()
        );
        assert!(
            handler(ToolchainFingerprint::Known("fp".into()))
                .build_cache_key(&dir, &argv, &[])
                .await
                .is_ok()
        );
    }
}
