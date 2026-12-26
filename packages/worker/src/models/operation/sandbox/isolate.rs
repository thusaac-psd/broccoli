use super::capture::{
    INLINE_OUTPUT_PREVIEW_BYTES, Redirect, read_redirect, text_preview_from_bytes,
};
use super::error::SandboxError;
use super::{
    DirectoryOptions, DirectoryRule, EnvRule, ExecutionResult, ResourceLimits, RunOptions,
    SandboxManager, SandboxStatus, Stop,
};
use crate::cpu_pinning::{CoreLease, JudgingCores};
use async_trait::async_trait;
use common::metrics::Metrics;
use opentelemetry::KeyValue;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
};
use tokio::fs;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::sync::RwLock;

pub struct IsolateSandboxManager {
    isolate_bin: String,
    enable_cgroups: bool,
    sandboxes: Arc<RwLock<HashMap<String, PathBuf>>>,
    metrics: Option<Metrics>,
    /// Per-box cumulative CPU seconds consumed by steps that actually ran in the
    /// box (cache-hit steps never reach `execute`, so they do not contribute).
    ///
    /// isolate runs every step of an environment in ONE box (one `--init`), and
    /// with `--cg` the reported `time` and the `--time` limit are the box
    /// cgroup's CPU usage cumulative *since `--init`*. So a later step (e.g.
    /// `exec`) inherits an earlier step's CPU (e.g. `compile`) - charging compile
    /// time against the run-time limit and false-TLEing legitimate solutions.
    /// We offset each step's `--time` by this prior cumulative and report only
    /// the step's own delta. Reset on `create_sandbox`, dropped on
    /// `remove_sandbox`.
    box_cpu_secs: Arc<Mutex<HashMap<String, f64>>>,
    /// Steps per box whose exec failed with EAGAIN past every retry, for the
    /// warning that one box keeps failing (see [`ExecEagainLog`]).
    exec_eagain: Arc<Mutex<ExecEagainLog>>,
    /// The cores every `--run` is pinned to, one per run (see
    /// [`crate::cpu_pinning`]); `None` pins nothing.
    judging_cores: Option<JudgingCores>,
}

impl std::fmt::Debug for IsolateSandboxManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IsolateSandboxManager")
            .field("isolate_bin", &self.isolate_bin)
            .field("enable_cgroups", &self.enable_cgroups)
            .finish_non_exhaustive()
    }
}

impl IsolateSandboxManager {
    pub fn new(isolate_bin: String, enable_cgroups: bool) -> Self {
        Self::new_with_metrics(isolate_bin, enable_cgroups, None)
    }

    pub fn new_with_metrics(
        isolate_bin: String,
        enable_cgroups: bool,
        metrics: Option<Metrics>,
    ) -> Self {
        Self {
            isolate_bin,
            enable_cgroups,
            sandboxes: Arc::new(RwLock::new(HashMap::new())),
            metrics,
            box_cpu_secs: Arc::new(Mutex::new(HashMap::new())),
            exec_eagain: Arc::new(Mutex::new(ExecEagainLog::default())),
            judging_cores: None,
        }
    }

    /// Pin every `--run` to one of `cores` for its whole run.
    pub fn with_judging_cores(mut self, cores: Option<JudgingCores>) -> Self {
        self.judging_cores = cores;
        self
    }

    /// Have `command`'s process pin itself to a judging core before it execs,
    /// so isolate, its keeper and the program it runs all stay on it. The core
    /// is the run's while the returned lease lives. A pin the kernel refuses
    /// leaves the run where the worker's own threads are, never fails it.
    fn pin_to_judging_core(&self, command: &mut Command) -> Option<CoreLease> {
        let lease = self.judging_cores.as_ref()?.lease();
        #[cfg(target_os = "linux")]
        {
            let set =
                crate::cpu_pinning::linux::cpu_set(&std::collections::BTreeSet::from(
                    [lease.cpu()],
                ))
                .ok()?;
            // SAFETY: the closure runs between fork and exec and makes one
            // async-signal-safe system call on a value it owns.
            unsafe {
                command.pre_exec(move || {
                    let _ = crate::cpu_pinning::linux::set_affinity(&set);
                    Ok(())
                });
            }
        }
        Some(lease)
    }

    fn metric_attrs(&self, outcome: &'static str) -> [KeyValue; 2] {
        [
            KeyValue::new("enable_cgroups", self.enable_cgroups.to_string()),
            KeyValue::new("outcome", outcome),
        ]
    }
}

impl Default for IsolateSandboxManager {
    /// Config-free defaults (`isolate` binary, cgroups off) for tests. Production
    /// injects real settings via `sandbox_manager_from_config`. This deliberately
    /// does NOT read `WorkerAppConfig::load()` - the sandbox layer must not reach
    /// up to global app config.
    fn default() -> Self {
        Self::new("isolate".to_string(), false)
    }
}

fn is_fifo(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        std::fs::metadata(path)
            .map(|m| m.file_type().is_fifo())
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

/// Whether a declared `--stdout`/`--stderr` redirect target is a box-local file
/// whose data the worker reads back from the host after the run.
///
/// isolate creates box-local redirect files (a box-relative path such as
/// `output.txt`) inside `box_dir` before exec, so after a clean exit their
/// absence is a genuine infra fault -> retryable [`SandboxStatus::InternalError`].
///
/// An ABSOLUTE redirect target is an in-box path into a bind-mounted directory -
/// e.g. a channel FIFO at `/channels/<name>` (see `prepare_io_target`). Its data
/// is streamed to the consumer (the fused check step reads the FIFO directly);
/// there is nothing for the worker to read back. Crucially, `Path::join` drops
/// the base for an absolute argument, so `box_dir.join("/channels/x")` resolves
/// to the HOST path `/channels/x`, which never exists on the host - reading it
/// back would ALWAYS "fail". Keying on box-locality (the resolved path staying
/// under `box_dir`) rather than a hardcoded `/channels` prefix stays correct for
/// any bind-mounted redirect target, and treats streamed targets as empty (never
/// a fault). Without this guard every channel-redirected step is misflagged as an
/// infra failure.
///
/// The `starts_with` predicate is component-wise, not canonicalizing, so it would
/// misjudge a `..`-escaping box-relative path. That input is unreachable here:
/// `prepare_io_target` runs `safe_join` on every `File` redirect target and
/// rejects any absolute or `..` component before it becomes a redirect path, and
/// a pipe target is a channel, at its absolute in-box path. Were such a path to slip through it still
/// fails safe - it resolves off-box, the read-back finds nothing, and the step
/// retries as a SystemError rather than silently scoring empty output.
fn is_box_local_redirect(box_dir: &Path, declared: &Path) -> bool {
    box_dir.join(declared).starts_with(box_dir)
}

async fn read_capped_child_pipe<R>(mut reader: R) -> Result<Vec<u8>, std::io::Error>
where
    R: AsyncRead + Unpin,
{
    let mut preview = Vec::with_capacity(INLINE_OUTPUT_PREVIEW_BYTES + 1);
    let mut chunk = [0_u8; 8192];

    loop {
        let read = reader.read(&mut chunk).await?;
        if read == 0 {
            break;
        }

        if preview.len() <= INLINE_OUTPUT_PREVIEW_BYTES {
            let remaining = (INLINE_OUTPUT_PREVIEW_BYTES + 1).saturating_sub(preview.len());
            let keep = remaining.min(read);
            preview.extend_from_slice(&chunk[..keep]);
        }
    }

    Ok(preview)
}

async fn join_pipe_capture(
    handle: tokio::task::JoinHandle<Result<Vec<u8>, std::io::Error>>,
    stream_name: &str,
) -> Result<Vec<u8>, SandboxError> {
    handle
        .await
        .map_err(|err| {
            SandboxError::Execution(format!(
                "failed to join isolate {stream_name} reader: {err}"
            ))
        })?
        .map_err(|err| {
            SandboxError::Execution(format!("failed to read isolate {stream_name}: {err}"))
        })
}

/// Read a declared redirect file back after a run, through
/// [`read_redirect`], which never follows a link or opens a special file the
/// program planted.
///
/// - `Ok(text)` - the program's output: the file's text, or empty when the
///   program deleted the file or left something other than a readable regular
///   file in the box in its place (both are the program's own doing, scored as
///   its output, never retried).
/// - `Err(())` - the box itself could not be inspected (torn down under us, an
///   I/O fault): the caller surfaces it as an internal sandbox error
///   (-> retryable SystemError), NOT as empty output.
///
/// FIFO redirects the step declared are handled by the caller (streamed;
/// nothing to read back).
async fn read_declared_redirect(
    box_dir: &Path,
    resolved: &Path,
    stream: &str,
) -> Result<String, ()> {
    match read_redirect(box_dir, resolved).await {
        Ok(Redirect::Text(s)) => Ok(s),
        Ok(other) => {
            tracing::warn!(
                path = %resolved.display(),
                stream,
                found = ?other,
                "Declared output file is missing or not a regular file after execution; \
                 scoring it as empty output"
            );
            Ok(String::new())
        }
        Err(e) => {
            tracing::warn!(
                path = %resolved.display(),
                error = %e,
                stream,
                "Declared output file could not be read after execution; treating as sandbox internal error"
            );
            Err(())
        }
    }
}

fn parse_box_id(id: Option<&str>) -> Result<String, SandboxError> {
    let raw = id.unwrap_or("0");
    raw.parse::<u32>()
        .map(|n| n.to_string())
        .map_err(|_| SandboxError::Initialization(format!("invalid isolate box id: {raw}")))
}

/// The rules that give a box a `/dev` of its own, passed before the step's.
///
/// isolate binds `/dev` recursively by default, so the filesystems mounted
/// below it would come along writable and shared by every box: a file one
/// program leaves in `/dev/shm` would be read by the programs judged after it.
/// `/dev` is bound without them, which also leaves out `/dev/mqueue` and
/// `/dev/pts`, and `/dev/shm` is a directory in the box's own state that
/// `--init` empties. isolate mounts it on the host's `/dev/shm` directory, so
/// a host without one (`host_has_shm` false) gives its boxes none.
fn device_directory_rules(host_has_shm: bool) -> Vec<DirectoryRule> {
    let mut rules = vec![DirectoryRule {
        inside_path: PathBuf::from("dev"),
        outside_path: Some(PathBuf::from("/dev")),
        options: DirectoryOptions {
            allow_devices: true,
            no_recursive: true,
            ..Default::default()
        },
    }];
    if host_has_shm {
        rules.push(DirectoryRule {
            inside_path: PathBuf::from("dev/shm"),
            outside_path: None,
            options: DirectoryOptions {
                is_tmp: true,
                ..Default::default()
            },
        });
    }
    rules
}

/// Whether the host has a real `/dev/shm` directory. A symlink there points
/// at a path the box does not have.
fn host_has_shm() -> bool {
    std::fs::symlink_metadata("/dev/shm").is_ok_and(|meta| meta.is_dir())
}

/// Add `rule` as isolate's `--dir=<inside>[=<outside>][:<option>...]`, every
/// option after a colon of its own.
fn add_directory_rule_args(command: &mut Command, rule: &DirectoryRule) {
    let inside = rule.inside_path.to_string_lossy();
    let mut option_parts = Vec::new();

    if rule.options.read_write {
        option_parts.push("rw");
    }
    if rule.options.allow_devices {
        option_parts.push("dev");
    }
    if rule.options.no_exec {
        option_parts.push("noexec");
    }
    if rule.options.is_filesystem {
        option_parts.push("fs");
    }
    if rule.options.is_tmp {
        option_parts.push("tmp");
    }
    if rule.options.no_recursive {
        option_parts.push("norec");
    }

    let options: String = option_parts
        .iter()
        .map(|option| format!(":{option}"))
        .collect();

    let rule_value = match &rule.outside_path {
        Some(outside) => format!("{}={}{}", inside, outside.to_string_lossy(), options),
        None => {
            if option_parts.is_empty() {
                format!("{}=", inside)
            } else {
                format!("{}{}", inside, options)
            }
        }
    };

    command.arg(format!("--dir={rule_value}"));
}

fn add_env_rule_args(command: &mut Command, rule: &EnvRule) {
    match rule {
        EnvRule::Inherit(var) => {
            command.arg(format!("--env={var}"));
        }
        EnvRule::Set(var, value) => {
            command.arg(format!("--env={var}={value}"));
        }
        EnvRule::FullEnv => {
            command.arg("--full-env");
        }
    }
}

fn add_resource_limit_args(
    command: &mut Command,
    limits: &ResourceLimits,
    cgroups_enabled: bool,
) -> Result<(), SandboxError> {
    if let Some(time_limit) = limits.time_limit {
        command.arg(format!("--time={time_limit}"));
    }
    if let Some(wall_time_limit) = limits.wall_time_limit {
        command.arg(format!("--wall-time={wall_time_limit}"));
    }
    if let Some(extra_time) = limits.extra_time {
        command.arg(format!("--extra-time={extra_time}"));
    }
    if let Some(memory_limit) = limits.memory_limit {
        if cgroups_enabled {
            command.arg(format!("--cg-mem={memory_limit}"));
        } else {
            command.arg(format!("--mem={memory_limit}"));
        }
    }
    if let Some(stack_limit) = limits.stack_limit {
        command.arg(format!("--stack={stack_limit}"));
    }
    if let Some(open_files_limit) = limits.open_files_limit {
        command.arg(format!("--open-files={open_files_limit}"));
    }
    if let Some(file_size_limit) = limits.file_size_limit {
        command.arg(format!("--fsize={file_size_limit}"));
    }
    if let Some(process_limit) = limits.process_limit {
        if process_limit == 0 {
            command.arg("--processes");
        } else {
            command.arg(format!("--processes={process_limit}"));
        }
    }

    Ok(())
}

async fn parse_meta_file(meta_path: &Path) -> Result<ExecutionResult, SandboxError> {
    let content = fs::read_to_string(meta_path).await.map_err(|err| {
        SandboxError::Execution(format!("failed to read isolate meta file: {err}"))
    })?;

    let mut raw = HashMap::<String, String>::new();

    for line in content.lines() {
        if let Some((key, value)) = line.split_once(':') {
            raw.insert(key.trim().to_string(), value.trim().to_string());
        }
    }

    let parse_i32 = |key: &str| raw.get(key).and_then(|v| v.parse::<i32>().ok());
    let parse_u32 = |key: &str| raw.get(key).and_then(|v| v.parse::<u32>().ok());
    let parse_f64 = |key: &str| {
        raw.get(key)
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0)
    };

    let message = raw.get("message").map(String::as_str).unwrap_or("");
    // isolate omits the status line on a clean exit-0 run; treat that as "OK".
    let status = raw
        .get("status")
        .cloned()
        .unwrap_or_else(|| "OK".to_string());

    Ok(ExecutionResult {
        exit_code: parse_i32("exitcode"),
        signal: parse_i32("exitsig"),
        time_used: parse_f64("time"),
        wall_time_used: parse_f64("time-wall"),
        // Prefer per-step `max-rss` over `cg-mem`. With `--cg`, `cg-mem` is the box
        // cgroup's memory PEAK since `--init`, SHARED by every step in the box, so
        // a step running after a heavier one (e.g. `run` after `compile`) inherits
        // the earlier step's peak - reporting hundreds of MB for a 4 MB run. Unlike
        // CPU (cumulative -> per-step delta recoverable by subtraction, see
        // `box_cpu_secs`), a peak is not additive, so there is no arithmetic
        // reconciliation. `max-rss` comes from wait4/getrusage of THIS `--run`'s
        // child, so it is genuinely per-step. It is also consistent with the
        // `cg-oom-killed`-gated MLE verdict (OOM is driven by live usage crossing
        // the limit, which max-rss tracks) and is the conventional "memory used"
        // metric. `cg-mem` remains the fallback if a build omits max-rss. This is a
        // REPORTED-value change only; the MLE verdict is gated on `cg-oom-killed`.
        memory_used: parse_u32("max-rss").or(parse_u32("cg-mem")),
        cg_oom_killed: parse_i32("cg-oom-killed").map(|v| v != 0).unwrap_or(false),
        killed: parse_i32("killed").map(|v| v != 0).unwrap_or(false),
        sandbox_status: SandboxStatus::from_isolate(&status, message),
        status,
        message: message.to_string(),
        stdout: String::new(),
        stderr: String::new(),
        stopped: false,
        reader_finished: false,
        start_failure: None,
    })
}

#[async_trait]
impl SandboxManager for IsolateSandboxManager {
    #[tracing::instrument(
        name = "isolate_init",
        skip(self),
        fields(box_id = id.unwrap_or("0"), enable_cgroups = self.enable_cgroups)
    )]
    async fn create_sandbox(&self, id: Option<&str>) -> Result<PathBuf, SandboxError> {
        let start = std::time::Instant::now();
        let mut output = self.isolate_box(id, self.enable_cgroups, "--init").await;
        // A box id this worker reserved may hold a box a previous process left
        // initialised in the other control group mode (it stopped before its
        // removals finished, or ran with the other `--cg` setting). isolate
        // refuses `--init` on such a box until it is cleaned up in its own
        // mode, so clean it up that way and initialise once more.
        if matches!(&output, Ok(o) if !o.status.success())
            && matches!(
                self.isolate_box(id, !self.enable_cgroups, "--cleanup").await,
                Ok(o) if o.status.success()
            )
        {
            output = self.isolate_box(id, self.enable_cgroups, "--init").await;
        }

        let output = match output {
            Ok(output) => output,
            Err(err) => {
                if let Some(metrics) = &self.metrics {
                    metrics
                        .sandbox_init_duration
                        .record(start.elapsed().as_secs_f64(), &self.metric_attrs("error"));
                }
                return Err(SandboxError::Initialization(format!(
                    "failed to execute isolate --init: {err}"
                )));
            }
        };

        if !output.status.success() {
            if let Some(metrics) = &self.metrics {
                metrics
                    .sandbox_init_duration
                    .record(start.elapsed().as_secs_f64(), &self.metric_attrs("error"));
            }
            return Err(SandboxError::Initialization(format!(
                "isolate --init failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }

        let path_text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if path_text.is_empty() {
            if let Some(metrics) = &self.metrics {
                metrics
                    .sandbox_init_duration
                    .record(start.elapsed().as_secs_f64(), &self.metric_attrs("error"));
            }
            return Err(SandboxError::Initialization(
                "isolate --init did not return sandbox path".to_string(),
            ));
        }

        let working_dir = PathBuf::from(&path_text).join("box");
        let box_id = id.unwrap_or("0").to_string();
        self.sandboxes
            .write()
            .await
            .insert(box_id.clone(), working_dir.clone());
        // Fresh box (--init resets the cgroup) -> zero prior CPU for this box.
        if let Ok(mut m) = self.box_cpu_secs.lock() {
            m.insert(box_id, 0.0);
        }

        if let Some(metrics) = &self.metrics {
            metrics
                .sandbox_init_duration
                .record(start.elapsed().as_secs_f64(), &self.metric_attrs("success"));
        }

        Ok(working_dir)
    }

    #[tracing::instrument(
        name = "isolate_cleanup",
        skip(self),
        fields(box_id = %id, enable_cgroups = self.enable_cgroups)
    )]
    async fn remove_sandbox(&self, id: &str) -> Result<(), SandboxError> {
        let start = std::time::Instant::now();
        let box_id = parse_box_id(Some(id))?;
        self.sandboxes.write().await.remove(&box_id);
        if let Ok(mut m) = self.box_cpu_secs.lock() {
            m.remove(&box_id);
        }

        let mut command = Command::new(&self.isolate_bin);
        command.arg(format!("--box-id={box_id}"));
        if self.enable_cgroups {
            command.arg("--cg");
        }
        command.arg("--cleanup");

        let output = match command.output().await {
            Ok(output) => output,
            Err(err) => {
                if let Some(metrics) = &self.metrics {
                    metrics
                        .sandbox_cleanup_duration
                        .record(start.elapsed().as_secs_f64(), &self.metric_attrs("error"));
                }
                return Err(SandboxError::Execution(format!(
                    "failed to execute isolate --cleanup: {err}"
                )));
            }
        };

        if !output.status.success() {
            if let Some(metrics) = &self.metrics {
                metrics
                    .sandbox_cleanup_duration
                    .record(start.elapsed().as_secs_f64(), &self.metric_attrs("error"));
            }
            return Err(SandboxError::Execution(format!(
                "isolate --cleanup failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }

        if let Some(metrics) = &self.metrics {
            metrics
                .sandbox_cleanup_duration
                .record(start.elapsed().as_secs_f64(), &self.metric_attrs("success"));
        }

        Ok(())
    }

    #[tracing::instrument(
        name = "isolate_execute",
        skip(self, argv, run_options, stop),
        fields(
            box_id = %box_id,
            argv_len = argv.len(),
            wait = run_options.wait,
            env_rule_count = run_options.env_rules.len(),
            directory_rule_count = run_options.directory_rules.len(),
            enable_cgroups = self.enable_cgroups
        )
    )]
    async fn execute_until(
        &self,
        box_id: &str,
        argv: Vec<String>,
        run_options: &RunOptions,
        stop: Stop,
    ) -> Result<ExecutionResult, SandboxError> {
        if argv.is_empty() {
            return Err(SandboxError::Execution(
                "isolate --run requires at least one program argument".to_string(),
            ));
        }
        // The arbiter ended before this step started: it never runs.
        if stop.is_requested() {
            return Ok(super::stopped_before_it_ran());
        }

        // Per-box cumulative-CPU offset (see `box_cpu_secs`). With `--cg`,
        // isolate's `time` and `--time` limit are the box cgroup's CPU usage
        // cumulative since `--init`, so a step inherits prior same-box steps'
        // CPU. Add the prior cumulative to this step's CPU `--time` so isolate
        // enforces the step's OWN limit, then report only the step's own delta.
        // WITHOUT cgroups isolate reports per-`--run` CPU already, so there is no
        // cumulative to reconcile and the offset is zero (see `cpu_time_offset`).
        // `time_limit` is CPU seconds; wall time (`--wall-time`) is measured per
        // `--run` and is not cumulative, so it is left untouched.
        let box_key = parse_box_id(Some(box_id))?;
        let prior_cpu = self
            .box_cpu_secs
            .lock()
            .ok()
            .and_then(|m| m.get(&box_key).copied())
            .unwrap_or(0.0);
        let offset = cpu_time_offset(self.enable_cgroups, prior_cpu);
        let adjusted_opts = if offset > 0.0 && run_options.resource_limits.time_limit.is_some() {
            let mut ro = run_options.clone();
            ro.resource_limits.time_limit = ro.resource_limits.time_limit.map(|t| t + offset);
            Some(ro)
        } else {
            None
        };
        let effective_opts = adjusted_opts.as_ref().unwrap_or(run_options);

        // Whether the box holds the program as a runnable file, read before
        // the program first runs: isolate gives the box to the box's uid for
        // the run, so a program can delete or chmod its own file, and only
        // what the platform staged decides whose a repeated exec failure is.
        let staged_runnable = self.program_is_runnable(&box_key, &argv[0]).await;

        // A transient exec failure gets three more runs, the waits doubling
        // from 25 ms, about 175 ms in all. Each retry is a whole isolate run,
        // and past them EAGAIN still has the probe and the SystemError retry.
        // The mock retries a busy spawn longer, about 630 ms
        // (`BUSY_SPAWN_RETRIES` in `mock.rs`), since its retry is one spawn
        // and it has nothing after it. A lasting exec failure gets one more
        // run and a passed probe one more, so a step runs at most six times.
        const MAX_TRANSIENT_RETRIES: usize = 3;
        let mut attempt = 0;
        let mut lasting_seen = false;
        let mut probe_passed = false;
        loop {
            let result = self
                .execute_once(box_id, argv.clone(), effective_opts, stop.clone())
                .await;
            let mut exec = match result {
                // Retryable isolate setup error: under concurrent judging a
                // box's input file can momentarily carry restrictive perms
                // (shared cache inode being re-chmodded by another op), making
                // isolate's open() of stdin/input fail. Re-running picks up the
                // now-readable file. Bounded by MAX_TRANSIENT_RETRIES.
                Err(SandboxError::Unknown(msg))
                    if attempt < MAX_TRANSIENT_RETRIES && msg.contains("Permission denied") =>
                {
                    let backoff_ms = 25u64 << attempt;
                    tracing::warn!(
                        box_id = %box_id,
                        attempt = attempt + 1,
                        backoff_ms,
                        error = %msg,
                        "Transient isolate setup failure (EACCES), retrying after backoff",
                    );
                    tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
                    attempt += 1;
                    continue;
                }
                Err(e) => return Err(e),
                Ok(exec) => exec,
            };
            let own_cpu = (exec.time_used - offset).max(0.0);
            let Some(failure) = failed_exec(&exec, &argv[0], own_cpu) else {
                return Ok(self.settle_cpu(&box_key, offset, exec));
            };
            if failure == ExecFailure::Lasting {
                // Every box holds its own copy of the program, so the
                // platform has no lasting reason to fail its exec: run it
                // once more, and an exec that fails again is the program's
                // own doing, its exit status 127 a runtime error, never
                // judged again.
                if !lasting_seen {
                    lasting_seen = true;
                    tracing::warn!(
                        box_id = %box_id,
                        stderr_preview = %exec.stderr.chars().take(120).collect::<String>(),
                        "isolate could not exec the step's program; running it once more",
                    );
                    continue;
                }
                // Unless the box did not hold the program as a runnable file
                // before it ran: then the platform staged it wrong, and the
                // step is the sandbox's failure.
                if !staged_runnable {
                    exec.sandbox_status = SandboxStatus::InternalError;
                    exec.status = "XX".to_string();
                    exec.message = format!("the sandbox holds no runnable program at {}", argv[0]);
                }
                return Ok(self.settle_cpu(&box_key, offset, exec));
            }
            if attempt < MAX_TRANSIENT_RETRIES {
                let backoff_ms = 25u64 << attempt;
                tracing::warn!(
                    box_id = %box_id,
                    attempt = attempt + 1,
                    backoff_ms,
                    stderr_preview = %exec.stderr.chars().take(120).collect::<String>(),
                    "Transient exec failure (EAGAIN or ETXTBSY), retrying after backoff",
                );
                tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
                attempt += 1;
                continue;
            }
            // A binary stays busy only while a forked child holds the writer
            // it inherited, a moment: busy on every attempt is the program
            // printing the line itself. An EAGAIN on the run after a passed
            // probe is the program's own line too.
            if !exec.stderr.contains("Resource temporarily unavailable") || probe_passed {
                return Ok(self.settle_cpu(&box_key, offset, exec));
            }
            // A program can print the EAGAIN line within a millisecond too. A
            // trusted program run in the same box, under the same limits,
            // tells the two apart: if it runs, the host has headroom. The
            // saturation can end between the program's last run and the
            // probe, so the program runs once more rather than its exit
            // standing: an honest program now runs, and a program printing
            // the line itself prints it again.
            if self.probe_runs(box_id, &box_key, effective_opts).await {
                probe_passed = true;
                tracing::warn!(
                    box_id = %box_id,
                    "Exec failure (EAGAIN) persisted past retries but the probe ran; \
                     running the program once more",
                );
                continue;
            }
            // Retries exhausted but the guest still cannot exec: the host is
            // momentarily out of PID/thread headroom (execve EAGAIN, exit
            // 127). That is a worker-saturation fault, never the contestant's
            // program, so tag it as an internal sandbox error. The evaluator
            // maps InternalError to a retryable SystemError (bounded by
            // max_system_error_retries, self-healing) instead of a terminal
            // RuntimeError that permanently blames correct code. In-sandbox
            // backoff cannot outlast sustained saturation; a SystemError
            // requeue re-runs the submission later, once pressure eases.
            // Mirrors the redirect-vanished `infra_failure` path below.
            tracing::warn!(
                box_id = %box_id,
                max_retries = MAX_TRANSIENT_RETRIES,
                stderr_preview = %exec.stderr.chars().take(120).collect::<String>(),
                "Exec failure (EAGAIN) persisted past retries; tagging as internal \
                 sandbox error for SystemError retry",
            );
            let recurring = self
                .exec_eagain
                .lock()
                .ok()
                .and_then(|mut log| log.record(&box_key, std::time::Instant::now()));
            if let Some(steps) = recurring {
                tracing::warn!(
                    box_id = %box_key,
                    steps,
                    window_secs = EXEC_EAGAIN_WINDOW.as_secs(),
                    "isolate box {box_key} keeps failing to exec with EAGAIN: its \
                     uid (first_uid + {box_key}) likely runs processes outside this \
                     worker, from another worker container or an isolate test on \
                     this host using the same box ids. Point every worker container \
                     on the host at one shared box_id_lock_dir \
                     (BROCCOLI__WORKER__BOX_ID_LOCK_DIR)",
                );
            }
            exec.sandbox_status = SandboxStatus::InternalError;
            exec.status = "XX".to_string();
            exec.message = format!(
                "guest exec failed with EAGAIN after {MAX_TRANSIENT_RETRIES} retries \
                 (worker saturated; internal error)"
            );
            return Ok(self.settle_cpu(&box_key, offset, exec));
        }
    }
}

/// How long a box's EAGAIN exec failures count towards the warning, and the
/// least time between two warnings for one box.
const EXEC_EAGAIN_WINDOW: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// Steps on one box within [`EXEC_EAGAIN_WINDOW`] whose exec failed with
/// EAGAIN past every retry that make the worker warn. Saturation spreads
/// over every box a worker uses; failures that keep landing on one box point
/// at its uid running processes outside this worker.
const EXEC_EAGAIN_WARN_AT: usize = 2;

/// Recent steps per box whose exec failed with EAGAIN past every retry.
#[derive(Debug, Default)]
struct ExecEagainLog {
    boxes: HashMap<String, BoxExecEagain>,
}

#[derive(Debug, Default)]
struct BoxExecEagain {
    recent: std::collections::VecDeque<std::time::Instant>,
    warned_at: Option<std::time::Instant>,
}

impl ExecEagainLog {
    /// Records such a step on `box_id` at `now`. Returns the steps on that
    /// box within the window when they reach [`EXEC_EAGAIN_WARN_AT`] and the
    /// box was not warned about within the window.
    fn record(&mut self, box_id: &str, now: std::time::Instant) -> Option<usize> {
        let entry = self.boxes.entry(box_id.to_owned()).or_default();
        while entry
            .recent
            .front()
            .is_some_and(|t| now.duration_since(*t) > EXEC_EAGAIN_WINDOW)
        {
            entry.recent.pop_front();
        }
        entry.recent.push_back(now);
        let warned_recently = entry
            .warned_at
            .is_some_and(|t| now.duration_since(t) <= EXEC_EAGAIN_WINDOW);
        if entry.recent.len() < EXEC_EAGAIN_WARN_AT || warned_recently {
            return None;
        }
        entry.warned_at = Some(now);
        Some(entry.recent.len())
    }
}

/// How isolate's box failed to exec a step's program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExecFailure {
    /// The next attempt runs it: the host is out of PID headroom (EAGAIN),
    /// or a process still holds the binary open for writing (ETXTBSY). The
    /// worker writes a binary into a box with an fd that any child it forks
    /// meanwhile, for another box or compile, inherits until that child's
    /// own exec, so the kernel can find the binary busy for a moment after
    /// it is written.
    Transient,
    /// Any other errno. Every box holds its own copy of the program, so the
    /// platform has no lasting reason for it: the step runs the program once
    /// more, and a repeat is the program's own exit.
    Lasting,
}

/// The errno texts of an exec that the next attempt can get past.
const TRANSIENT_EXEC_ERRORS: &[&str] = &["Resource temporarily unavailable", "Text file busy"];

/// The most a box spends before its exec, which a program that failed to
/// exec cannot pass. A program can print isolate's line for a failed exec
/// itself, naming its own argv[0], and exit 127; one that worked first (read
/// its input, burned CPU, slept, allocated) is then past these, and its exit
/// status stands.
const FAILED_EXEC_MAX_CPU_SECS: f64 = 0.02;
const FAILED_EXEC_MAX_WALL_SECS: f64 = 1.0;
const FAILED_EXEC_MAX_RSS_KB: u32 = 16 * 1024;

/// How the exec of `program` failed, when it did. isolate's box prints
/// `execve("<program>"): <errno>` on the program's stderr and exits 127
/// before the program runs, with the CPU, wall time and memory of a box
/// that has not run anything (`own_cpu` is this step's own CPU seconds).
fn failed_exec(result: &ExecutionResult, program: &str, own_cpu: f64) -> Option<ExecFailure> {
    if result.exit_code != Some(127)
        || own_cpu > FAILED_EXEC_MAX_CPU_SECS
        || result.wall_time_used > FAILED_EXEC_MAX_WALL_SECS
        || result
            .memory_used
            .is_some_and(|kb| kb > FAILED_EXEC_MAX_RSS_KB)
    {
        return None;
    }
    let prefix = format!("execve(\"{program}\"): ");
    let errno = result
        .stderr
        .lines()
        .find_map(|line| line.strip_prefix(prefix.as_str()))?;
    Some(if TRANSIENT_EXEC_ERRORS.contains(&errno.trim_end()) {
        ExecFailure::Transient
    } else {
        ExecFailure::Lasting
    })
}

/// True when a `Command::spawn` failure is a transient fork EAGAIN.
///
/// A `fork()`/`clone()` that fails because the worker is momentarily out of
/// PID/thread headroom sets errno to EAGAIN. It is distinct from the guest's
/// own execve EAGAIN (`failed_exec`, which inspects a completed
/// run): this fires before isolate exists, on the raw spawn error. Matching on
/// the OS errno rather than the message keeps it locale-independent.
fn is_fork_eagain(err: &std::io::Error) -> bool {
    err.raw_os_error() == Some(libc::EAGAIN)
}

/// The message isolate's keeper records when an interrupt (SIGTERM) ended
/// its program.
const ISOLATE_INTERRUPTED: &str = "Interrupted";

/// The message of a step stopped because its operation's arbiter ended.
const STOPPED_MESSAGE: &str = "stopped: the operation's arbiter had ended";

/// How long a keeper has, after the interrupt, to report the program it
/// stopped. Its report comes within moments; one that has not come by then
/// will not, and the arbiter has decided without it.
const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

/// What a step the stop killed reports when its keeper gave no report.
fn stopped_without_a_report() -> ExecutionResult {
    ExecutionResult {
        killed: true,
        stopped: true,
        signal: Some(libc::SIGTERM),
        sandbox_status: SandboxStatus::Signaled,
        status: "SG".to_string(),
        message: STOPPED_MESSAGE.to_string(),
        ..Default::default()
    }
}

/// Worker-side hard-timeout backstop for a single `isolate --run`.
///
/// isolate's `--wall-time`/`--extra-time` bound the guest program's own run,
/// but not a child wedged BEFORE it execs (a blocking `open()` on a channel
/// FIFO with no writer never lets isolate's wall clock start). So the backstop
/// is the declared wall limit plus grace plus a fixed margin (isolate startup +
/// our own kill/cleanup slack). A step with no wall limit (e.g. compile) falls
/// back to a generous absolute default so a long-but-legitimate step is never
/// killed. This is a backstop, not a verdict clock: it must sit safely ABOVE
/// any time isolate itself would enforce.
fn worker_hard_timeout(limits: &ResourceLimits) -> std::time::Duration {
    const MARGIN_SECS: f64 = 30.0;
    const DEFAULT_SECS: f64 = 300.0;
    match limits.wall_time_limit {
        Some(wall) if wall > 0.0 => {
            let extra = limits.extra_time.unwrap_or(0.0).max(0.0);
            std::time::Duration::from_secs_f64(wall + extra + MARGIN_SECS)
        }
        _ => std::time::Duration::from_secs_f64(DEFAULT_SECS),
    }
}

/// CPU-seconds offset used to reconcile isolate's reported `time` (and `--time`
/// limit) into a single step's own CPU.
///
/// With `--cg`, isolate's `time`/`--time` are the box cgroup's CPU cumulative
/// since `--init`, so `prior_cpu` (earlier same-box steps' CPU) is the offset:
/// add it to the step's `--time` limit, subtract it from the reported time.
/// WITHOUT cgroups isolate already reports per-`--run` CPU, so there is no
/// cumulative to reconcile and the offset is zero - the reported value is used
/// as-is. Gating on `enable_cgroups` here is what keeps `time_used`/TLE correct
/// when cgroups is off.
fn cpu_time_offset(enable_cgroups: bool, prior_cpu: f64) -> f64 {
    if enable_cgroups { prior_cpu } else { 0.0 }
}

/// The trusted program a box runs to tell the host's saturation from a
/// program that prints isolate's EAGAIN line itself.
const EXEC_PROBE: &str = "/bin/true";

/// Whether `program`, as a step's argv[0], names a runnable file: a file
/// with an execute bit that starts as an ELF binary or a `#!` script. A
/// relative path or one under `/box` is the box's own file in `box_dir`;
/// any other absolute path is the host's, which isolate binds into the box.
fn is_runnable_program(box_dir: &Path, program: &str) -> bool {
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    let path = match program.strip_prefix("/box/") {
        Some(inside) => box_dir.join(inside),
        None if program.starts_with('/') => PathBuf::from(program),
        None => box_dir.join(program),
    };
    let Ok(meta) = std::fs::metadata(&path) else {
        return false;
    };
    if !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
        return false;
    }
    let mut head = [0u8; 4];
    let read = std::fs::File::open(&path)
        .and_then(|mut f| f.read(&mut head))
        .unwrap_or(0);
    head[..read].starts_with(b"\x7fELF") || head[..read].starts_with(b"#!")
}

impl IsolateSandboxManager {
    /// Reports only the step's own CPU. With `--cg`, `exec.time_used` is the
    /// box cgroup's cumulative CPU since `--init`: it becomes the box's new
    /// prior, and the step reports `cumulative - offset`. Without cgroups the
    /// value is already this run's own CPU and `offset` is zero, so it is
    /// reported unchanged and nothing is kept.
    fn settle_cpu(&self, box_key: &str, offset: f64, mut exec: ExecutionResult) -> ExecutionResult {
        let cumulative = exec.time_used;
        if self.enable_cgroups
            && let Ok(mut m) = self.box_cpu_secs.lock()
        {
            let prior = m.get(box_key).copied().unwrap_or(0.0);
            m.insert(box_key.to_string(), cumulative.max(prior));
        }
        exec.time_used = (cumulative - offset).max(0.0);
        exec
    }

    /// Whether the box `box_key` holds `program` as a runnable file.
    async fn program_is_runnable(&self, box_key: &str, program: &str) -> bool {
        let Some(box_dir) = self.sandboxes.read().await.get(box_key).cloned() else {
            return false;
        };
        is_runnable_program(&box_dir, program)
    }

    /// Whether [`EXEC_PROBE`] runs in the box under `options`' limits, with
    /// no redirect, so a channel the step uses is left alone.
    async fn probe_runs(&self, box_id: &str, box_key: &str, options: &RunOptions) -> bool {
        let mut probe = options.clone();
        probe.stdin = None;
        probe.stdout = None;
        probe.stderr = None;
        let Ok(result) = self
            .execute_once(box_id, vec![EXEC_PROBE.to_string()], &probe, Stop::never())
            .await
        else {
            return false;
        };
        // The probe's CPU joins the box's cumulative; keep the prior current.
        if self.enable_cgroups
            && let Ok(mut m) = self.box_cpu_secs.lock()
        {
            let prior = m.get(box_key).copied().unwrap_or(0.0);
            m.insert(box_key.to_string(), result.time_used.max(prior));
        }
        result.sandbox_status == SandboxStatus::Ok && result.exit_code.unwrap_or(0) == 0
    }

    /// Kill an `isolate --run` that will not report, and clean its box: the
    /// keeper's box processes survive its death by reparenting and would
    /// keep holding the step's channels.
    async fn kill_and_clean(&self, box_id: &str, child: &mut tokio::process::Child, when: &str) {
        let _ = child.start_kill();
        let _ = child.wait().await;
        let mut cleanup = Command::new(&self.isolate_bin);
        cleanup.arg(format!("--box-id={box_id}"));
        if self.enable_cgroups {
            cleanup.arg("--cg");
        }
        cleanup.arg("--cleanup");
        if let Err(err) = cleanup.output().await {
            tracing::warn!(box_id = %box_id, error = %err, "isolate --cleanup {when} failed");
        }
    }

    /// Run `isolate --box-id=<id> [--cg] <action>` (`--init` or `--cleanup`).
    async fn isolate_box(
        &self,
        id: Option<&str>,
        cgroups: bool,
        action: &str,
    ) -> std::io::Result<std::process::Output> {
        let mut command = Command::new(&self.isolate_bin);
        if let Some(box_id) = id {
            command.arg(format!("--box-id={box_id}"));
        }
        if cgroups {
            command.arg("--cg");
        }
        command.arg(action);
        command.output().await
    }

    #[tracing::instrument(
        name = "isolate_execute_once",
        skip(self, argv, run_options, stop),
        fields(
            box_id = %box_id,
            argv_len = argv.len(),
            wait = run_options.wait,
            env_rule_count = run_options.env_rules.len(),
            directory_rule_count = run_options.directory_rules.len(),
            enable_cgroups = self.enable_cgroups
        )
    )]
    async fn execute_once(
        &self,
        box_id: &str,
        argv: Vec<String>,
        run_options: &RunOptions,
        mut stop: Stop,
    ) -> Result<ExecutionResult, SandboxError> {
        let box_id = parse_box_id(Some(box_id))?;
        let meta_path = std::env::temp_dir().join(format!(
            "broccoli-isolate-{box_id}-{}.meta",
            uuid::Uuid::new_v4()
        ));
        // Remove the --meta temp file on EVERY return path. isolate writes it on
        // exit, and any early `?` after that (JoinError on the pipe readers, an
        // unreadable/short meta file, a failed wait) would otherwise leak it into
        // /tmp, which nothing sweeps - unbounded accumulation over a long-lived
        // worker. A sync unlink in Drop is fine for one temp file.
        struct MetaGuard(std::path::PathBuf);
        impl Drop for MetaGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let _meta_guard = MetaGuard(meta_path.clone());

        let mut command = Command::new(&self.isolate_bin);
        command.arg(format!("--box-id={box_id}"));
        if self.enable_cgroups {
            command.arg("--cg");
        }
        command.arg(format!("--meta={}", meta_path.to_string_lossy()));

        if run_options.wait {
            command.arg("--wait");
        }
        if let Some(uid) = run_options.as_uid {
            command.arg(format!("--as-uid={uid}"));
        }
        if let Some(gid) = run_options.as_gid {
            command.arg(format!("--as-gid={gid}"));
        }

        add_resource_limit_args(
            &mut command,
            &run_options.resource_limits,
            self.enable_cgroups,
        )?;

        if let Some(stdin) = &run_options.stdin {
            command.arg(format!("--stdin={}", stdin.to_string_lossy()));
        }
        if let Some(stdout) = &run_options.stdout {
            command.arg(format!("--stdout={}", stdout.to_string_lossy()));
        }
        if let Some(stderr) = &run_options.stderr {
            command.arg(format!("--stderr={}", stderr.to_string_lossy()));
        }
        if run_options.env_rules.is_empty() {
            // Never inherit the worker's full environment into a sandboxed
            // (potentially contestant-controlled) program: `--full-env` would
            // leak the DB/Redis/S3 credentials, the JWT secret, and every other
            // BROCCOLI__* value the worker process holds. Provide a minimal,
            // secret-free default environment instead. Callers that need extra
            // variables must request them explicitly via `env_rules`.
            command.arg("--env=PATH=/usr/local/bin:/usr/bin:/bin");
        } else {
            for rule in &run_options.env_rules {
                add_env_rule_args(&mut command, rule);
            }
        }
        for rule in device_directory_rules(host_has_shm())
            .iter()
            .chain(&run_options.directory_rules)
        {
            add_directory_rule_args(&mut command, rule);
        }

        // Debian's openjdk toolchain resolves through /etc: `javac`/`java` are
        // symlinks into /etc/alternatives, and the JVM reads its security policy
        // (java.security, cacerts) from /etc/java-*-openjdk and /etc/ssl/certs/java.
        // isolate's compiled-in default dir rules (box,bin,dev,lib,lib64,proc,
        // tmp,usr) omit /etc, so Java compile and run fail with "No such file or
        // directory" / "Error loading java.security file" without it. Mount /etc
        // read-only for every step so Java works alongside c/cpp/python3, whose
        // relative symlinks stay under /usr. This exposes /etc to contestant exec
        // steps: /etc/passwd is world-readable (not secret) and /etc/shadow (0640)
        // stays unreadable to the box uid, matching standard isolate-based judges.
        // Skip if a caller already supplied an explicit /etc rule.
        let has_etc_rule = run_options.directory_rules.iter().any(|rule| {
            let inside = rule.inside_path.to_string_lossy();
            inside == "/etc" || inside == "etc"
        });
        if !has_etc_rule {
            add_directory_rule_args(
                &mut command,
                &DirectoryRule {
                    inside_path: PathBuf::from("/etc"),
                    outside_path: Some(PathBuf::from("/etc")),
                    options: DirectoryOptions::default(),
                },
            );
        }

        let rewritten_argv: Vec<String> = argv
            .into_iter()
            .map(|arg| {
                for rule in &run_options.directory_rules {
                    let inside = rule.inside_path.to_string_lossy();
                    if let Some(rel) = inside.strip_prefix('/')
                        && (arg == rel || arg.starts_with(&format!("{rel}/")))
                    {
                        return format!("/{arg}");
                    }
                }
                arg
            })
            .collect();

        command.arg("--run").arg("--").args(&rewritten_argv);

        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let _judging_core = self.pin_to_judging_core(&mut command);

        // Spawning `isolate --run` is itself a fork() in the worker process.
        // Under worker-level PID/thread exhaustion (many concurrent judged
        // boxes on a container with a tight pids/nproc limit) that fork can
        // fail with EAGAIN ("Resource temporarily unavailable") BEFORE isolate
        // ever runs - distinct from a *guest* execve EAGAIN, which surfaces as
        // a completed run (exit 127) caught by `failed_exec`.
        // Here there is no ExecutionResult, only an io::Error, so the guest
        // path can never see it; without a retry the fork EAGAIN maps straight
        // to a terminal error and (via the SystemError retry) burns a stuck
        // attempt on what is a momentary, self-clearing resource spike. A
        // failed spawn touches no box state, so retrying is side-effect-free:
        // back off briefly to let peer boxes drain and free fork headroom.
        // Bounded by MAX_SPAWN_RETRIES; past the cap the error propagates and
        // still self-heals via the outer SystemError retry.
        const MAX_SPAWN_RETRIES: usize = 3;
        let mut spawn_attempt = 0;
        let mut child = loop {
            match command.spawn() {
                Ok(child) => break child,
                Err(err) if spawn_attempt < MAX_SPAWN_RETRIES && is_fork_eagain(&err) => {
                    let backoff_ms = 25u64 << spawn_attempt;
                    tracing::warn!(
                        box_id = %box_id,
                        attempt = spawn_attempt + 1,
                        backoff_ms,
                        "Transient fork failure spawning isolate --run (EAGAIN); retrying after backoff",
                    );
                    tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
                    spawn_attempt += 1;
                    continue;
                }
                Err(err) => {
                    return Err(SandboxError::Execution(format!(
                        "failed to spawn isolate --run: {err}"
                    )));
                }
            }
        };
        let stdout = child.stdout.take().ok_or_else(|| {
            SandboxError::Execution("failed to capture isolate stdout".to_string())
        })?;
        let stderr = child.stderr.take().ok_or_else(|| {
            SandboxError::Execution("failed to capture isolate stderr".to_string())
        })?;
        let stdout_task = tokio::spawn(read_capped_child_pipe(stdout));
        let stderr_task = tokio::spawn(read_capped_child_pipe(stderr));

        // Worker-side hard backstop around `isolate --wait`. isolate's own
        // `--wall-time` only advances once the guest program is RUNNING, so it
        // does NOT reap a child wedged in a PRE-exec syscall - e.g. a fused
        // check step's `open()` of the channel FIFO `/channels/sol_out`, which
        // blocks in the kernel waiting for a writer that a failed/EAGAIN'd exec
        // step never opened. Such a child hangs forever and `child.wait()` never
        // returns; with no bound here the whole task future parks, the MQ
        // message is never acked, and the submission is orphaned permanently
        // (only a worker restart frees it). Bound the wait at the step's wall
        // limit + margin (or an absolute default when no wall limit is set);
        // anything past that is definitely wedged. On elapse: SIGKILL the
        // `isolate --run` we spawned AND `isolate --cleanup` the box (the keeper
        // + sandboxed child survive the parent's death via reparenting, so
        // killing our handle alone would leave them holding the FIFO), then
        // return an InternalError-tagged result so the evaluator maps it to a
        // retryable SystemError (self-heals via the bounded stuck/system-error
        // retry) rather than a terminal misverdict.
        let hard_timeout = worker_hard_timeout(&run_options.resource_limits);
        let deadline = tokio::time::Instant::now() + hard_timeout;
        // `biased`: a keeper that has already exited is reported as its
        // program ended, never as stopped.
        let mut stop_requested = false;
        let waited = tokio::select! {
            biased;
            waited = tokio::time::timeout_at(deadline, child.wait()) => waited,
            _ = stop.requested() => {
                // The operation's arbiter ended while this step still ran.
                // SIGTERM is isolate's interrupt: its keeper kills everything
                // in the box, records the CPU time and memory the program used
                // up to here in its meta file, releases the box and exits.
                // A keeper already past its program's end finishes reporting
                // that end instead.
                tracing::debug!(box_id = %box_id, "Stopping a step its operation's arbiter outlived");
                stop_requested = true;
                if let Some(pid) = child.id().and_then(|pid| i32::try_from(pid).ok()) {
                    // SAFETY: `kill` only sends a signal to our own child.
                    unsafe {
                        libc::kill(pid, libc::SIGTERM);
                    }
                }
                let grace = tokio::time::Instant::now() + STOP_GRACE;
                tokio::time::timeout_at(grace.min(deadline), child.wait()).await
            }
        };
        // Under a stop, only isolate's own report of the program (exit status
        // 0 or 1) stands. A keeper the interrupt reached before it set up its
        // handling dies of it, one still starting the box exits with its own
        // failure (status 2), and one that has not reported within the grace
        // will not: kill and clean what it may have left, and report the step
        // stopped, since the arbiter has decided.
        if stop_requested
            && !matches!(&waited, Ok(Ok(status)) if matches!(status.code(), Some(0 | 1)))
        {
            self.kill_and_clean(&box_id, &mut child, "stopping a step")
                .await;
            stdout_task.abort();
            stderr_task.abort();
            return Ok(stopped_without_a_report());
        }
        let status = match waited {
            Ok(wait_res) => wait_res.map_err(|err| {
                SandboxError::Execution(format!("failed to wait for isolate --run: {err}"))
            })?,
            Err(_elapsed) => {
                tracing::error!(
                    box_id = %box_id,
                    timeout_secs = hard_timeout.as_secs_f64(),
                    "isolate --run exceeded the worker hard timeout; killing and cleaning the box"
                );
                self.kill_and_clean(&box_id, &mut child, "after hard-timeout")
                    .await;
                stdout_task.abort();
                stderr_task.abort();
                return Ok(ExecutionResult {
                    killed: true,
                    sandbox_status: SandboxStatus::InternalError,
                    status: "XX".to_string(),
                    message: format!(
                        "isolate --run exceeded the worker hard timeout of {:.0}s (sandbox wedged; internal error)",
                        hard_timeout.as_secs_f64()
                    ),
                    ..Default::default()
                });
            }
        };
        let output_stdout = join_pipe_capture(stdout_task, "stdout").await?;
        let output_stderr = join_pipe_capture(stderr_task, "stderr").await?;

        match status.code() {
            Some(0) | Some(1) => {
                let mut result = parse_meta_file(&meta_path).await?;
                let box_dir = self
                    .sandboxes
                    .read()
                    .await
                    .get(&box_id)
                    .cloned()
                    .ok_or_else(|| {
                        SandboxError::Execution(format!(
                            "sandbox working directory not found for box id: {box_id}"
                        ))
                    })?;
                let mut infra_failure = false;
                result.stdout = if let Some(stdout_path) = &run_options.stdout {
                    let resolved = box_dir.join(stdout_path);
                    if is_fifo(&resolved) || !is_box_local_redirect(&box_dir, stdout_path) {
                        String::new()
                    } else {
                        read_declared_redirect(&box_dir, &resolved, "stdout")
                            .await
                            .unwrap_or_else(|()| {
                                infra_failure = true;
                                String::new()
                            })
                    }
                } else {
                    text_preview_from_bytes(output_stdout, false)
                };
                result.stderr = if let Some(stderr_path) = &run_options.stderr {
                    let resolved = box_dir.join(stderr_path);
                    if is_fifo(&resolved) || !is_box_local_redirect(&box_dir, stderr_path) {
                        String::new()
                    } else {
                        read_declared_redirect(&box_dir, &resolved, "stderr")
                            .await
                            .unwrap_or_else(|()| {
                                infra_failure = true;
                                String::new()
                            })
                    }
                } else {
                    text_preview_from_bytes(output_stderr, false)
                };

                if infra_failure {
                    // A declared redirect could not be read after a clean exit:
                    // the box was torn down or failed under us. Tag it as an internal
                    // sandbox error so the evaluator maps it to a retryable
                    // SystemError (which self-heals) instead of scoring the missing
                    // output as a terminal WrongAnswer/TLE that never recovers.
                    result.sandbox_status = SandboxStatus::InternalError;
                    result.status = "XX".to_string();
                    if result.message.is_empty() {
                        result.message =
                            "sandbox output file unreadable after execution (internal error)"
                                .to_string();
                    }
                }
                // Stopped only when the stop is what ended it: a keeper that
                // reported its program's own end first reports that.
                if stop_requested && result.message == ISOLATE_INTERRUPTED {
                    result.stopped = true;
                    result.message = STOPPED_MESSAGE.to_string();
                }
                Ok(result)
            }
            _ => Err(SandboxError::Unknown(format!(
                "isolate internal error: {}",
                String::from_utf8_lossy(&output_stderr).trim()
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory_args(rules: &[DirectoryRule]) -> Vec<String> {
        let mut command = Command::new("isolate");
        for rule in rules {
            add_directory_rule_args(&mut command, rule);
        }
        command
            .as_std()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn a_box_gets_devices_without_the_hosts_mounts_below_them() {
        assert_eq!(
            directory_args(&device_directory_rules(true)),
            ["--dir=dev=/dev:dev:norec", "--dir=dev/shm:tmp"]
        );
    }

    #[test]
    fn a_host_without_shm_gives_its_boxes_none() {
        assert_eq!(
            directory_args(&device_directory_rules(false)),
            ["--dir=dev=/dev:dev:norec"]
        );
    }

    #[test]
    fn every_directory_option_follows_a_colon_of_its_own() {
        let rule = |outside: Option<&str>, options| DirectoryRule {
            inside_path: PathBuf::from("/data"),
            outside_path: outside.map(PathBuf::from),
            options,
        };
        let rules = [
            rule(
                Some("/srv/data"),
                DirectoryOptions {
                    read_write: true,
                    no_exec: true,
                    no_recursive: true,
                    ..Default::default()
                },
            ),
            rule(Some("/srv/data"), DirectoryOptions::default()),
            rule(None, DirectoryOptions::default()),
        ];
        assert_eq!(
            directory_args(&rules),
            [
                "--dir=/data=/srv/data:rw:noexec:norec",
                "--dir=/data=/srv/data",
                "--dir=/data=",
            ]
        );
    }

    #[test]
    fn recurring_exec_eagain_on_one_box_warns_once_per_window() {
        let start = std::time::Instant::now();
        let at = |secs: u64| start + std::time::Duration::from_secs(secs);
        let mut log = ExecEagainLog::default();
        assert_eq!(log.record("0", at(0)), None, "one failure is saturation");
        assert_eq!(log.record("0", at(5)), Some(2));
        assert_eq!(log.record("0", at(60)), None, "warned within the window");
        let later = EXEC_EAGAIN_WINDOW.as_secs() + 10;
        assert_eq!(
            log.record("0", at(later)),
            Some(2),
            "a new window warns again"
        );
    }

    #[test]
    fn exec_eagain_on_different_boxes_or_far_apart_does_not_warn() {
        let start = std::time::Instant::now();
        let at = |secs: u64| start + std::time::Duration::from_secs(secs);
        let mut log = ExecEagainLog::default();
        assert_eq!(log.record("0", at(0)), None);
        assert_eq!(log.record("1", at(1)), None, "another box adds nothing");
        let past = EXEC_EAGAIN_WINDOW.as_secs() + 1;
        assert_eq!(
            log.record("0", at(past)),
            None,
            "the first has left the window"
        );
    }

    /// Writes an `isolate` stand-in script to `path`, executable. The file
    /// is written by a child shell, never by this process: a test forking
    /// on another thread while this process held the script open for
    /// writing would hand its child that fd, and the kernel refuses to exec
    /// a file open for writing (ETXTBSY) until the child execs.
    fn install_stand_in(path: &Path, script: &str) -> String {
        use std::io::Write;
        let mut child = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg("cat > \"$1\" && chmod 755 \"$1\"")
            .arg("sh")
            .arg(path)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(script.as_bytes())
            .unwrap();
        assert!(child.wait().unwrap().success(), "the stand-in is written");
        path.to_string_lossy().into_owned()
    }

    /// An `isolate` stand-in: `--cleanup` succeeds, and `--run` runs `run`
    /// as a shell script.
    fn fake_isolate(dir: &Path, run: &str) -> String {
        install_stand_in(
            &dir.join("isolate"),
            &format!("#!/bin/sh\ncase \"$*\" in *--cleanup*) exit 0;; esac\n{run}\n"),
        )
    }

    fn stop_after(delay: std::time::Duration) -> Stop {
        let (ended, watch) = tokio::sync::watch::channel(false);
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            let _ = ended.send(true);
            // Keep the sender alive, so the stop never reads as dropped.
            std::future::pending::<()>().await;
        });
        Stop::when(watch)
    }

    async fn run_until(isolate: String, stop: Stop) -> ExecutionResult {
        // A one-second wall limit puts the worker's own backstop at about
        // half a minute.
        let mut options = RunOptions::default();
        options.resource_limits.wall_time_limit = Some(1.0);
        IsolateSandboxManager::new(isolate, false)
            .execute_until("901", vec!["/bin/true".into()], &options, stop)
            .await
            .expect("a stopped step reports, never errs")
    }

    /// The arbiter can end before a step it stops has started: the step is
    /// reported stopped and never runs.
    #[tokio::test]
    async fn a_step_the_stop_reaches_before_it_starts_never_runs() {
        let dir = tempfile::tempdir().unwrap();
        let ran = dir.path().join("ran");
        let isolate = fake_isolate(
            dir.path(),
            &format!("trap '' TERM\ntouch {}", ran.display()),
        );
        let (ended, watch) = tokio::sync::watch::channel(true);
        let result = run_until(isolate, Stop::when(watch)).await;
        drop(ended);
        assert!(result.stopped, "{result:?}");
        // Nothing was started, so nothing was killed.
        assert!(!result.killed, "{result:?}");
        assert!(!ran.exists(), "the step ran");
    }

    /// An interrupt that reaches isolate while it still starts the box makes
    /// it exit with status 2, its own failure: the step is still stopped.
    #[tokio::test]
    async fn a_stop_landing_while_isolate_starts_is_still_a_stop() {
        let dir = tempfile::tempdir().unwrap();
        let isolate = fake_isolate(
            dir.path(),
            "trap 'exit 2' TERM\nwhile :; do sleep 0.05; done",
        );
        let result = run_until(isolate, stop_after(std::time::Duration::from_millis(300))).await;
        assert!(result.stopped, "{result:?}");
        assert_ne!(result.sandbox_status, SandboxStatus::InternalError);
    }

    /// A keeper that does not answer the interrupt is killed after a short
    /// grace, and the step is stopped: the arbiter has decided.
    #[tokio::test]
    async fn a_keeper_deaf_to_the_stop_is_killed_after_a_short_grace() {
        let dir = tempfile::tempdir().unwrap();
        let isolate = fake_isolate(dir.path(), "trap '' TERM\nexec sleep 600");
        let started = std::time::Instant::now();
        let result = run_until(isolate, stop_after(std::time::Duration::from_millis(300))).await;
        assert!(result.stopped, "{result:?}");
        assert_ne!(result.sandbox_status, SandboxStatus::InternalError);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "waited {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn box_relative_redirect_is_box_local() {
        // A box-relative redirect file is created by isolate inside box_dir, so
        // it is read back and its absence after a clean exit is a real fault.
        let box_dir = Path::new("/var/local/lib/isolate/0/box");
        assert!(is_box_local_redirect(box_dir, Path::new("output.txt")));
        assert!(is_box_local_redirect(box_dir, Path::new("sub/out.txt")));
    }

    #[test]
    fn absolute_channel_redirect_is_not_box_local() {
        // Regression guard: a fused exec redirects stdout to the in-box channel
        // FIFO `/channels/<name>`. `Path::join` drops box_dir for an absolute
        // arg, so box_dir.join("/channels/sol_out") == "/channels/sol_out" (a
        // host path that never exists). It MUST be treated as streamed (skip the
        // read-back existence check), NOT misflagged as a missing-file infra
        // fault - otherwise every fused submission fails with SystemError.
        let box_dir = Path::new("/var/local/lib/isolate/0/box");
        assert!(!is_box_local_redirect(
            box_dir,
            Path::new("/channels/sol_out")
        ));
        assert!(!is_box_local_redirect(
            box_dir,
            Path::new("/channels/stderr")
        ));
    }

    #[test]
    fn fork_eagain_is_classified_by_errno() {
        // A spawn that fails with EAGAIN is the retryable worker-fork case; any
        // other errno (EACCES, ENOENT) or a non-OS error is NOT and must
        // propagate immediately rather than burn the bounded spawn retries.
        assert!(is_fork_eagain(&std::io::Error::from_raw_os_error(
            libc::EAGAIN
        )));
        assert!(!is_fork_eagain(&std::io::Error::from_raw_os_error(
            libc::EACCES
        )));
        assert!(!is_fork_eagain(&std::io::Error::from_raw_os_error(
            libc::ENOENT
        )));
        assert!(!is_fork_eagain(&std::io::Error::other("not an os error")));
    }

    fn exited_127(stderr: &str) -> ExecutionResult {
        ExecutionResult {
            exit_code: Some(127),
            stderr: stderr.to_string(),
            wall_time_used: 0.004,
            memory_used: Some(1200),
            ..Default::default()
        }
    }

    #[test]
    fn a_failed_exec_is_told_by_the_line_isolate_prints_for_the_program() {
        // What isolate's box prints when its execve of the program fails,
        // and exits 127: the program never ran.
        let failed = |errno: &str| exited_127(&format!("execve(\"./main\"): {errno}\n"));
        // Out of PID headroom, or a writer of the binary still open in a
        // process the worker forked meanwhile: the next attempt runs.
        assert_eq!(
            failed_exec(&failed("Resource temporarily unavailable"), "./main", 0.0),
            Some(ExecFailure::Transient)
        );
        assert_eq!(
            failed_exec(&failed("Text file busy"), "./main", 0.0),
            Some(ExecFailure::Transient)
        );
        // Any other errno is lasting.
        assert_eq!(
            failed_exec(&failed("Permission denied"), "./main", 0.0),
            Some(ExecFailure::Lasting)
        );
        // Among the keeper's own lines on an unredirected stderr.
        assert_eq!(
            failed_exec(
                &exited_127("execve(\"./main\"): Text file busy\nExited with error status 127\n"),
                "./main",
                0.0
            ),
            Some(ExecFailure::Transient)
        );

        // The program's own exit 127 is its own: a shell's message, a line
        // naming another program, or another exit status.
        assert_eq!(
            failed_exec(
                &exited_127("bash: ./main: No such file or directory"),
                "./main",
                0.0
            ),
            None
        );
        assert_eq!(failed_exec(&failed("Text file busy"), "./other", 0.0), None);
        assert_eq!(
            failed_exec(
                &exited_127("output: execve(\"./main\"): Text file busy"),
                "./main",
                0.0
            ),
            None
        );
        let mut exit_1 = failed("Text file busy");
        exit_1.exit_code = Some(1);
        assert_eq!(failed_exec(&exit_1, "./main", 0.0), None);

        // The program knows its own argv[0] and can print the line: one that
        // ran first (CPU, wall time or memory past what a box spends before
        // its exec) is the program's own exit.
        assert_eq!(failed_exec(&failed("Text file busy"), "./main", 0.95), None);
        let mut slept = failed("Text file busy");
        slept.wall_time_used = 3.0;
        assert_eq!(failed_exec(&slept, "./main", 0.0), None);
        let mut allocated = failed("Text file busy");
        allocated.memory_used = Some(200_000);
        assert_eq!(failed_exec(&allocated, "./main", 0.0), None);
    }

    /// An `isolate` stand-in whose `--run` reports a failed exec of its
    /// program the way isolate does, `failing` times with `errno` after
    /// `cpu` seconds of CPU, then runs it. It counts its runs in
    /// `<dir>/runs`.
    fn exec_failing_isolate(dir: &Path, failing: u32, errno: &str, cpu: &str) -> String {
        let d = dir.display();
        install_stand_in(
            &dir.join("isolate"),
            &format!(
                r#"#!/bin/sh
for a in "$@"; do case "$a" in --meta=*) meta="${{a#--meta=}}";; esac; done
case "$*" in
  *--init*) mkdir -p {d}/box; echo {d}; exit 0;;
  *--cleanup*) exit 0;;
esac
n=$(( $(cat {d}/runs 2>/dev/null || echo 0) + 1 ))
echo $n > {d}/runs
if [ $n -le {failing} ]; then
  echo 'execve("/bin/true"): {errno}' >&2
  printf 'time:{cpu}\ntime-wall:{cpu}\nmax-rss:1200\nexitcode:127\nstatus:RE\nmessage:Exited with error status 127\n' > "$meta"
  echo 'Exited with error status 127' >&2
  exit 1
fi
printf 'time:0.000\ntime-wall:0.001\n' > "$meta"
exit 0
"#
            ),
        )
    }

    async fn run_once(dir: &Path, isolate: String) -> (ExecutionResult, u32) {
        let manager = IsolateSandboxManager::new(isolate, false);
        manager
            .create_sandbox(Some("902"))
            .await
            .expect("the box is made");
        let mut options = RunOptions::default();
        options.resource_limits.wall_time_limit = Some(1.0);
        let result = manager
            .execute_until("902", vec!["/bin/true".into()], &options, Stop::never())
            .await
            .expect("a run reports");
        let runs = std::fs::read_to_string(dir.join("runs"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        (result, runs)
    }

    /// The kernel refuses to exec a binary some process still holds open for
    /// writing: a child the worker forked while it wrote that binary into a
    /// box keeps the fd until its own exec. The program never ran, so the
    /// step runs it again.
    #[tokio::test]
    async fn a_program_the_kernel_finds_busy_is_run_again() {
        let dir = tempfile::tempdir().unwrap();
        let isolate = exec_failing_isolate(dir.path(), 1, "Text file busy", "0.000");
        let (result, runs) = run_once(dir.path(), isolate).await;
        assert_eq!(runs, 2);
        assert_eq!(result.sandbox_status, SandboxStatus::Ok, "{result:?}");
    }

    /// An exec that fails once for another reason never ran the program:
    /// the step runs it again rather than judge its exit status 127.
    #[tokio::test]
    async fn a_program_whose_exec_fails_once_is_run_again() {
        let dir = tempfile::tempdir().unwrap();
        let isolate = exec_failing_isolate(dir.path(), 1, "Permission denied", "0.000");
        let (result, runs) = run_once(dir.path(), isolate).await;
        assert_eq!(runs, 2);
        assert_eq!(result.sandbox_status, SandboxStatus::Ok, "{result:?}");
    }

    /// Each box holds its own copy of the program, so an exec that fails the
    /// same way again is the program's own doing: its exit status 127
    /// stands, a runtime error, and it is not judged again and again.
    #[tokio::test]
    async fn an_exec_failure_that_repeats_is_the_programs_exit() {
        let dir = tempfile::tempdir().unwrap();
        let isolate = exec_failing_isolate(dir.path(), u32::MAX, "Permission denied", "0.000");
        let (result, runs) = run_once(dir.path(), isolate).await;
        assert_eq!(runs, 2);
        assert_eq!(
            result.sandbox_status,
            SandboxStatus::NonZeroExit,
            "{result:?}"
        );
    }

    /// The kernel finds a binary busy only while a forked child still holds
    /// the writer it inherited, a moment: one busy on every attempt is the
    /// program printing the line itself, and its exit status stands.
    #[tokio::test]
    async fn a_program_busy_on_every_attempt_is_the_programs_exit() {
        let dir = tempfile::tempdir().unwrap();
        let isolate = exec_failing_isolate(dir.path(), u32::MAX, "Text file busy", "0.000");
        let (result, runs) = run_once(dir.path(), isolate).await;
        assert_eq!(runs, 4);
        assert_eq!(
            result.sandbox_status,
            SandboxStatus::NonZeroExit,
            "{result:?}"
        );
    }

    /// What [`scripted_isolate`]'s program does on a run: fail to exec with
    /// `errno`, the way isolate reports it.
    fn exec_fails(errno: &str) -> String {
        format!(
            "echo 'execve(\"./main\"): {errno}' >&2; printf 'time:0.001\\ntime-wall:0.001\\nmax-rss:1200\\nexitcode:127\\nstatus:RE\\nmessage:Exited with error status 127\\n' > \"$meta\"; exit 1"
        )
    }

    /// What [`scripted_isolate`]'s program or probe does on a run: run.
    const RUNS: &str = "printf 'time:0.000\\ntime-wall:0.001\\nexitcode:0\\n' > \"$meta\"; exit 0";

    /// An `isolate` stand-in whose program `./main` runs `program`, a shell
    /// snippet that sees its run's number, from 1, as `$n` and the box
    /// directory as `$box`, and whose trusted probe `/bin/true` runs
    /// `probe`. It counts the program's runs in `<dir>/runs` and the
    /// probe's in `<dir>/probes`.
    fn scripted_isolate(dir: &Path, program: &str, probe: &str) -> String {
        let d = dir.display();
        install_stand_in(
            &dir.join("isolate"),
            &format!(
                r#"#!/bin/sh
for a in "$@"; do case "$a" in --meta=*) meta="${{a#--meta=}}";; esac; done
box={d}/box
case "$*" in
  *--init*) mkdir -p {d}/box; echo {d}; exit 0;;
  *--cleanup*) exit 0;;
  *"-- /bin/true") echo x >> {d}/probes; {probe};;
esac
echo x >> {d}/runs
n=$(wc -l < {d}/runs)
{program}
"#
            ),
        )
    }

    /// An `isolate` stand-in whose program always fails to exec with
    /// `errno`, and whose probe runs when `probe_runs`, else fails to exec
    /// with EAGAIN too.
    fn probing_isolate(dir: &Path, errno: &str, probe_runs: bool) -> String {
        let probe = if probe_runs {
            RUNS.to_string()
        } else {
            exec_fails("Resource temporarily unavailable")
        };
        scripted_isolate(dir, &exec_fails(errno), &probe)
    }

    /// A box at `<dir>/box` that holds a runnable `main`.
    fn box_with_a_runnable_main(dir: &Path) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(dir.join("box")).unwrap();
        let main = dir.join("box/main");
        std::fs::write(&main, b"\x7fELF\x02\x01\x01").unwrap();
        std::fs::set_permissions(&main, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    async fn run_main(dir: &Path, isolate: String) -> (ExecutionResult, usize, usize) {
        let manager = IsolateSandboxManager::new(isolate, false);
        manager
            .create_sandbox(Some("903"))
            .await
            .expect("the box is made");
        let mut options = RunOptions::default();
        options.resource_limits.wall_time_limit = Some(1.0);
        let result = manager
            .execute_until("903", vec!["./main".into()], &options, Stop::never())
            .await
            .expect("a run reports");
        let count = |name: &str| {
            std::fs::read_to_string(dir.join(name))
                .map(|s| s.lines().count())
                .unwrap_or(0)
        };
        (result, count("runs"), count("probes"))
    }

    /// A program can print the EAGAIN line within a millisecond. When every
    /// attempt fails so, a trusted program run in the same box tells the
    /// host's saturation from the program's own line: it runs, the program
    /// runs once more and prints the line again, so its exit status stands.
    #[tokio::test]
    async fn an_eagain_the_box_does_not_share_is_the_programs_exit() {
        let dir = tempfile::tempdir().unwrap();
        let isolate = probing_isolate(dir.path(), "Resource temporarily unavailable", true);
        let (result, runs, probes) = run_main(dir.path(), isolate).await;
        assert_eq!((runs, probes), (5, 1));
        assert_eq!(
            result.sandbox_status,
            SandboxStatus::NonZeroExit,
            "{result:?}"
        );
    }

    /// The trusted program cannot exec either: the host is out of PID
    /// headroom, and the step is the sandbox's failure, judged again.
    #[tokio::test]
    async fn an_eagain_the_box_shares_is_the_sandboxs_failure() {
        let dir = tempfile::tempdir().unwrap();
        let isolate = probing_isolate(dir.path(), "Resource temporarily unavailable", false);
        let (result, runs, probes) = run_main(dir.path(), isolate).await;
        assert_eq!((runs, probes), (4, 1));
        assert_eq!(
            result.sandbox_status,
            SandboxStatus::InternalError,
            "{result:?}"
        );
    }

    /// A lasting exec failure that repeats on a program the box does not
    /// hold, or holds as no runnable file, is the platform's staging, not
    /// the program: an internal error.
    #[tokio::test]
    async fn a_repeated_exec_failure_of_a_program_missing_from_the_box_is_the_sandboxs() {
        let dir = tempfile::tempdir().unwrap();
        let isolate = probing_isolate(dir.path(), "No such file or directory", true);
        let (result, runs, _) = run_main(dir.path(), isolate).await;
        assert_eq!(runs, 2);
        assert_eq!(
            result.sandbox_status,
            SandboxStatus::InternalError,
            "{result:?}"
        );
    }

    /// The same failure on a runnable program the box holds stands as the
    /// program's own exit.
    #[tokio::test]
    async fn a_repeated_exec_failure_of_a_runnable_program_in_the_box_is_the_programs() {
        let dir = tempfile::tempdir().unwrap();
        box_with_a_runnable_main(dir.path());
        let isolate = probing_isolate(dir.path(), "Permission denied", true);
        let (result, runs, _) = run_main(dir.path(), isolate).await;
        assert_eq!(runs, 2);
        assert_eq!(
            result.sandbox_status,
            SandboxStatus::NonZeroExit,
            "{result:?}"
        );
    }

    /// isolate gives the box to the box's uid for the run, so a program can
    /// delete its own file, print the line isolate prints for a missing
    /// program and exit 127. The box held a runnable program before it ran,
    /// so the exit is the program's, never the sandbox's failure.
    #[tokio::test]
    async fn a_program_that_deletes_itself_and_fakes_a_missing_exec_keeps_its_exit() {
        let dir = tempfile::tempdir().unwrap();
        box_with_a_runnable_main(dir.path());
        let program = format!(
            "rm -f \"$box/main\"; {}",
            exec_fails("No such file or directory")
        );
        let isolate = scripted_isolate(dir.path(), &program, RUNS);
        let (result, runs, _) = run_main(dir.path(), isolate).await;
        assert_eq!(runs, 2);
        assert!(!dir.path().join("box/main").exists());
        assert_eq!(
            result.sandbox_status,
            SandboxStatus::NonZeroExit,
            "{result:?}"
        );
    }

    /// A program that fakes EAGAIN until the retries are spent, then a
    /// lasting failure, gets the lasting failure's one more run and its exit
    /// stands: the step ends with a result whatever order the failures come
    /// in.
    #[tokio::test]
    async fn a_lasting_exec_failure_on_the_last_attempt_is_run_once_more() {
        let dir = tempfile::tempdir().unwrap();
        box_with_a_runnable_main(dir.path());
        let program = format!(
            "if [ $n -le 3 ]; then {}; fi; {}",
            exec_fails("Resource temporarily unavailable"),
            exec_fails("No such file or directory")
        );
        let isolate = scripted_isolate(dir.path(), &program, RUNS);
        let (result, runs, probes) = run_main(dir.path(), isolate).await;
        assert_eq!((runs, probes), (5, 0));
        assert_eq!(
            result.sandbox_status,
            SandboxStatus::NonZeroExit,
            "{result:?}"
        );
    }

    /// The host's saturation can end between the program's last run and the
    /// probe: the probe runs, and the program, run once more, runs too and
    /// is judged on what it does, never on the EAGAIN it did not cause.
    #[tokio::test]
    async fn a_program_saturation_let_go_of_before_the_probe_runs_once_more() {
        let dir = tempfile::tempdir().unwrap();
        let program = format!(
            "if [ $n -le 4 ]; then {}; fi; {RUNS}",
            exec_fails("Resource temporarily unavailable")
        );
        let isolate = scripted_isolate(dir.path(), &program, RUNS);
        let (result, runs, probes) = run_main(dir.path(), isolate).await;
        assert_eq!((runs, probes), (5, 1));
        assert_eq!(result.sandbox_status, SandboxStatus::Ok, "{result:?}");
    }

    /// A program can print the line isolate prints for a failed exec, its
    /// own argv[0] in it, after doing work: its exit status 127 stands at
    /// once, with no run again.
    #[tokio::test]
    async fn a_failed_exec_faked_after_running_is_the_programs_exit() {
        for errno in ["Permission denied", "Text file busy"] {
            let dir = tempfile::tempdir().unwrap();
            let isolate = exec_failing_isolate(dir.path(), u32::MAX, errno, "0.950");
            let (result, runs) = run_once(dir.path(), isolate).await;
            assert_eq!(runs, 1, "{errno}");
            assert_eq!(
                result.sandbox_status,
                SandboxStatus::NonZeroExit,
                "{errno}: {result:?}"
            );
        }
    }

    #[test]
    fn cpu_offset_is_zero_without_cgroups() {
        // Without cgroups isolate reports per-`--run` CPU, so no prior-step
        // offset is ever applied, regardless of what a prior step consumed.
        assert_eq!(cpu_time_offset(false, 0.0), 0.0);
        assert_eq!(cpu_time_offset(false, 1.5), 0.0);
    }

    #[test]
    fn worker_hard_timeout_sits_above_the_wall_limit() {
        // Backstop must exceed the wall limit (+ extra grace) so it never fires
        // on a run that isolate would itself enforce, but is finite so a wedged
        // pre-exec child is always reaped.
        let limits = ResourceLimits {
            wall_time_limit: Some(10.0),
            extra_time: Some(2.0),
            ..Default::default()
        };
        let d = worker_hard_timeout(&limits).as_secs_f64();
        assert!(d > 12.0, "backstop {d}s must exceed wall+extra=12s");
        assert!(
            d < 60.0,
            "backstop {d}s should be a tight margin, not open-ended"
        );
    }

    #[test]
    fn worker_hard_timeout_falls_back_without_wall_limit() {
        // A step with no wall limit (e.g. compile) gets a generous absolute
        // default, never a tiny/zero bound that could kill a legitimate step.
        let limits = ResourceLimits {
            wall_time_limit: None,
            ..Default::default()
        };
        let d = worker_hard_timeout(&limits).as_secs_f64();
        assert!(d >= 300.0, "no-wall-limit fallback {d}s must be generous");

        // A zero/nonsensical wall limit also takes the safe fallback, not 30s.
        let zero = ResourceLimits {
            wall_time_limit: Some(0.0),
            ..Default::default()
        };
        assert!(worker_hard_timeout(&zero).as_secs_f64() >= 300.0);
    }

    #[test]
    fn cpu_offset_is_prior_cumulative_with_cgroups() {
        // With cgroups isolate reports cumulative CPU, so the prior cumulative is
        // the offset to add to the limit / subtract from the reported time.
        assert_eq!(cpu_time_offset(true, 0.0), 0.0);
        assert_eq!(cpu_time_offset(true, 1.5), 1.5);
    }

    #[test]
    fn reported_time_is_isolate_per_run_without_cgroups() {
        // A prior step recorded 2.0s; this run's isolate-reported per-`--run` CPU
        // is 0.4s. With cgroups off the offset is 0, so the reported time is
        // isolate's raw value (0.4) - NOT 0.4 - 2.0 clamped to 0.
        let prior_cpu = 2.0;
        let isolate_reported = 0.4;
        let offset = cpu_time_offset(false, prior_cpu);
        let reported = (isolate_reported - offset).max(0.0);
        assert_eq!(reported, isolate_reported);
    }

    #[test]
    fn reported_time_subtracts_offset_with_cgroups() {
        // With cgroups, isolate reports cumulative CPU (2.0 prior + 0.4 this step
        // = 2.4); subtracting the offset (2.0) yields this step's own 0.4s.
        let prior_cpu = 2.0;
        let isolate_cumulative = 2.4;
        let offset = cpu_time_offset(true, prior_cpu);
        let reported = (isolate_cumulative - offset).max(0.0);
        assert!((reported - 0.4).abs() < 1e-9);
    }
}
