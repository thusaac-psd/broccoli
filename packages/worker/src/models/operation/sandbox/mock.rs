//! A sandbox of plain host processes, for machines without isolate and for
//! tests. It runs each step in a directory of its own, with only the
//! environment its rules name, ends every process of the step's process
//! group with it, and charges it CPU time as isolate does, with two gaps it
//! does not close:
//!
//! - A step is charged its main process's CPU time and that of the children
//!   that process waited for. isolate charges the whole control group, so a
//!   child the step leaves running, or one it never waits for, costs the step
//!   CPU time only on isolate.
//! - A process that leaves the step's process group (`setsid`) outlives the
//!   step here; isolate ends every process of the box.
//!
//! It enforces only a step's wall-clock limit, never its CPU time or memory
//! limit, so what needs those is judged on isolate (the corpus rows marked
//! `isolate = true`).

use super::capture::{
    INLINE_OUTPUT_PREVIEW_BYTES, Redirect, read_redirect, text_preview_from_bytes,
};
use super::error::SandboxError;
use super::{
    DirectoryRule, EnvRule, ExecutionResult, RunOptions, SandboxManager, SandboxStatus, Stop,
};
use async_trait::async_trait;
use std::collections::HashMap;
use std::fs::OpenOptions;
#[cfg(unix)]
use std::os::unix::fs::FileTypeExt;
#[cfg(unix)]
use std::os::unix::process::ExitStatusExt;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::fs;
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::sync::RwLock;
use tokio::time::Instant;
use tracing::{debug, warn};

/// Drain a child pipe to EOF while keeping only the capped preview. Reading to
/// the end (rather than stopping at the cap) keeps the child from taking SIGPIPE
/// when it writes more than the preview limit.
async fn read_capped_drain<R>(mut reader: R) -> Vec<u8>
where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut preview = Vec::with_capacity(INLINE_OUTPUT_PREVIEW_BYTES + 1);
    let mut chunk = [0_u8; 8192];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                if preview.len() <= INLINE_OUTPUT_PREVIEW_BYTES {
                    let remaining = (INLINE_OUTPUT_PREVIEW_BYTES + 1).saturating_sub(preview.len());
                    preview.extend_from_slice(&chunk[..remaining.min(read)]);
                }
            }
        }
    }
    preview
}

/// The default environment of a step that names no rules, as isolate gives
/// it: `PATH`, never the worker's own variables (its secrets among them).
const DEFAULT_PATH: &str = "/usr/local/bin:/usr/bin:/bin";

/// Gives `command` the environment `rules` describe and nothing else, as
/// isolate does.
fn apply_env_rules(command: &mut Command, rules: &[EnvRule]) {
    command.env_clear();
    if rules.is_empty() {
        command.env("PATH", DEFAULT_PATH);
        return;
    }
    for rule in rules {
        match rule {
            EnvRule::Inherit(name) => {
                if let Some(value) = std::env::var_os(name) {
                    command.env(name, value);
                }
            }
            EnvRule::Set(name, value) => {
                command.env(name, value);
            }
            EnvRule::FullEnv => {
                command.envs(std::env::vars_os());
            }
        }
    }
}

/// Waits for `child` to exit and returns its status with the CPU time it
/// was charged, as isolate charges a step: its own user and system time and
/// that of the children it waited for, read from its process entry after it
/// exits and before it is reaped. `None` where the host keeps no such entry.
async fn wait_charging_cpu(
    child: &mut tokio::process::Child,
) -> std::io::Result<(std::process::ExitStatus, Option<f64>)> {
    #[cfg(target_os = "linux")]
    if let Some(pid) = child.id() {
        let exited = tokio::task::spawn_blocking(move || {
            loop {
                let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
                // WNOWAIT leaves the exited child to `child.wait()` below.
                let rc = unsafe {
                    libc::waitid(libc::P_PID, pid, &mut info, libc::WEXITED | libc::WNOWAIT)
                };
                if rc == 0
                    || std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted
                {
                    return rc == 0;
                }
            }
        })
        .await
        .unwrap_or(false);
        let cpu = if exited { cpu_seconds(pid) } else { None };
        return Ok((child.wait().await?, cpu));
    }
    Ok((child.wait().await?, None))
}

/// The CPU time `/proc/<pid>/stat` charges an exited process: its user and
/// system time and its waited-for children's.
#[cfg(target_os = "linux")]
fn cpu_seconds(pid: u32) -> Option<f64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The fields after the parenthesised command name, from `state` on.
    let fields: Vec<&str> = stat.get(stat.rfind(')')? + 2..)?.split(' ').collect();
    let ticks: u64 = [11, 12, 13, 14]
        .iter()
        .map(|&i| fields.get(i)?.parse::<u64>().ok())
        .sum::<Option<u64>>()?;
    let per_second = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    (per_second > 0).then(|| ticks as f64 / per_second as f64)
}

/// Kills every process left in the process group a step's main process led.
fn end_process_group(group: Option<u32>) {
    #[cfg(unix)]
    if let Some(group) = group.and_then(|g| i32::try_from(g).ok()) {
        // SAFETY: `killpg` only sends a signal; a group already gone is
        // ESRCH, which is fine.
        unsafe {
            libc::killpg(group, libc::SIGKILL);
        }
    }
    #[cfg(not(unix))]
    let _ = group;
}

/// How many times a program the kernel finds busy is spawned again. The
/// waits double from 10 ms, about 630 ms in all. The isolate backend gives
/// such a program three more runs over about 175 ms (`MAX_TRANSIENT_RETRIES`
/// in `isolate.rs`), since each of its retries is a whole isolate run and a
/// busy program still costs only its own exit or a SystemError retry there.
/// Here a retry is one spawn, and a SystemError has no retry on the stacks
/// the mock judges for, so the mock waits longer.
const BUSY_SPAWN_RETRIES: u32 = 6;

/// Spawn `command`, spawning it again while the kernel refuses its program
/// as busy (`ETXTBSY`): any process still holds it open for writing. In a
/// worker that writes the programs it runs (a compile output fetched into
/// its cache, say), that process is a child another thread forked while the
/// write was open, which holds it until the child execs, so the refusal
/// passes within moments; the isolate backend runs such a program again
/// too. The waits are bounded and end early when the step is stopped; a
/// program still busy after them fails as the sandbox's error. `on_busy` is
/// told of each refused spawn (its number, from 1) before the wait. Returns
/// the child with the time it started, or `None` when the step was stopped
/// while it waited: then it never ran.
async fn spawn_when_not_busy(
    command: &mut Command,
    stop: &mut Stop,
    mut on_busy: impl FnMut(u32),
) -> Result<Option<(Instant, tokio::process::Child)>, SandboxError> {
    let mut attempt = 0;
    loop {
        let start = Instant::now();
        match command.spawn() {
            Ok(child) => return Ok(Some((start, child))),
            Err(err)
                if err.kind() == std::io::ErrorKind::ExecutableFileBusy
                    && attempt < BUSY_SPAWN_RETRIES =>
            {
                on_busy(attempt + 1);
                let backoff_ms = 10u64 << attempt;
                tokio::select! {
                    biased;
                    () = stop.requested() => return Ok(None),
                    () = tokio::time::sleep(Duration::from_millis(backoff_ms)) => {}
                }
                attempt += 1;
            }
            Err(err) => {
                return Err(SandboxError::Execution(format!(
                    "failed to spawn mock sandbox process: {err}"
                )));
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct MockSandboxManager {
    base_dir: PathBuf,
    sandboxes: Arc<RwLock<HashMap<String, PathBuf>>>,
}

impl Default for MockSandboxManager {
    fn default() -> Self {
        // Scope the base directory by PID so concurrent worker processes don't
        // race on the same `box_id` directory under a shared temp root.
        let pid = std::process::id();
        Self::new(std::env::temp_dir().join(format!("broccoli-mock-sandbox-{pid}")))
    }
}

impl MockSandboxManager {
    pub fn new(base_dir: PathBuf) -> Self {
        Self {
            base_dir,
            sandboxes: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    async fn get_sandbox_path(&self, box_id: &str) -> Result<PathBuf, SandboxError> {
        if let Some(path) = self.sandboxes.read().await.get(box_id).cloned() {
            return Ok(path);
        }

        let fallback = self.base_dir.join(box_id);
        if tokio::fs::try_exists(&fallback).await.map_err(|err| {
            SandboxError::Execution(format!("failed to inspect sandbox path: {err}"))
        })? {
            return Ok(fallback);
        }

        Err(SandboxError::Execution(format!(
            "mock sandbox not found for box id: {box_id}"
        )))
    }

    fn open_stdin(path: &PathBuf) -> Result<std::fs::File, SandboxError> {
        if Self::is_fifo(path) {
            // The child's stdin must be READ-ONLY: a FIFO delivers EOF only once
            // every write end closes, so if the consumer held a write end of its
            // own stdin (O_RDWR) it would never see EOF and an EOF-draining
            // checker would hang forever. We can't use a plain blocking O_RDONLY
            // open here - opening a FIFO read-only blocks until a writer appears,
            // which would stall this async task before the producer step runs.
            // Instead open O_RDONLY | O_NONBLOCK (returns immediately even with no
            // writer yet) and then clear O_NONBLOCK so the child's reads block
            // normally and observe EOF when the producer closes the write end.
            // This mirrors the real sandbox, whose children also get read-only
            // stdin.
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                use std::os::unix::io::AsRawFd;

                let file = OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NONBLOCK)
                    .open(path)
                    .map_err(|err| {
                        SandboxError::Execution(format!(
                            "failed to open stdin pipe {}: {err}",
                            path.display()
                        ))
                    })?;

                let fd = file.as_raw_fd();
                // SAFETY: `fd` is a valid open descriptor owned by `file` for the
                // duration of these calls.
                let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
                if flags < 0 {
                    return Err(SandboxError::Execution(format!(
                        "failed to read flags for stdin pipe {}: {}",
                        path.display(),
                        std::io::Error::last_os_error()
                    )));
                }
                let rc = unsafe { libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK) };
                if rc < 0 {
                    return Err(SandboxError::Execution(format!(
                        "failed to clear O_NONBLOCK for stdin pipe {}: {}",
                        path.display(),
                        std::io::Error::last_os_error()
                    )));
                }
                return Ok(file);
            }
            #[cfg(not(unix))]
            {
                return OpenOptions::new().read(true).open(path).map_err(|err| {
                    SandboxError::Execution(format!(
                        "failed to open stdin pipe {}: {err}",
                        path.display()
                    ))
                });
            }
        }

        std::fs::File::open(path).map_err(|err| {
            SandboxError::Execution(format!(
                "failed to open stdin file {}: {err}",
                path.display()
            ))
        })
    }

    fn open_stdout_stderr(
        path: &PathBuf,
        stream_name: &str,
    ) -> Result<std::fs::File, SandboxError> {
        if Self::is_fifo(path) {
            // Write-only, as isolate opens it: a read end of its own would
            // keep the program from ever seeing EPIPE once its reader has
            // gone. Opened without blocking (the worker's keep-alive is the
            // reader it needs), then made blocking for the program.
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                use std::os::unix::io::AsRawFd;

                let file = OpenOptions::new()
                    .write(true)
                    .custom_flags(libc::O_NONBLOCK)
                    .open(path)
                    .map_err(|err| {
                        SandboxError::Execution(format!(
                            "failed to open {stream_name} pipe {}: {err}",
                            path.display()
                        ))
                    })?;
                let fd = file.as_raw_fd();
                // SAFETY: `fd` is a valid open descriptor owned by `file`.
                let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
                if flags < 0
                    || unsafe { libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK) } < 0
                {
                    return Err(SandboxError::Execution(format!(
                        "failed to make {stream_name} pipe {} blocking: {}",
                        path.display(),
                        std::io::Error::last_os_error()
                    )));
                }
                return Ok(file);
            }
            #[cfg(not(unix))]
            return OpenOptions::new().write(true).open(path).map_err(|err| {
                SandboxError::Execution(format!(
                    "failed to open {stream_name} pipe {}: {err}",
                    path.display()
                ))
            });
        }

        std::fs::File::create(path).map_err(|err| {
            SandboxError::Execution(format!(
                "failed to create {stream_name} file {}: {err}",
                path.display()
            ))
        })
    }

    fn is_fifo(path: &PathBuf) -> bool {
        #[cfg(unix)]
        {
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

    /// Where absolute path `arg` lands in the mock box when it lies under the
    /// inside path of one of `rules`, which the mock maps into the box (see
    /// [`Self::apply_directory_rule`]).
    fn mapped_path(sandbox_path: &Path, rules: &[DirectoryRule], arg: &str) -> Option<PathBuf> {
        let arg = Path::new(arg);
        if !arg.is_absolute() {
            return None;
        }
        rules
            .iter()
            .find(|rule| arg.starts_with(&rule.inside_path))
            .and_then(|_| Self::resolve_inside_path(sandbox_path, arg).ok())
    }

    fn resolve_inside_path(base: &Path, inside: &Path) -> Result<PathBuf, SandboxError> {
        let mut resolved = base.to_path_buf();
        for component in inside.components() {
            match component {
                Component::RootDir | Component::CurDir => {}
                Component::Normal(part) => resolved.push(part),
                Component::ParentDir => {
                    return Err(SandboxError::Initialization(format!(
                        "invalid inside_path with parent traversal: {}",
                        inside.display()
                    )));
                }
                Component::Prefix(_) => {
                    return Err(SandboxError::Initialization(format!(
                        "unsupported inside_path prefix: {}",
                        inside.display()
                    )));
                }
            }
        }
        Ok(resolved)
    }

    /// Refuse a program named by a host path the box does not see, as isolate
    /// would: an absolute program path lies under `/box`, a directory rule's
    /// inside path or one of [`super::BOX_SYSTEM_DIRS`].
    fn check_program_in_box(program: &str, rules: &[DirectoryRule]) -> Result<(), SandboxError> {
        let program = Path::new(program);
        let in_box = !program.is_absolute()
            || program.starts_with("/box")
            || super::BOX_SYSTEM_DIRS
                .iter()
                .any(|dir| program.starts_with(dir))
            || rules
                .iter()
                .any(|rule| program.starts_with(&rule.inside_path));
        if in_box {
            Ok(())
        } else {
            Err(SandboxError::Execution(format!(
                "program {} is outside the box: a step runs a program the box sees",
                program.display()
            )))
        }
    }

    /// Where a redirect path lands, read the way isolate reads it: inside the
    /// box, where `/box` is the working directory and `/channels` the shared
    /// channels. A path naming the host's own filesystem is refused, since
    /// isolate opens redirects after entering the box and never sees it.
    fn resolve_runtime_path(sandbox_path: &Path, path: &Path) -> Result<PathBuf, SandboxError> {
        if let Ok(stripped) = path.strip_prefix("/channels") {
            Ok(sandbox_path.join("channels").join(stripped))
        } else if let Ok(stripped) = path.strip_prefix("/box") {
            Ok(sandbox_path.join(stripped))
        } else if path.is_absolute() {
            Err(SandboxError::Execution(format!(
                "redirect {} is outside the box: a redirect names a path inside the box",
                path.display()
            )))
        } else {
            Ok(sandbox_path.join(path))
        }
    }

    async fn remove_existing_target(path: &Path) -> Result<(), SandboxError> {
        if !fs::try_exists(path).await.map_err(|err| {
            SandboxError::Initialization(format!("failed to inspect mapped path: {err}"))
        })? {
            return Ok(());
        }

        let metadata = fs::symlink_metadata(path).await.map_err(|err| {
            SandboxError::Initialization(format!("failed to inspect mapped metadata: {err}"))
        })?;

        if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() {
            fs::remove_dir_all(path).await.map_err(|err| {
                SandboxError::Initialization(format!("failed to remove mapped directory: {err}"))
            })
        } else {
            fs::remove_file(path).await.map_err(|err| {
                SandboxError::Initialization(format!("failed to remove mapped file: {err}"))
            })
        }
    }

    async fn apply_directory_rule(
        sandbox_path: &Path,
        rule: &DirectoryRule,
    ) -> Result<(), SandboxError> {
        let inside_path = Self::resolve_inside_path(sandbox_path, &rule.inside_path)?;

        if let Some(parent) = inside_path.parent() {
            fs::create_dir_all(parent).await.map_err(|err| {
                SandboxError::Initialization(format!(
                    "failed to create parent directory for mapping {}: {err}",
                    parent.display()
                ))
            })?;
        }

        match &rule.outside_path {
            Some(outside_path) => {
                if !fs::try_exists(outside_path).await.map_err(|err| {
                    SandboxError::Initialization(format!(
                        "failed to inspect outside_path {}: {err}",
                        outside_path.display()
                    ))
                })? {
                    fs::create_dir_all(outside_path).await.map_err(|err| {
                        SandboxError::Initialization(format!(
                            "failed to create outside_path {}: {err}",
                            outside_path.display()
                        ))
                    })?;
                }

                Self::remove_existing_target(&inside_path).await?;

                #[cfg(unix)]
                match std::os::unix::fs::symlink(outside_path, &inside_path) {
                    Ok(()) => {}
                    Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                        if let Ok(target) = std::fs::read_link(&inside_path)
                            && target != *outside_path
                        {
                            return Err(SandboxError::Initialization(format!(
                                "mock directory mapping {} exists but points to {}, expected {}",
                                inside_path.display(),
                                target.display(),
                                outside_path.display()
                            )));
                        }
                    }
                    Err(err) => {
                        return Err(SandboxError::Initialization(format!(
                            "failed to create mock directory mapping {} -> {}: {err}",
                            inside_path.display(),
                            outside_path.display()
                        )));
                    }
                }
                #[cfg(not(unix))]
                std::os::windows::fs::symlink_dir(outside_path, &inside_path).map_err(|err| {
                    SandboxError::Initialization(format!(
                        "failed to create mock directory mapping {} -> {}: {err}",
                        inside_path.display(),
                        outside_path.display()
                    ))
                })?;
            }
            None => {
                fs::create_dir_all(&inside_path).await.map_err(|err| {
                    SandboxError::Initialization(format!(
                        "failed to create inside_path {}: {err}",
                        inside_path.display()
                    ))
                })?;
            }
        }

        Ok(())
    }

    async fn apply_directory_rules(
        sandbox_path: &Path,
        directory_rules: &[DirectoryRule],
    ) -> Result<(), SandboxError> {
        for rule in directory_rules {
            Self::apply_directory_rule(sandbox_path, rule).await?;
        }
        Ok(())
    }
}

#[async_trait]
impl SandboxManager for MockSandboxManager {
    async fn create_sandbox(&self, id: Option<&str>) -> Result<PathBuf, SandboxError> {
        let box_id = id.unwrap_or("0").to_string();
        if box_id.is_empty() {
            return Err(SandboxError::Initialization(
                "mock sandbox box id cannot be empty".to_string(),
            ));
        }

        let sandbox_path = self.base_dir.join(&box_id);
        debug!(box_id = %box_id, path = %sandbox_path.display(), "Creating mock sandbox");

        if tokio::fs::try_exists(&sandbox_path).await.map_err(|err| {
            SandboxError::Initialization(format!("failed to inspect mock sandbox path: {err}"))
        })? {
            tokio::fs::remove_dir_all(&sandbox_path)
                .await
                .map_err(|err| {
                    SandboxError::Initialization(format!(
                        "failed to reset mock sandbox directory: {err}"
                    ))
                })?;
        }

        tokio::fs::create_dir_all(&sandbox_path)
            .await
            .map_err(|err| {
                SandboxError::Initialization(format!(
                    "failed to create mock sandbox directory: {err}"
                ))
            })?;

        self.sandboxes
            .write()
            .await
            .insert(box_id, sandbox_path.clone());

        Ok(sandbox_path)
    }

    async fn remove_sandbox(&self, id: &str) -> Result<(), SandboxError> {
        let known_path = self.sandboxes.write().await.remove(id);
        let sandbox_path = known_path.unwrap_or_else(|| self.base_dir.join(id));
        debug!(box_id = %id, path = %sandbox_path.display(), "Removing mock sandbox");

        if tokio::fs::try_exists(&sandbox_path).await.map_err(|err| {
            SandboxError::Execution(format!("failed to inspect mock sandbox path: {err}"))
        })? {
            tokio::fs::remove_dir_all(&sandbox_path)
                .await
                .map_err(|err| {
                    SandboxError::Execution(format!("failed to remove mock sandbox: {err}"))
                })?;
        }

        Ok(())
    }

    async fn execute_until(
        &self,
        box_id: &str,
        argv: Vec<String>,
        run_options: &RunOptions,
        mut stop: Stop,
    ) -> Result<ExecutionResult, SandboxError> {
        if argv.is_empty() {
            return Err(SandboxError::Execution(
                "mock sandbox requires at least one argv element".to_string(),
            ));
        }
        // The arbiter ended before this step started: it never runs.
        if stop.is_requested() {
            return Ok(super::stopped_before_it_ran());
        }

        Self::check_program_in_box(&argv[0], &run_options.directory_rules)?;
        let sandbox_path = self.get_sandbox_path(box_id).await?;
        debug!(box_id = %box_id, argv = ?argv, cwd = %sandbox_path.display(), "Executing command in mock sandbox");

        let rewritten_argv: Vec<String> = argv
            .iter()
            .map(|arg| {
                if let Some(rest) = arg.strip_prefix("/box/") {
                    sandbox_path.join(rest).to_string_lossy().into_owned()
                } else if arg == "/box" {
                    sandbox_path.to_string_lossy().into_owned()
                } else if let Some(mapped) =
                    Self::mapped_path(&sandbox_path, &run_options.directory_rules, arg)
                {
                    // A path under a directory rule (a platform tool's
                    // `/tools/<name>`, say): the rule's mapping in the box.
                    mapped.to_string_lossy().into_owned()
                } else {
                    arg.clone()
                }
            })
            .collect();

        let mut command = Command::new(&rewritten_argv[0]);
        command.args(rewritten_argv.iter().skip(1));
        command.current_dir(&sandbox_path);
        apply_env_rules(&mut command, &run_options.env_rules);

        Self::apply_directory_rules(&sandbox_path, &run_options.directory_rules).await?;

        if let Some(stdin_path) = &run_options.stdin {
            let stdin_path = Self::resolve_runtime_path(&sandbox_path, stdin_path)?;
            let stdin_file = Self::open_stdin(&stdin_path)?;
            command.stdin(Stdio::from(stdin_file));
        }

        if let Some(stdout_path) = &run_options.stdout {
            let stdout_path = Self::resolve_runtime_path(&sandbox_path, stdout_path)?;
            if let Some(parent) = stdout_path.parent() {
                tokio::fs::create_dir_all(parent).await.map_err(|err| {
                    SandboxError::Execution(format!(
                        "failed to create stdout directory {}: {err}",
                        parent.display()
                    ))
                })?;
            }
            let stdout_file = Self::open_stdout_stderr(&stdout_path, "stdout")?;
            command.stdout(Stdio::from(stdout_file));
        } else {
            command.stdout(Stdio::piped());
        }

        if let Some(stderr_path) = &run_options.stderr {
            let stderr_path = Self::resolve_runtime_path(&sandbox_path, stderr_path)?;
            if let Some(parent) = stderr_path.parent() {
                tokio::fs::create_dir_all(parent).await.map_err(|err| {
                    SandboxError::Execution(format!(
                        "failed to create stderr directory {}: {err}",
                        parent.display()
                    ))
                })?;
            }
            let stderr_file = Self::open_stdout_stderr(&stderr_path, "stderr")?;
            command.stderr(Stdio::from(stderr_file));
        } else {
            command.stderr(Stdio::piped());
        }

        // Each step runs in its own process group, which ends with the step
        // (see `end_process_group`), as isolate ends every process of a box.
        #[cfg(unix)]
        command.process_group(0);

        let busy = |attempt| {
            warn!(box_id = %box_id, attempt, "Mock sandbox program busy (ETXTBSY), spawning it again after backoff");
        };
        let (start, mut child) = match spawn_when_not_busy(&mut command, &mut stop, busy).await? {
            Some(running) => running,
            None => return Ok(super::stopped_before_it_ran()),
        };
        let group = child.id();

        let piped_stdout_handle = child.stdout.take();
        let piped_stderr_handle = child.stderr.take();

        let stdout_task = piped_stdout_handle.map(|s| tokio::spawn(read_capped_drain(s)));
        let stderr_task = piped_stderr_handle.map(|s| tokio::spawn(read_capped_drain(s)));

        let time_limit_secs = run_options.resource_limits.wall_time_limit.or_else(|| {
            run_options
                .resource_limits
                .time_limit
                .map(|t| (t * 1.5).max(t + 5.0))
        });

        let timeout_dur = time_limit_secs.map(Duration::from_secs_f64);
        let mut stopped = false;
        let mut cpu_time = None;
        // `biased`: a program that has already ended is reported as it ended,
        // never as timed out or stopped.
        let (timed_out, exit_status) = tokio::select! {
            biased;
            result = wait_charging_cpu(&mut child) => {
                let (status, cpu) = result.map_err(|err| {
                    SandboxError::Execution(format!("failed to wait mock sandbox process: {err}"))
                })?;
                cpu_time = cpu;
                (false, status)
            }
            _ = async {
                match timeout_dur {
                    Some(limit) => tokio::time::sleep(limit).await,
                    None => std::future::pending().await,
                }
            } => {
                end_process_group(group);
                let _ = child.kill().await;
                let _ = child.wait().await;
                (true, std::process::ExitStatus::default())
            }
            _ = stop.requested() => {
                end_process_group(group);
                let _ = child.kill().await;
                let (status, cpu) = wait_charging_cpu(&mut child)
                    .await
                    .map_err(|err| {
                        SandboxError::Execution(format!(
                            "failed to wait mock sandbox process: {err}"
                        ))
                    })?;
                cpu_time = cpu;
                // A program that ended on its own before the kill reached it
                // is reported as it ended.
                #[cfg(unix)]
                {
                    stopped = status.signal() == Some(libc::SIGKILL);
                }
                #[cfg(not(unix))]
                {
                    stopped = true;
                }
                (false, status)
            }
        };
        // Whatever the step forked ends with it, so nothing it left behind
        // holds its pipes open.
        end_process_group(group);

        let elapsed = start.elapsed().as_secs_f64();

        let piped_stdout_bytes = if let Some(task) = stdout_task {
            task.await.unwrap_or_default()
        } else {
            Vec::new()
        };
        let piped_stderr_bytes = if let Some(task) = stderr_task {
            task.await.unwrap_or_default()
        } else {
            Vec::new()
        };

        let stdout = if let Some(path) = &run_options.stdout {
            let resolved = Self::resolve_runtime_path(&sandbox_path, path)?;
            if Self::is_fifo(&resolved) {
                String::new()
            } else {
                match read_redirect(&sandbox_path, &resolved).await {
                    Ok(Redirect::Text(text)) => text,
                    _ => String::new(),
                }
            }
        } else {
            text_preview_from_bytes(piped_stdout_bytes, false)
        };

        let stderr = if let Some(path) = &run_options.stderr {
            let resolved = Self::resolve_runtime_path(&sandbox_path, path)?;
            if Self::is_fifo(&resolved) {
                String::new()
            } else {
                match read_redirect(&sandbox_path, &resolved).await {
                    Ok(Redirect::Text(text)) => text,
                    _ => String::new(),
                }
            }
        } else {
            text_preview_from_bytes(piped_stderr_bytes, false)
        };

        let exit_code = if timed_out { None } else { exit_status.code() };
        #[cfg(unix)]
        let signal = if timed_out {
            None
        } else {
            exit_status.signal()
        };
        #[cfg(not(unix))]
        let signal: Option<i32> = None;
        let success = !timed_out && exit_status.success();

        if timed_out {
            warn!(box_id = %box_id, time_used = elapsed, "Mock sandbox process killed (wall-time limit exceeded)");
        } else if success {
            debug!(box_id = %box_id, exit_code = ?exit_code, time_used = elapsed, "Mock sandbox command finished");
        } else {
            warn!(box_id = %box_id, exit_code = ?exit_code, signal = ?signal, time_used = elapsed, "Mock sandbox command failed");
        }

        let status = if timed_out {
            "TO".to_string()
        } else if success {
            "OK".to_string()
        } else if signal.is_some() {
            "SG".to_string()
        } else {
            "RE".to_string()
        };

        Ok(ExecutionResult {
            exit_code,
            signal,
            time_used: cpu_time.unwrap_or(elapsed),
            wall_time_used: elapsed,
            memory_used: None,
            killed: timed_out || signal.is_some(),
            cg_oom_killed: false,
            // The mock enforces only the wall clock.
            sandbox_status: if timed_out {
                SandboxStatus::WallTimedOut
            } else {
                SandboxStatus::from_isolate(&status, "")
            },
            status,
            message: if timed_out {
                "wall-time limit exceeded".to_string()
            } else if success {
                String::new()
            } else {
                format!("mock sandbox process exited with status: {}", exit_status)
            },
            stdout,
            stderr,
            stopped,
            reader_finished: false,
            start_failure: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The mock backend captures output through the shared preview helper,
    /// byte for byte: `printf 'a\0b'` emits a literal NUL and it is kept.
    #[cfg(unix)]
    #[tokio::test]
    async fn mock_piped_stdout_keeps_nul_bytes() {
        let manager = MockSandboxManager::new(std::env::temp_dir().join(format!(
            "broccoli-mock-sandbox-nul-test-{}",
            std::process::id()
        )));
        manager.create_sandbox(Some("nul-test")).await.unwrap();

        let result = manager
            .execute(
                "nul-test",
                vec![
                    "/bin/sh".to_string(),
                    "-c".to_string(),
                    "printf 'a\\0b'".to_string(),
                ],
                &RunOptions::default(),
            )
            .await
            .unwrap();

        manager.remove_sandbox("nul-test").await.unwrap();

        assert_eq!(result.stdout, "a\0b");
    }

    /// Like isolate, a step sees only the environment its rules give it, never
    /// the worker's: `PATH` alone when it names none.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_step_sees_only_the_environment_its_rules_give_it() {
        let manager = MockSandboxManager::new(std::env::temp_dir().join(format!(
            "broccoli-mock-sandbox-env-test-{}",
            std::process::id()
        )));
        manager.create_sandbox(Some("env-test")).await.unwrap();
        let print = |rules: Vec<EnvRule>| RunOptions {
            env_rules: rules,
            ..RunOptions::default()
        };
        let argv = vec![
            "/bin/sh".to_string(),
            "-c".to_string(),
            "printf '%s|%s|%s' \"$PATH\" \"${HOME-unset}\" \"${BROCCOLI_MOCK_SET-unset}\""
                .to_string(),
        ];

        let bare = manager
            .execute("env-test", argv.clone(), &print(vec![]))
            .await
            .unwrap();
        let set = manager
            .execute(
                "env-test",
                argv,
                &print(vec![
                    EnvRule::Set("PATH".into(), "/bin".into()),
                    EnvRule::Set("BROCCOLI_MOCK_SET".into(), "yes".into()),
                ]),
            )
            .await
            .unwrap();
        manager.remove_sandbox("env-test").await.unwrap();

        assert_eq!(bare.stdout, "/usr/local/bin:/usr/bin:/bin|unset|unset");
        assert_eq!(set.stdout, "/bin|unset|yes");
    }

    /// Like isolate, the mock charges a step its own CPU time, never the
    /// time it spent waiting: an interactive program blocked on its peer is
    /// charged only what it computed, so a time limit judges the program,
    /// not the load on the host.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_step_is_charged_its_own_cpu_time_not_its_wall_time() {
        let manager = MockSandboxManager::new(std::env::temp_dir().join(format!(
            "broccoli-mock-sandbox-cpu-test-{}",
            std::process::id()
        )));
        manager.create_sandbox(Some("cpu-test")).await.unwrap();
        let options = RunOptions::default();
        let run = |script: &str| {
            manager.execute(
                "cpu-test",
                vec!["/bin/sh".to_string(), "-c".to_string(), script.to_string()],
                &options,
            )
        };

        let waits = run("sleep 1").await.unwrap();
        let computes = run("i=0; while [ $i -lt 300000 ]; do i=$((i+1)); done")
            .await
            .unwrap();
        manager.remove_sandbox("cpu-test").await.unwrap();

        assert!(waits.wall_time_used >= 1.0, "{waits:?}");
        assert!(
            waits.time_used < 0.5,
            "a sleeping step is charged {}",
            waits.time_used
        );
        assert!(computes.time_used > 0.0, "{computes:?}");
        assert!(
            computes.time_used <= computes.wall_time_used + 0.05,
            "{computes:?}"
        );
    }

    /// Like isolate, which kills every process of a box once its main
    /// process ends, the mock ends a step's whole process group: a child the
    /// step forked never outlives it, so a child holding the step's output
    /// open cannot keep the step from finishing.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_child_the_step_forked_ends_with_the_step() {
        let manager = MockSandboxManager::new(std::env::temp_dir().join(format!(
            "broccoli-mock-sandbox-fork-test-{}",
            std::process::id()
        )));
        let dir = manager.create_sandbox(Some("fork-test")).await.unwrap();

        let result = tokio::time::timeout(
            Duration::from_secs(60),
            manager.execute(
                "fork-test",
                vec![
                    "/bin/sh".to_string(),
                    "-c".to_string(),
                    "sleep 1000 & echo $! > child.pid; echo done".to_string(),
                ],
                &RunOptions::default(),
            ),
        )
        .await
        .expect("the step finishes while its child would sleep on")
        .unwrap();
        let pid: i32 = std::fs::read_to_string(dir.join("child.pid"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        manager.remove_sandbox("fork-test").await.unwrap();

        assert_eq!(result.stdout, "done\n");
        // Killed, the child is gone, a zombie its new parent has yet to reap
        // (`Z`) or being reaped (`X`): a reaper can take a zombie between two
        // reads, so `X` is as dead as `Z`. SIGKILL lands asynchronously, so a
        // loaded machine can still show the child running for a moment after
        // the step returns: wait for it, up to a bound far below the child's
        // 1000 s sleep, and report the read that decided.
        let still_running = || {
            let state = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            let (_, rest) = state.rsplit_once(") ")?;
            (!rest.starts_with(['Z', 'X', 'x'])).then_some(state)
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut running = still_running();
        while running.is_some() && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
            running = still_running();
        }
        if let Some(state) = running {
            panic!("the forked child outlived its step: {state}");
        }
    }

    /// A host path isolate never sees fails the step under the mock too,
    /// whether it names the program or a redirect.
    #[tokio::test]
    async fn a_host_path_outside_the_box_is_refused() {
        let manager = MockSandboxManager::new(std::env::temp_dir().join(format!(
            "broccoli-mock-sandbox-host-path-test-{}",
            std::process::id()
        )));
        manager.create_sandbox(Some("host-path")).await.unwrap();
        // A host directory isolate binds into no box.
        let host_dir = Path::new("/srv/broccoli-host");
        let program = host_dir.join("program").to_string_lossy().into_owned();

        let ran_host_program = manager
            .execute("host-path", vec![program], &RunOptions::default())
            .await;
        let redirect = RunOptions {
            stdout: Some(host_dir.join("out.txt")),
            ..RunOptions::default()
        };
        let redirected_to_host = manager
            .execute("host-path", vec!["/bin/true".to_string()], &redirect)
            .await;
        manager.remove_sandbox("host-path").await.unwrap();

        assert!(
            matches!(ran_host_program, Err(SandboxError::Execution(ref m)) if m.contains("outside the box")),
            "{ran_host_program:?}"
        );
        assert!(
            matches!(redirected_to_host, Err(SandboxError::Execution(ref m)) if m.contains("outside the box")),
            "{redirected_to_host:?}"
        );
    }

    /// A box holding a copy of `/bin/true` at `prog`, opened for writing as
    /// the worker's file is while it writes it, or as a child another thread
    /// forked holds it until that child execs.
    #[cfg(unix)]
    async fn box_with_a_program_held_for_writing(
        manager: &MockSandboxManager,
        box_id: &str,
    ) -> std::fs::File {
        use std::os::unix::fs::PermissionsExt;
        let dir = manager.create_sandbox(Some(box_id)).await.unwrap();
        let program = dir.join("prog");
        std::fs::copy("/bin/true", &program).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(&program)
            .unwrap()
    }

    /// The kernel refuses to run a program while any process holds it open
    /// for writing (`ETXTBSY`), and in a worker that writes the programs it
    /// runs, a child another thread forked holds the worker's write until
    /// that child execs. The program is run again once the write is let go,
    /// as the isolate backend runs it again, never failed as a sandbox error.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_program_the_kernel_finds_busy_is_run_again() {
        let manager = MockSandboxManager::new(std::env::temp_dir().join(format!(
            "broccoli-mock-sandbox-busy-test-{}",
            std::process::id()
        )));
        let writer = box_with_a_program_held_for_writing(&manager, "busy-test").await;
        let released = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(writer);
        });

        let result = manager
            .execute(
                "busy-test",
                vec!["/box/prog".to_string()],
                &RunOptions::default(),
            )
            .await;
        released.join().unwrap();
        manager.remove_sandbox("busy-test").await.unwrap();

        let result = result.expect("the program runs once its writer lets go");
        assert_eq!(result.exit_code, Some(0), "{result:?}");
    }

    /// A spawn the kernel refuses as busy is what the retry gets past: the
    /// program, let go of after the first refusal, starts on the second
    /// spawn.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_busy_program_starts_on_the_spawn_after_its_writer_lets_go() {
        let manager = MockSandboxManager::new(std::env::temp_dir().join(format!(
            "broccoli-mock-sandbox-busy-count-test-{}",
            std::process::id()
        )));
        let writer = box_with_a_program_held_for_writing(&manager, "busy-count-test").await;
        let program = manager
            .get_sandbox_path("busy-count-test")
            .await
            .unwrap()
            .join("prog");
        let mut command = Command::new(&program);
        let mut writer = Some(writer);
        let mut refused = Vec::new();

        let spawned = spawn_when_not_busy(&mut command, &mut Stop::never(), |attempt| {
            refused.push(attempt);
            writer.take();
        })
        .await;
        manager.remove_sandbox("busy-count-test").await.unwrap();

        assert_eq!(refused, vec![1]);
        let (_, mut child) = spawned.unwrap().expect("nothing stops the step");
        assert!(child.wait().await.unwrap().success());
    }

    /// A step stopped while it waits to spawn its busy program again ends at
    /// once, never spawning it again: the stop, sent on the first refusal,
    /// ends the wait before the second spawn.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_step_stopped_while_its_program_is_busy_never_runs() {
        let manager = MockSandboxManager::new(std::env::temp_dir().join(format!(
            "broccoli-mock-sandbox-busy-stop-test-{}",
            std::process::id()
        )));
        let writer = box_with_a_program_held_for_writing(&manager, "busy-stop-test").await;
        let program = manager
            .get_sandbox_path("busy-stop-test")
            .await
            .unwrap()
            .join("prog");
        let mut command = Command::new(&program);
        let (end, ended) = tokio::sync::watch::channel(false);
        let mut refused = Vec::new();

        let spawned = spawn_when_not_busy(&mut command, &mut Stop::when(ended), |attempt| {
            refused.push(attempt);
            end.send(true).unwrap();
        })
        .await;
        drop(writer);
        manager.remove_sandbox("busy-stop-test").await.unwrap();

        assert_eq!(refused, vec![1], "the program is spawned only once");
        assert!(
            spawned.unwrap().is_none(),
            "a step stopped while it waits never runs"
        );
    }

    /// A program still held for writing once the retries are spent fails as
    /// the sandbox's error, after a bounded wait.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_program_busy_past_every_retry_is_the_sandboxs_failure() {
        let manager = MockSandboxManager::new(std::env::temp_dir().join(format!(
            "broccoli-mock-sandbox-busy-forever-test-{}",
            std::process::id()
        )));
        let writer = box_with_a_program_held_for_writing(&manager, "busy-forever-test").await;

        let result = tokio::time::timeout(
            Duration::from_secs(30),
            manager.execute(
                "busy-forever-test",
                vec!["/box/prog".to_string()],
                &RunOptions::default(),
            ),
        )
        .await
        .expect("the retries are bounded");
        drop(writer);
        manager.remove_sandbox("busy-forever-test").await.unwrap();

        assert!(
            matches!(result, Err(SandboxError::Execution(ref m)) if m.contains("Text file busy")),
            "{result:?}"
        );
    }
}
