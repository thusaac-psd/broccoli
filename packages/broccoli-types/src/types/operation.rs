use serde::{Deserialize, Serialize};

use super::evaluate::OutputSpec;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum SessionFile {
    #[serde(rename = "path")]
    Path { path: String },
    #[serde(rename = "content")]
    Content { content: String },
    #[serde(rename = "blob")]
    Blob { hash: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Environment {
    pub id: String,
    /// The files the environment's steps find in the box, by path. A cached
    /// step finds only those it declares (see [`StepCacheConfig`]).
    pub files_in: Vec<(String, SessionFile)>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(tag = "type")]
pub enum IOTarget {
    #[serde(rename = "null")]
    Null,
    #[serde(rename = "inherit")]
    #[default]
    Inherit,
    #[serde(rename = "file")]
    File { path: String },
    #[serde(rename = "pipe")]
    Pipe { name: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct IOConfig {
    pub stdin: IOTarget,
    pub stdout: IOTarget,
    pub stderr: IOTarget,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DirectoryOptions {
    pub read_write: bool,
    pub allow_devices: bool,
    pub no_exec: bool,
    pub is_filesystem: bool,
    pub is_tmp: bool,
    pub no_recursive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectoryRule {
    pub inside_path: PathBuf,
    pub outside_path: Option<PathBuf>,
    pub options: DirectoryOptions,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum EnvRule {
    Inherit(String),
    Set(String, String),
    FullEnv,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ResourceLimits {
    pub time_limit: Option<f64>,
    pub wall_time_limit: Option<f64>,
    pub extra_time: Option<f64>,
    pub memory_limit: Option<u32>,
    pub stack_limit: Option<u32>,
    pub open_files_limit: Option<u32>,
    pub file_size_limit: Option<u32>,
    pub process_limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RunOptions {
    pub resource_limits: ResourceLimits,
    pub wait: bool,
    pub as_uid: Option<u32>,
    pub as_gid: Option<u32>,
    pub stdin: Option<PathBuf>,
    pub stdout: Option<PathBuf>,
    pub stderr: Option<PathBuf>,
    pub env_rules: Vec<EnvRule>,
    pub directory_rules: Vec<DirectoryRule>,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            resource_limits: ResourceLimits {
                time_limit: None,
                wall_time_limit: None,
                extra_time: None,
                memory_limit: None,
                stack_limit: None,
                open_files_limit: None,
                file_size_limit: None,
                process_limit: Some(1),
            },
            wait: true,
            as_uid: None,
            as_gid: None,
            stdin: None,
            stdout: None,
            stderr: None,
            // Default to NO inherited environment. The worker translates an empty
            // env_rules list into a minimal, secret-free environment (a fixed
            // PATH). Inheriting the worker's full environment by default would
            // leak DB/Redis/S3 credentials and the JWT secret into every sandboxed
            // process (contestant code, checkers, comparators). A step that
            // genuinely needs a variable must request it explicitly.
            env_rules: vec![],
            directory_rules: vec![],
        }
    }
}

/// How a step's outputs are reused: an operation whose step has the same
/// command, toolchain and `key_inputs` content takes them from the cache.
///
/// A cached step sees only the files it declares. The worker places the
/// environment's files named in `key_inputs` before it, and the others (a
/// test's input, say) only after the environment's last cached step, before
/// its first other one. So a compile names every file it reads, headers
/// included, and one that needs a file it does not name fails for want of it.
/// Of several files an environment lists for one path, the cached step sees
/// the first and later steps the last. An environment's cached steps run
/// before all its others.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepCacheConfig {
    /// The files, by their paths in the box, the step reads.
    pub key_inputs: Vec<String>,
    /// The step's outputs a cache entry holds. The worker resolves each one,
    /// a glob to every file it matches, when it stores the entry.
    pub outputs: Vec<OutputSpec>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    #[default]
    Generic,
    Compile,
    Testcase,
    CheckerCompile,
    Checker,
}

/// The comparator behind the built-in checker formats.
pub const COMPARE_TOOL: &str = "broccoli-compare";

/// The wrapper a compile runs under to refuse the pragmas and attributes a
/// contest does not allow in a C or C++ source before compiling it.
pub const SOURCE_GUARD_TOOL: &str = "broccoli-source-guard";

/// The platform tools every worker provides, from its `[worker.tools] dir`:
/// the only names a [`MountSource::PlatformTool`] mount resolves.
pub const PLATFORM_TOOLS: &[&str] = &[COMPARE_TOOL, SOURCE_GUARD_TOOL];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum MountSource {
    StepOutput { from_step: String, file: String },
    PlatformTool { name: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MountSpec {
    pub inside_path: String,
    pub source: MountSource,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    #[serde(default)]
    pub kind: StepKind,
    pub env_ref: String,
    pub argv: Vec<String>,
    pub conf: RunOptions,
    pub io: IOConfig,
    /// Files the worker uploads to the blob store after the step runs; their
    /// hashes come back in [`TaskExecutionResult::collected_outputs`]. A file
    /// that is the step's own stdout or stderr redirect, and whose exact bytes
    /// [`ExecutionResult::stdout`] or [`ExecutionResult::stderr`] already
    /// carries, is not uploaded and has no hash. A glob collects every file it
    /// matches, each under its own path.
    pub collect: Vec<OutputSpec>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub cache: Option<StepCacheConfig>,
    #[serde(default)]
    pub mounts: Vec<MountSpec>,
    /// For a compile step: how its toolchain says it could not start (the
    /// compile's [`CompileSpec::start_failure`](super::CompileSpec)). When the
    /// step fails with output its signs read as a failure to start, the
    /// worker compiles the signs' probe the same way and reports what it
    /// found in [`ExecutionResult::start_failure`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_failure: Option<super::StartFailureSigns>,
}

/// A FIFO joining two steps that run at once in different boxes, at
/// `/channels/<name>` in the boxes of the steps that use it.
///
/// A step sees only its own channels: those its standard streams name
/// ([`IOTarget::Pipe`]) and those whose `producer_step` or `consumer_step` it
/// is. `/channels` is read-only, so a step can leave nothing there for
/// another, and a step that uses no channel has no `/channels`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Channel {
    pub name: String,
    /// The id of the step that writes this channel, when its program opens the
    /// FIFO by its path (an argument) rather than on its standard output or
    /// error. The worker sees only the standard streams for itself, so naming
    /// the step here is what gives it the FIFO, and what keeps a peer from
    /// waiting until its wall time for a writer that never opens its end. A
    /// step whose standard stream already names the channel comes first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub producer_step: Option<String>,
    /// The id of the step that reads this channel, when its program opens the
    /// FIFO by its path rather than on its standard input. Naming it gives the
    /// step the FIFO, and lets the worker hold the writer's bytes until this
    /// reader has opened its end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consumer_step: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OperationTask {
    pub environments: Vec<Environment>,
    pub tasks: Vec<Step>,
    #[serde(default)]
    pub channels: Vec<Channel>,
    /// When set and that worker is live, the host routes this operation to
    /// the worker's private stream instead of the shared one. Used by admin
    /// probe / pinned-rejudge flows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_worker_id: Option<String>,
    /// Evaluator-owned correlation: the evaluate batch this operation belongs
    /// to. When set together with `test_case_id`, the host records the
    /// dispatched task in its cancel registry so cancel_test_cases can later
    /// short-circuit pending work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evaluate_batch_id: Option<String>,
    /// Test case this operation evaluates. Paired with `evaluate_batch_id`
    /// to scope cancellation to a subset of in-flight work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_case_id: Option<i32>,
    /// The step whose end decides the operation, such as a communication
    /// problem's manager. Once it ends, the worker stops every step still
    /// running beside it ([`ExecutionResult::stopped`]): what they do after
    /// the decision changes nothing, and they would otherwise hold the worker
    /// until their wall time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arbiter: Option<String>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct OperationResult {
    pub success: bool,
    pub task_results: HashMap<String, TaskExecutionResult>,
    pub error: Option<String>,
}

impl OperationResult {
    pub const CANCELLED_BY_HOST: &'static str = "Cancelled by host";

    pub fn cancelled_by_host() -> Self {
        Self {
            success: false,
            task_results: HashMap::new(),
            error: Some(Self::CANCELLED_BY_HOST.to_string()),
        }
    }

    pub fn is_cancelled_by_host(&self) -> bool {
        !self.success
            && self.task_results.is_empty()
            && self.error.as_deref() == Some(Self::CANCELLED_BY_HOST)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskExecutionResult {
    pub task_id: String,
    pub success: bool,
    pub sandbox_result: ExecutionResult,
    /// Blob hash of each uploaded [`Step::collect`] file, by name.
    #[serde(default)]
    pub collected_outputs: HashMap<String, String>,
}

/// Normalized sandbox termination status, mapped once at the worker sandbox
/// boundary from backend-specific signals (e.g. isolate's `meta` status codes).
/// Consumers match on this instead of the raw [`ExecutionResult::status`]
/// string, which is retained for diagnostics only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SandboxStatus {
    /// The program ran to completion and exited with code 0.
    Ok,
    /// The program exceeded its CPU time limit: it spent the time itself.
    TimedOut,
    /// The program exceeded its wall-clock limit while still under its CPU
    /// limit: it spent the time waiting, on input, on a peer, or for a CPU
    /// the host did not give it.
    WallTimedOut,
    /// The program was terminated by a signal.
    Signaled,
    /// The program exited with a non-zero exit code.
    NonZeroExit,
    /// The sandbox itself failed internally (isolate `XX`).
    InternalError,
    /// No status was recorded: the step never ran.
    #[default]
    Unknown,
}

impl SandboxStatus {
    /// Map an isolate `meta` status code (or the empty/`OK`/`UNKNOWN` sentinels)
    /// and its `message` to a normalized status. This is the single place raw
    /// isolate status strings are interpreted: isolate reports both time
    /// limits as `TO` and names the wall clock in the message.
    pub fn from_isolate(status: &str, message: &str) -> Self {
        match status {
            "OK" => Self::Ok,
            "TO" if message.contains("wall clock") => Self::WallTimedOut,
            "TO" => Self::TimedOut,
            "SG" => Self::Signaled,
            "RE" => Self::NonZeroExit,
            "XX" => Self::InternalError,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionResult {
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub signal: Option<i32>,
    #[serde(default)]
    pub time_used: f64,
    #[serde(default)]
    pub wall_time_used: f64,
    #[serde(default)]
    pub memory_used: Option<u32>,
    #[serde(default)]
    pub killed: bool,
    #[serde(default)]
    pub cg_oom_killed: bool,
    /// Raw backend status string (isolate `meta` code), kept for diagnostics.
    /// Match on [`ExecutionResult::sandbox_status`] for control flow instead.
    #[serde(default)]
    pub status: String,
    /// Normalized sandbox status, mapped once at the sandbox backend;
    /// [`SandboxStatus::Unknown`] for a step that never ran.
    #[serde(default)]
    pub sandbox_status: SandboxStatus,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub stdout: String,
    #[serde(default)]
    pub stderr: String,
    /// The worker stopped the program because its operation's arbiter
    /// ([`OperationTask::arbiter`]) had ended: it was still running when the
    /// decision was made. It reports the CPU time it used up to then.
    #[serde(default)]
    pub stopped: bool,
    /// A channel this step wrote had its reader finish while the step still
    /// ran, so a write the step made after that failed (SIGPIPE): the reader
    /// had what it needed. `false` for a step that writes no channel, whose
    /// SIGPIPE is its own doing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reader_finished: bool,
    /// What the worker found when this compile failed with output its
    /// toolchain's signs read as a failure to start ([`Step::start_failure`]);
    /// `None` when the output does not read so or the step declares no signs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_failure: Option<StartFailureFinding>,
}

/// What the worker found about a compile whose output read as its toolchain
/// failing to start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "found", rename_all = "snake_case")]
pub enum StartFailureFinding {
    /// The probe compiled with the same toolchain and limits: the toolchain
    /// starts, so the failure depends on the submitted source.
    ProbeCompiled,
    /// The probe failed too: the toolchain cannot start on this host now.
    ProbeFailed,
    /// The signs declare no probe, so nothing confirms the failure.
    NoProbe,
    /// The worker could not check: the signs do not parse, or the probe
    /// could not be run.
    Unchecked { reason: String },
}

impl Default for ExecutionResult {
    fn default() -> Self {
        Self {
            exit_code: None,
            signal: None,
            time_used: 0.0,
            wall_time_used: 0.0,
            memory_used: None,
            killed: false,
            cg_oom_killed: false,
            status: "UNKNOWN".to_string(),
            sandbox_status: SandboxStatus::Unknown,
            message: String::new(),
            stdout: String::new(),
            stderr: String::new(),
            stopped: false,
            reader_finished: false,
            start_failure: None,
        }
    }
}

pub type SandboxResult = ExecutionResult;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_status_maps_isolate_codes() {
        assert_eq!(SandboxStatus::from_isolate("OK", ""), SandboxStatus::Ok);
        assert_eq!(
            SandboxStatus::from_isolate("TO", "Time limit exceeded"),
            SandboxStatus::TimedOut
        );
        assert_eq!(
            SandboxStatus::from_isolate("TO", "Time limit exceeded (wall clock)"),
            SandboxStatus::WallTimedOut
        );
        assert_eq!(
            SandboxStatus::from_isolate("SG", ""),
            SandboxStatus::Signaled
        );
        assert_eq!(
            SandboxStatus::from_isolate("RE", ""),
            SandboxStatus::NonZeroExit
        );
        assert_eq!(
            SandboxStatus::from_isolate("XX", ""),
            SandboxStatus::InternalError
        );
        assert_eq!(SandboxStatus::from_isolate("", ""), SandboxStatus::Unknown);
        assert_eq!(
            SandboxStatus::from_isolate("UNKNOWN", ""),
            SandboxStatus::Unknown
        );
    }

    #[test]
    fn step_kind_defaults_to_generic_when_omitted() {
        let step: Step = serde_json::from_value(serde_json::json!({
            "id": "plain",
            "env_ref": "sandbox",
            "argv": ["echo", "ok"],
            "conf": {},
            "io": {
                "stdin": {"type": "null"},
                "stdout": {"type": "null"},
                "stderr": {"type": "null"}
            },
            "collect": []
        }))
        .unwrap();

        assert_eq!(step.kind, StepKind::Generic);
    }

    #[test]
    fn step_kind_uses_snake_case_wire_values() {
        let value = serde_json::to_value(StepKind::CheckerCompile).unwrap();
        assert_eq!(value, serde_json::json!("checker_compile"));
    }

    #[test]
    fn mount_source_step_output_round_trips_with_tag() {
        let source = MountSource::StepOutput {
            from_step: "compile".to_string(),
            file: "checker".to_string(),
        };

        let json = serde_json::to_value(&source).unwrap();
        assert_eq!(json["source"], "step_output");
        assert_eq!(json["from_step"], "compile");
        assert_eq!(json["file"], "checker");

        let back: MountSource = serde_json::from_value(json).unwrap();
        match back {
            MountSource::StepOutput { from_step, file } => {
                assert_eq!(from_step, "compile");
                assert_eq!(file, "checker");
            }
            _ => panic!("expected step_output variant"),
        }
    }

    #[test]
    fn mount_source_platform_tool_round_trips_with_tag() {
        let source = MountSource::PlatformTool {
            name: "testlib".to_string(),
        };

        let json = serde_json::to_value(&source).unwrap();
        assert_eq!(json["source"], "platform_tool");
        assert_eq!(json["name"], "testlib");

        let back: MountSource = serde_json::from_value(json).unwrap();
        match back {
            MountSource::PlatformTool { name } => assert_eq!(name, "testlib"),
            _ => panic!("expected platform_tool variant"),
        }
    }

    #[test]
    fn mount_spec_round_trips() {
        let spec = MountSpec {
            inside_path: "/sandbox/checker".to_string(),
            source: MountSource::StepOutput {
                from_step: "checker_compile".to_string(),
                file: "checker.bin".to_string(),
            },
        };

        let json = serde_json::to_value(&spec).unwrap();
        assert_eq!(json["inside_path"], "/sandbox/checker");
        assert_eq!(json["source"]["source"], "step_output");

        let back: MountSpec = serde_json::from_value(json).unwrap();
        assert_eq!(back.inside_path, "/sandbox/checker");
        match back.source {
            MountSource::StepOutput { from_step, file } => {
                assert_eq!(from_step, "checker_compile");
                assert_eq!(file, "checker.bin");
            }
            _ => panic!("expected step_output variant"),
        }
    }

    #[test]
    fn step_round_trips_with_mounts() {
        let step = Step {
            id: "checker".to_string(),
            kind: StepKind::Checker,
            env_ref: "sandbox".to_string(),
            argv: vec!["checker".to_string()],
            conf: RunOptions::default(),
            io: IOConfig::default(),
            collect: vec![],
            depends_on: vec![],
            cache: None,
            mounts: vec![MountSpec {
                inside_path: "/tool".to_string(),
                source: MountSource::PlatformTool {
                    name: "testlib".to_string(),
                },
            }],
            start_failure: None,
        };

        let json = serde_json::to_value(&step).unwrap();
        let back: Step = serde_json::from_value(json).unwrap();
        assert_eq!(back.mounts.len(), 1);
        assert_eq!(back.mounts[0].inside_path, "/tool");
    }

    #[test]
    fn step_mounts_defaults_to_empty_when_omitted() {
        let step: Step = serde_json::from_value(serde_json::json!({
            "id": "plain",
            "env_ref": "sandbox",
            "argv": ["echo", "ok"],
            "conf": {},
            "io": {
                "stdin": {"type": "null"},
                "stdout": {"type": "null"},
                "stderr": {"type": "null"}
            },
            "collect": []
        }))
        .unwrap();

        assert!(step.mounts.is_empty());
    }
}
