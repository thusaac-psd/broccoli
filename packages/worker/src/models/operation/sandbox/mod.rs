mod capture;
pub mod error;
pub mod isolate;
pub(super) mod leftover;
pub mod mock;

use async_trait::async_trait;
pub use broccoli_types::types::{
    DirectoryOptions, DirectoryRule, EnvRule, ExecutionResult, ResourceLimits, RunOptions,
    SandboxStatus,
};
use error::SandboxError;
use std::path::PathBuf;

/// Resolves once a running step must stop: its operation's arbiter
/// (`OperationTask::arbiter`) has ended. A step that ends with nothing never
/// stops this way.
#[derive(Clone, Default)]
pub struct Stop(Option<tokio::sync::watch::Receiver<bool>>);

impl std::fmt::Debug for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            Some(ended) => write!(f, "Stop(ended: {})", *ended.borrow()),
            None => f.write_str("Stop(never)"),
        }
    }
}

impl Stop {
    /// A stop that never comes.
    pub fn never() -> Self {
        Self(None)
    }

    /// A stop that comes once `ended` reads `true`.
    pub fn when(ended: tokio::sync::watch::Receiver<bool>) -> Self {
        Self(Some(ended))
    }

    /// Whether the step must already stop.
    pub fn is_requested(&self) -> bool {
        self.0.as_ref().is_some_and(|ended| *ended.borrow())
    }

    /// Completes once the step must stop; never, when nothing stops it.
    pub async fn requested(&mut self) {
        if let Some(ended) = &mut self.0
            && ended.wait_for(|ended| *ended).await.is_ok()
        {
            return;
        }
        std::future::pending().await
    }
}

/// What a step reports when its stop came before it started: it never ran,
/// and its operation's arbiter has decided without it.
pub fn stopped_before_it_ran() -> ExecutionResult {
    ExecutionResult {
        stopped: true,
        sandbox_status: SandboxStatus::Signaled,
        status: "SG".to_string(),
        message: "stopped before it started: the operation's arbiter had ended".to_string(),
        ..Default::default()
    }
}

/// The host directories a box sees besides `/box` and its directory rules:
/// isolate's built-in rules (`bin`, `dev`, `lib`, `lib64`, `proc`, `tmp`,
/// `usr`) and the `/etc` the isolate backend mounts for every step. The box's
/// `/dev` holds the host's devices and a `/dev/shm` of its own. A program
/// the sandbox runs lives under one of these, `/box` or a directory rule.
pub const BOX_SYSTEM_DIRS: &[&str] = &[
    "/bin", "/dev", "/etc", "/lib", "/lib64", "/proc", "/tmp", "/usr",
];

// `async_trait` marks each method `#[must_use]` on top of its boxed future.
#[allow(clippy::double_must_use)]
#[async_trait]
pub trait SandboxManager {
    async fn create_sandbox(&self, id: Option<&str>) -> Result<PathBuf, SandboxError>;
    async fn remove_sandbox(&self, id: &str) -> Result<(), SandboxError>;
    /// Runs `argv` in box `box_id` until it ends, or until `stop` comes:
    /// then the backend kills it and every process it started, and reports
    /// it [`ExecutionResult::stopped`], with the CPU time it had used. A
    /// program that ended on its own before the stop reached it is reported
    /// as it ended.
    async fn execute_until(
        &self,
        box_id: &str,
        argv: Vec<String>,
        run_options: &RunOptions,
        stop: Stop,
    ) -> Result<ExecutionResult, SandboxError>;

    /// Runs `argv` in box `box_id` until it ends.
    async fn execute(
        &self,
        box_id: &str,
        argv: Vec<String>,
        run_options: &RunOptions,
    ) -> Result<ExecutionResult, SandboxError> {
        self.execute_until(box_id, argv, run_options, Stop::never())
            .await
    }
}
