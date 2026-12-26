//! Operation-execution cases shared by every sandbox backend.
//!
//! `worker_mock_sandbox.rs` and `worker_isolate_sandbox.rs` each implement
//! [`Backend`] for their `SandboxManager` and instantiate the whole case list
//! with [`sandbox_suite!`], so a case added here runs against both sandboxes.
//! Only the backend's own concerns differ: how a fresh manager is built and how
//! a step's command names a path mounted into its box. A shell step ([`sh`])
//! declares no process cap, since the shell forks what it runs; a step that
//! execs its program directly keeps the default one-process limit, which
//! isolate enforces.

#![allow(dead_code)]

use broccoli_types::types::{SourceFile, StartFailureFinding, StartFailureSigns, StartProbe};
use common::storage::filesystem::FilesystemBlobStore;
use common::worker::{Executor, Task, TaskResult};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use worker::models::operation::executor::OperationTaskExecutor;
use worker::models::operation::file_cacher::{BlobStoreFileCacher, UnavailableFileCacher};
use worker::models::operation::handler::OperationHandler;
use worker::models::operation::models::{
    Channel, Environment, IOConfig, IOTarget, MountSource, MountSpec, OperationResult,
    OperationTask, OutputSpec, SessionFile, Step, StepCacheConfig, StepKind,
};
use worker::models::operation::sandbox::{
    DirectoryOptions, DirectoryRule, RunOptions, SandboxManager, SandboxStatus, Stop,
};
use worker::models::operation::task_cache::NoopTaskCacheStore;
use worker::models::worker::Worker;
use worker::toolchain_fingerprint::ToolchainFingerprint;

/// A sandbox backend the shared cases run against.
pub trait Backend {
    /// A fresh sandbox manager for one operation.
    fn manager() -> Box<dyn SandboxManager + Send + Sync>;
    /// How a step's command names `path`, mounted at `/<path>` in its box.
    fn mounted(path: &str) -> String;
}

/// Instantiate every shared case as a `#[tokio::test]` for one backend. The
/// `all` attributes are applied to every generated test (e.g. the isolate
/// suite's `#[ignore]` and `#[serial]`). The `cpp_*` cases need a C++17
/// compiler on `PATH`.
#[macro_export]
macro_rules! sandbox_suite {
    (@cases $backend:ty; $attrs:tt; $($case:ident),* $(,)?) => {
        $( $crate::sandbox_suite!(@case $backend; $attrs; $case); )*
    };
    (@case $backend:ty; [$(#[$attr:meta])*]; $case:ident) => {
        #[tokio::test]
        $(#[$attr])*
        async fn $case() {
            sandbox_cases::$case::<$backend>().await;
        }
    };
    ($backend:ty; all: [$(#[$attr:meta]),* $(,)?] $(;)?) => {
        $crate::sandbox_suite!(@cases $backend; [$(#[$attr])*];
            cpp_oi_pipeline_with_io_redirection,
            cpp_compile_error_skips_dependent_step,
            echo_succeeds,
            nonzero_exit_fails_the_step,
            a_toolchain_that_compiles_its_probe_did_start,
            a_toolchain_that_fails_its_probe_too_could_not_start,
            a_compile_whose_output_is_no_failure_to_start_runs_no_probe,
            a_failure_to_start_with_no_probe_is_unconfirmed,
            large_stdout_is_returned_as_capped_preview,
            a_collected_redirect_that_fits_inline_is_not_uploaded,
            a_collected_redirect_too_large_to_inline_is_uploaded,
            a_collected_redirect_holding_nul_travels_inline_byte_for_byte,
            a_collected_redirect_the_inline_text_rewrites_is_uploaded,
            blob_input_fails_when_blob_storage_is_unavailable,
            platform_tool_mount_executes_tool_inside_box,
            platform_tool_mount_without_configured_tools_dir_fails_the_step,
            empty_pipe_name_fails_the_step,
            two_envs_share_a_mapped_directory,
            a_later_operation_never_sees_files_an_earlier_one_left,
            a_many_process_operation_gets_a_box_for_every_environment,
            shared_channel_fifo_between_two_environments,
            a_step_reaches_only_its_own_channels,
            channel_pipe_io_redirect_between_environments,
            a_pipe_naming_no_channel_fails_the_step,
            step_output_mount_exposes_only_that_file_to_dependent_step,
            step_output_mount_without_declared_dependency_fails_the_step,
            a_program_taking_its_files_permissions_still_wrote_them,
            a_program_replacing_its_output_file_wrote_nothing,
            stdin_fifo_consumer_observes_eof_when_writer_closes,
            a_producer_whose_consumer_finished_is_never_blocked_writing,
            the_arbiter_ending_stops_the_steps_still_running,
            the_arbiters_end_reaches_no_step_through_a_channel,
            a_step_ending_before_the_arbiter_keeps_its_ending,
            a_stopped_step_reports_the_cpu_time_it_used,
            a_step_the_stop_reaches_before_it_starts_never_runs,
            a_step_after_the_arbiter_runs_to_its_end,
            a_step_whose_own_pipe_kills_it_had_no_reader_finish,
            a_cached_step_sees_only_the_files_it_declares,
            a_later_file_replaces_a_link_the_cached_step_planted,
            a_cached_step_after_an_uncached_one_in_its_box_is_refused,
            fused_builtin_stream_accepts_matching_output,
            fused_builtin_stream_rejects_mismatched_output,
            fused_solution_env_cannot_read_answer,
        );
    };
}

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

static DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A fresh, not yet created, temp path unique to this process and call.
pub fn unique_temp_dir(prefix: &str) -> PathBuf {
    let counter = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    // Random, so a rerun that reuses the pid never meets an old directory.
    let nonce = rand::random::<u64>();
    std::env::temp_dir().join(format!(
        "broccoli-{prefix}-{}-{counter}-{nonce}",
        std::process::id()
    ))
}

fn set_mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// A fresh tools dir the sandbox user can traverse.
fn tools_dir() -> PathBuf {
    let dir = unique_temp_dir("tools-dir-test");
    std::fs::create_dir_all(&dir).unwrap();
    set_mode(&dir, 0o755);
    dir
}

/// An absolute path to a C++ compiler on PATH. A missing compiler is a
/// misconfigured run, not a skip.
pub fn cpp_compiler() -> String {
    find_cpp_compiler().expect("no C++ compiler found on PATH")
}

fn find_cpp_compiler() -> Option<String> {
    ["c++", "clang++", "g++"].into_iter().find_map(|compiler| {
        let output = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(format!("command -v {compiler}"))
            .output()
            .ok()?;
        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        (output.status.success() && !path.is_empty()).then_some(path)
    })
}

/// Copy `broccoli-compare`, built for this test run
/// ([`common::test_util::platform_tools_build_dir`]), into a fresh tools dir
/// for a PlatformTool mount.
fn broccoli_compare_tools_dir() -> PathBuf {
    let src = common::test_util::platform_tools_build_dir().join("broccoli-compare");
    let dir = tools_dir();
    let dst = dir.join("broccoli-compare");
    std::fs::copy(&src, &dst).unwrap();
    set_mode(&dst, 0o755);
    dir
}

fn env(id: &str) -> Environment {
    Environment {
        id: id.to_string(),
        files_in: vec![],
    }
}

/// A generic `/bin/sh -c <command>` step in `env_ref`. The shell forks every
/// external command it runs (dash execs none, not even the last), so its
/// process need is the shell plus whatever the command starts: the step
/// declares no cap (0) rather than the default one process, which would refuse
/// the first fork.
fn sh(id: &str, env_ref: &str, command: &str) -> Step {
    let mut conf = RunOptions::default();
    conf.resource_limits.process_limit = Some(0);
    Step {
        id: id.to_string(),
        kind: StepKind::Generic,
        env_ref: env_ref.to_string(),
        argv: vec!["/bin/sh".to_string(), "-c".to_string(), command.to_string()],
        conf,
        io: IOConfig::default(),
        collect: vec![],
        depends_on: vec![],
        cache: None,
        mounts: vec![],
        start_failure: None,
    }
}

fn operation(
    environments: Vec<Environment>,
    tasks: Vec<Step>,
    channels: Vec<Channel>,
) -> OperationTask {
    OperationTask {
        environments,
        tasks,
        channels,
        target_worker_id: None,
        evaluate_batch_id: None,
        test_case_id: None,
        arbiter: None,
    }
}

/// A single `/bin/sh -c <command>` step in a single environment.
fn single_step(command: &str) -> OperationTask {
    operation(
        vec![env("env-1")],
        vec![sh("step-1", "env-1", command)],
        vec![],
    )
}

fn channel(name: &str) -> Channel {
    Channel {
        name: name.to_string(),
        ..Channel::default()
    }
}

fn pipe(name: &str) -> IOTarget {
    IOTarget::Pipe {
        name: name.to_string(),
    }
}

fn file(path: &str) -> IOTarget {
    IOTarget::File {
        path: path.to_string(),
    }
}

fn platform_tool(name: &str) -> MountSpec {
    MountSpec {
        inside_path: format!("/tools/{name}"),
        source: MountSource::PlatformTool {
            name: name.to_string(),
        },
    }
}

/// Run `operation` through a worker's operation executor.
async fn run_task<B: Backend>(
    task_id: &str,
    operation: OperationTask,
) -> (TaskResult, OperationResult) {
    let (metrics, _registry) = common::observability::init_metrics("broccoli-worker-test");
    let executor: Arc<dyn Executor> = Arc::new(OperationTaskExecutor::new_with_sandbox_manager(
        B::manager(),
        metrics,
    ));
    let worker = Worker::new([("operation".to_string(), executor)]);
    let task = Task {
        id: task_id.to_string(),
        task_type: "operation".to_string(),
        executor_name: "operation".to_string(),
        payload: serde_json::to_value(operation).unwrap(),
        reply_to: "test-server".into(),
        operation_batch_id: None,
        trace_context: None,
        judgement: None,
    };

    let result = worker.execute_task(task).await.unwrap();
    let operation_result: OperationResult = serde_json::from_value(result.output.clone())
        .unwrap_or_else(|e| {
            panic!(
                "Failed to deserialize OperationResult: {e}\nraw output: {}",
                result.output
            )
        });
    (result, operation_result)
}

/// An operation handler on the backend with no blob storage, optionally with a
/// platform tools dir.
fn handler<B: Backend>(tools_dir: Option<PathBuf>) -> OperationHandler {
    let (metrics, _registry) = common::observability::init_metrics("broccoli-worker-test");
    OperationHandler::new(
        B::manager(),
        Box::new(UnavailableFileCacher::new("no blobs needed")),
        Box::new(NoopTaskCacheStore),
        ToolchainFingerprint::Known(String::new()),
        metrics,
    )
    .with_tools_dir(tools_dir)
}

// ---------------------------------------------------------------------------
// Single-step basics
// ---------------------------------------------------------------------------

pub async fn echo_succeeds<B: Backend>() {
    let (result, operation_result) =
        run_task::<B>("task-success", single_step("echo sandbox-ok")).await;
    assert!(result.success, "task failed: {:?}", operation_result);
    assert!(
        operation_result.success,
        "operation failed: {:?}",
        operation_result
    );

    let step_result = operation_result.task_results.get("step-1").unwrap();
    assert!(step_result.success);
    assert_eq!(step_result.sandbox_result.exit_code, Some(0));
    assert!(step_result.sandbox_result.stdout.contains("sandbox-ok"));
}

pub async fn nonzero_exit_fails_the_step<B: Backend>() {
    let (result, operation_result) = run_task::<B>("task-failure", single_step("exit 17")).await;
    assert!(!result.success);
    assert!(!operation_result.success);

    let step_result = operation_result.task_results.get("step-1").unwrap();
    assert!(!step_result.success);
    assert_eq!(step_result.sandbox_result.exit_code, Some(17));
}

// ---------------------------------------------------------------------------
// A compile's toolchain failing to start
// ---------------------------------------------------------------------------

/// The line the fake toolchain prints when it cannot start.
const FAKE_SIGN: &str = "faketool: fatal error: cannot fork: Resource temporarily unavailable";

/// A compile with a fake toolchain that prints `stderr` and exits 1, whose
/// signs read [`FAKE_SIGN`] as its failure to start and confirm it with
/// `probe`, a shell command over the probe's one file.
fn fake_compile(stderr: &str, probe: Option<&str>) -> OperationTask {
    let mut step = sh(
        "compile",
        "env-1",
        &format!("printf '%s\\n' '{stderr}' >&2; exit 1"),
    );
    step.kind = StepKind::Compile;
    // A compile's diagnostics go to a file, as every evaluator's compile
    // step sends them: isolate adds its own status line to a program's
    // standard error it captures itself.
    step.io.stderr = file("compile.err");
    step.start_failure = Some(StartFailureSigns {
        signs: vec![FAKE_SIGN.to_string()],
        probe: probe.map(|command| StartProbe {
            files: vec![SourceFile {
                filename: "start_probe.fake".to_string(),
                content: "trivial\n".to_string(),
            }],
            command: vec!["/bin/sh".to_string(), "-c".to_string(), command.to_string()],
        }),
        ..Default::default()
    });
    operation(vec![env("env-1")], vec![step], vec![])
}

async fn start_failure_found<B: Backend>(operation: OperationTask) -> Option<StartFailureFinding> {
    let (_result, operation_result) = run_task::<B>("task-start-failure", operation).await;
    let compile = operation_result.task_results.get("compile").unwrap();
    assert!(!compile.success);
    assert_eq!(compile.sandbox_result.exit_code, Some(1));
    assert!(
        !compile.sandbox_result.stderr.trim().is_empty(),
        "{:?}",
        compile.sandbox_result
    );
    compile.sandbox_result.start_failure.clone()
}

/// The probe, written into the box and compiled with the same toolchain,
/// compiles: the toolchain starts, so the failure depends on the source.
pub async fn a_toolchain_that_compiles_its_probe_did_start<B: Backend>() {
    let found = start_failure_found::<B>(fake_compile(
        FAKE_SIGN,
        Some("test \"$(cat start_probe.fake)\" = trivial"),
    ))
    .await;
    assert_eq!(found, Some(StartFailureFinding::ProbeCompiled));
}

/// The probe fails the same way: the toolchain cannot start on this host.
pub async fn a_toolchain_that_fails_its_probe_too_could_not_start<B: Backend>() {
    let found = start_failure_found::<B>(fake_compile(
        FAKE_SIGN,
        Some(&format!("echo '{FAKE_SIGN}' >&2; exit 1")),
    ))
    .await;
    assert_eq!(found, Some(StartFailureFinding::ProbeFailed));
}

/// Output that does not read as a failure to start is the compiler's word on
/// the source, and no probe runs: one would fail here.
pub async fn a_compile_whose_output_is_no_failure_to_start_runs_no_probe<B: Backend>() {
    let found = start_failure_found::<B>(fake_compile(
        "main.fake:1:1: error: expected an expression",
        Some("exit 1"),
    ))
    .await;
    assert_eq!(found, None);
}

/// Signs with no probe leave the failure unconfirmed.
pub async fn a_failure_to_start_with_no_probe_is_unconfirmed<B: Backend>() {
    let found = start_failure_found::<B>(fake_compile(FAKE_SIGN, None)).await;
    assert_eq!(found, Some(StartFailureFinding::NoProbe));
}

pub async fn large_stdout_is_returned_as_capped_preview<B: Backend>() {
    let command = "awk 'BEGIN { for (i = 0; i < 70000; i++) printf \"a\" }'";
    let (_result, operation_result) =
        run_task::<B>("task-large-stdout", single_step(command)).await;

    let step_result = operation_result.task_results.get("step-1").unwrap();
    assert!(step_result.success);
    assert!(step_result.sandbox_result.stdout.len() < 70_000);
    assert!(
        step_result
            .sandbox_result
            .stdout
            .contains("... (truncated)")
    );
}

/// Run `operation` on a handler whose blob store is a fresh local directory.
async fn run_with_blob_store<B: Backend>(operation: OperationTask) -> OperationResult {
    let dir = unique_temp_dir("collect-blobs");
    let store = Arc::new(
        FilesystemBlobStore::new(dir.join("blobs"), 10 * 1024 * 1024)
            .await
            .unwrap(),
    );
    let file_cacher = BlobStoreFileCacher::new(store, dir.join("cache"), 10 * 1024 * 1024, None)
        .await
        .unwrap();
    let (metrics, _registry) = common::observability::init_metrics("broccoli-worker-test");
    let result = OperationHandler::new(
        B::manager(),
        Box::new(file_cacher),
        Box::new(NoopTaskCacheStore),
        ToolchainFingerprint::Known(String::new()),
        metrics,
    )
    .execute(&operation)
    .await
    .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// A step writing `command`'s stderr to `stderr.txt` and collecting it.
fn collected_stderr(command: &str) -> OperationTask {
    let mut step = sh("step-1", "env-1", command);
    step.io.stderr = file("stderr.txt");
    step.collect = vec![OutputSpec::file("stderr.txt")];
    operation(vec![env("env-1")], vec![step], vec![])
}

pub async fn a_collected_redirect_that_fits_inline_is_not_uploaded<B: Backend>() {
    let result = run_with_blob_store::<B>(collected_stderr("printf 'small diagnostics' >&2")).await;

    let step = &result.task_results["step-1"];
    assert!(step.success, "{step:?}");
    assert_eq!(step.sandbox_result.stderr, "small diagnostics");
    assert!(step.collected_outputs.is_empty(), "{step:?}");
}

pub async fn a_collected_redirect_too_large_to_inline_is_uploaded<B: Backend>() {
    let command = "awk 'BEGIN { for (i = 0; i < 70000; i++) printf \"e\" > \"/dev/stderr\" }'";
    let result = run_with_blob_store::<B>(collected_stderr(command)).await;

    let step = &result.task_results["step-1"];
    assert!(step.success, "{step:?}");
    assert!(step.sandbox_result.stderr.ends_with("... (truncated)"));
    assert!(
        step.collected_outputs.contains_key("stderr.txt"),
        "{step:?}"
    );
}

pub async fn a_collected_redirect_holding_nul_travels_inline_byte_for_byte<B: Backend>() {
    // Program output keeps NUL; the database handle owns replacing it.
    let result = run_with_blob_store::<B>(collected_stderr("printf 'a\\000b' >&2")).await;

    let step = &result.task_results["step-1"];
    assert!(step.success, "{step:?}");
    assert_eq!(step.sandbox_result.stderr, "a\0b");
    assert!(step.collected_outputs.is_empty(), "{step:?}");
}

pub async fn a_collected_redirect_the_inline_text_rewrites_is_uploaded<B: Backend>() {
    // The inline text is UTF-8: an invalid byte becomes U+FFFD there, so it
    // does not hold this file's bytes.
    let result = run_with_blob_store::<B>(collected_stderr("printf 'a\\377b' >&2")).await;

    let step = &result.task_results["step-1"];
    assert!(step.success, "{step:?}");
    assert_eq!(step.sandbox_result.stderr, "a\u{FFFD}b");
    assert!(
        step.collected_outputs.contains_key("stderr.txt"),
        "{step:?}"
    );
}

pub async fn blob_input_fails_when_blob_storage_is_unavailable<B: Backend>() {
    let (metrics, _registry) = common::observability::init_metrics("broccoli-worker-test");
    let handler = OperationHandler::new(
        B::manager(),
        Box::new(UnavailableFileCacher::new("test storage unavailable")),
        Box::new(NoopTaskCacheStore),
        ToolchainFingerprint::Known(String::new()),
        metrics,
    );

    let mut operation = single_step("cat input.txt");
    operation.environments[0].files_in.push((
        "input.txt".to_string(),
        SessionFile::Blob {
            hash: "a".repeat(64),
        },
    ));

    let err = handler
        .execute(&operation)
        .await
        .expect_err("blob-backed operation input must fail when storage is unavailable");
    assert!(format!("{err:?}").contains("blob storage is unavailable"));
}

pub async fn empty_pipe_name_fails_the_step<B: Backend>() {
    let mut step = sh("pipe-invalid", "env-1", "echo hi");
    step.io.stdout = pipe("");
    let operation = operation(vec![env("env-1")], vec![step], vec![]);

    let (result, operation_result) = run_task::<B>("task-pipe-invalid", operation).await;
    assert!(!result.success);
    assert!(!operation_result.success);

    let invalid_result = operation_result.task_results.get("pipe-invalid").unwrap();
    assert!(!invalid_result.success);
    assert_eq!(invalid_result.sandbox_result.status, "UNKNOWN");
    assert_eq!(invalid_result.sandbox_result.exit_code, None);
}

// ---------------------------------------------------------------------------
// Platform tool mounts (MountSource::PlatformTool resolves to a read-only
// mount of a worker-configured tool, which the step can then execute)
// ---------------------------------------------------------------------------

pub async fn platform_tool_mount_executes_tool_inside_box<B: Backend>() {
    // A worker-local tools directory holding one executable tool.
    let tools_dir = tools_dir();
    let tool_path = tools_dir.join("mytool");
    std::fs::write(&tool_path, "#!/bin/sh\necho tool-ran\n").unwrap();
    set_mode(&tool_path, 0o755);
    let handler = handler::<B>(Some(tools_dir.clone()));

    // The step execs the tool directly via its in-box mount path; the worker
    // resolves the PlatformTool name to <tools_dir>/mytool and mounts it
    // read-only.
    let mut operation = single_step("");
    operation.tasks[0].argv = vec![B::mounted("tools/mytool")];
    operation.tasks[0].mounts = vec![platform_tool("mytool")];

    let result = handler.execute(&operation).await.unwrap();
    let step = result.task_results.get("step-1").unwrap();
    assert!(step.success, "tool step failed: {:?}", step.sandbox_result);
    assert!(
        step.sandbox_result.stdout.contains("tool-ran"),
        "tool did not run; stdout: {:?}",
        step.sandbox_result.stdout
    );

    let _ = std::fs::remove_dir_all(&tools_dir);
}

pub async fn platform_tool_mount_without_configured_tools_dir_fails_the_step<B: Backend>() {
    // No tools dir: a PlatformTool mount cannot be resolved.
    let handler = handler::<B>(None);

    let mut operation = single_step("true");
    operation.tasks[0].mounts = vec![platform_tool("mytool")];

    let result = handler.execute(&operation).await.unwrap();
    let step = result.task_results.get("step-1").unwrap();
    assert!(
        !step.success,
        "step must fail when a platform tool is requested but no tools dir is configured"
    );
}

// ---------------------------------------------------------------------------
// Compile-and-run pipelines (opt-in: need a C++ compiler on the host, and
// every step forks)
// ---------------------------------------------------------------------------

pub async fn cpp_oi_pipeline_with_io_redirection<B: Backend>() {
    let compiler = cpp_compiler();

    let setup_script = r#"
cat > main.cpp <<'CPP'
#include <iostream>
using namespace std;

int main() {
    ios::sync_with_stdio(false);
    cin.tie(nullptr);

    long long a, b;
    if (!(cin >> a >> b)) {
        cerr << "bad-input" << endl;
        return 2;
    }

    cout << (a + b) << "\n";
    cerr << "judge-log" << endl;
    return 0;
}
CPP
printf '2 40\n' > input.txt
"#;

    // The contestant program execs directly, on the default one-process limit.
    let mut run = sh("run", "env-1", "");
    run.argv = vec!["./main".to_string()];
    run.conf = RunOptions::default();
    run.io = IOConfig {
        stdin: file("input.txt"),
        stdout: file("output.txt"),
        stderr: file("error.txt"),
    };
    run.depends_on = vec!["compile".to_string()];

    let mut compile = sh(
        "compile",
        "env-1",
        &format!("{compiler} -std=c++17 -O2 main.cpp -o main"),
    );
    compile.depends_on = vec!["prepare".to_string()];

    let mut verify = sh(
        "verify",
        "env-1",
        "test -x main; echo executable:$?; test -f output.txt; echo output_file:$?; \
         test -f error.txt; echo error_file:$?; grep -qx '42' output.txt; \
         echo output_content:$?; exit 0",
    );
    verify.depends_on = vec!["run".to_string()];

    let operation = operation(
        vec![env("env-1")],
        [sh("prepare", "env-1", setup_script), compile, run, verify]
            .into_iter()
            .collect(),
        vec![],
    );

    let (result, operation_result) = run_task::<B>("task-cpp-oi", operation).await;

    assert!(
        result.success,
        "task result failed: {:#?}",
        operation_result
    );
    assert!(
        operation_result.success,
        "operation failed: {:#?}",
        operation_result
    );

    for step_id in ["prepare", "compile", "run", "verify"] {
        let step_result = operation_result.task_results.get(step_id).unwrap();
        assert!(step_result.success, "step {step_id} should succeed");
    }

    let run_result = operation_result.task_results.get("run").unwrap();
    assert_eq!(run_result.sandbox_result.exit_code, Some(0));

    let verify_stdout = &operation_result
        .task_results
        .get("verify")
        .unwrap()
        .sandbox_result
        .stdout;
    assert!(verify_stdout.contains("executable:0"));
    assert!(verify_stdout.contains("output_file:0"));
    assert!(verify_stdout.contains("error_file:0"));
    assert!(verify_stdout.contains("output_content:0"));
}

pub async fn cpp_compile_error_skips_dependent_step<B: Backend>() {
    let compiler = cpp_compiler();

    let bad_cpp_script = r#"
cat > bad.cpp <<'CPP'
#include <iostream>
int main() {
    std::cout << "missing semicolon" << std::endl
    return 0;
}
CPP
"#;

    let mut compile = sh(
        "compile-bad",
        "env-1",
        &format!("{compiler} -std=c++17 bad.cpp -o bad"),
    );
    compile.depends_on = vec!["prepare-bad".to_string()];
    let mut skipped = sh("run-should-skip", "env-1", "echo should-not-run");
    skipped.depends_on = vec!["compile-bad".to_string()];

    let operation = operation(
        vec![env("env-1")],
        [sh("prepare-bad", "env-1", bad_cpp_script), compile, skipped]
            .into_iter()
            .collect(),
        vec![],
    );

    let (result, operation_result) = run_task::<B>("task-cpp-compile-error", operation).await;

    assert!(!result.success);
    assert!(!operation_result.success);

    let compile_result = operation_result.task_results.get("compile-bad").unwrap();
    assert!(!compile_result.success);
    assert_ne!(compile_result.sandbox_result.exit_code, Some(0));

    let skipped_result = operation_result
        .task_results
        .get("run-should-skip")
        .unwrap();
    assert!(!skipped_result.success);
    assert_eq!(skipped_result.sandbox_result.exit_code, None);
    assert_eq!(skipped_result.sandbox_result.status, "UNKNOWN");
}

// ---------------------------------------------------------------------------
// Cross-environment sharing: mapped directories and channel FIFOs
// ---------------------------------------------------------------------------

pub async fn two_envs_share_a_mapped_directory<B: Backend>() {
    let shared_dir = unique_temp_dir("shared-dir-test");
    std::fs::create_dir_all(&shared_dir).unwrap();
    set_mode(&shared_dir, 0o777);

    let shared_rule = DirectoryRule {
        inside_path: PathBuf::from("/shared"),
        outside_path: Some(shared_dir.clone()),
        options: DirectoryOptions {
            read_write: true,
            ..Default::default()
        },
    };
    let msg = B::mounted("shared/msg.txt");

    let mut producer = sh(
        "producer",
        "env-a",
        &format!("printf 'hello-from-env-a' > {msg}"),
    );
    producer.conf.directory_rules = vec![shared_rule.clone()];
    let mut consumer = sh(
        "consumer",
        "env-b",
        &format!("test -f {msg} && grep -qx 'hello-from-env-a' {msg}"),
    );
    consumer.conf.directory_rules = vec![shared_rule];
    consumer.depends_on = vec!["producer".to_string()];

    let operation = operation(
        vec![env("env-a"), env("env-b")],
        // `test && grep` forks grep before the shell exits.
        vec![producer, consumer],
        vec![],
    );

    let (result, operation_result) = run_task::<B>("task-shared-dir-two-env", operation).await;

    assert!(result.success, "task failed: {:?}", operation_result);
    assert!(operation_result.success);

    let producer = operation_result.task_results.get("producer").unwrap();
    assert!(producer.success);
    assert_eq!(producer.sandbox_result.exit_code, Some(0));

    let consumer = operation_result.task_results.get("consumer").unwrap();
    assert!(consumer.success);
    assert_eq!(consumer.sandbox_result.exit_code, Some(0));

    let _ = std::fs::remove_dir_all(&shared_dir);
}

/// A communication problem runs one box per contestant process (up to 64),
/// plus the manager and its compile box, so one operation can need far more
/// boxes than a batch problem. Every environment must get its own box, and
/// nothing may hand two of them the same box id: `isolate --init` on a box in
/// use re-initialises it under the running program.
pub async fn a_many_process_operation_gets_a_box_for_every_environment<B: Backend>() {
    const ENVIRONMENTS: usize = 66;
    let ids: Vec<String> = (0..ENVIRONMENTS).map(|i| format!("env-{i}")).collect();
    let result = handler::<B>(None)
        .execute(&operation(
            ids.iter().map(|id| env(id)).collect(),
            ids.iter()
                // Each box writes its own name, then reads it back: a box
                // re-initialised under a running step loses the file.
                .map(|id| sh(id, id, &format!("echo {id} > mine; grep -qx {id} mine")))
                .collect(),
            vec![],
        ))
        .await
        .unwrap();

    assert!(result.success, "{result:?}");
    assert_eq!(result.task_results.len(), ENVIRONMENTS);
}

/// The default run options hold a step to one process: a program the step
/// execs runs, and a fork is refused. Only isolate enforces the limit, so only
/// its suite runs this case.
pub async fn the_default_limit_holds_a_step_to_one_process<B: Backend>() {
    let direct = |id: &str, argv: &[&str]| {
        let mut step = sh(id, id, "");
        step.argv = argv.iter().map(|a| a.to_string()).collect();
        step.conf = RunOptions::default();
        step
    };
    let result = handler::<B>(None)
        .execute(&operation(
            vec![env("execs"), env("forks")],
            vec![
                direct("execs", &["/bin/echo", "one-process"]),
                // Any shell forks a command that is not its last.
                direct("forks", &["/bin/sh", "-c", "/bin/true; /bin/true"]),
            ],
            vec![],
        ))
        .await
        .unwrap();

    let execs = &result.task_results["execs"];
    assert!(execs.success, "{execs:?}");
    assert!(execs.sandbox_result.stdout.contains("one-process"));
    let forks = &result.task_results["forks"];
    assert!(
        !forks.success,
        "a fork ran under the one-process limit: {forks:?}"
    );
}

/// `/dev/shm` belongs to the box: neither another box of the operation nor a
/// later operation sees what a program wrote there. isolate-only, since the
/// mock runs its steps on the host's own `/dev`.
pub async fn shared_memory_never_leaves_the_box<B: Backend>() {
    let handler = handler::<B>(None);
    let path = format!("/dev/shm/broccoli-leftover-{}", rand::random::<u64>());
    let mut other_box = sh("checker", "checker", &format!("test ! -e {path}"));
    other_box.depends_on = vec!["solution".into()];
    let first = handler
        .execute(&operation(
            vec![env("solution"), env("checker")],
            vec![
                sh(
                    "solution",
                    "solution",
                    &format!("echo answer > {path} && grep -qx answer {path}"),
                ),
                other_box,
            ],
            vec![],
        ))
        .await
        .unwrap();
    assert!(first.success, "{first:?}");
    let second = handler
        .execute(&single_step(&format!("test ! -e {path}")))
        .await
        .unwrap();
    assert!(second.success, "{second:?}");
}

pub async fn a_later_operation_never_sees_files_an_earlier_one_left<B: Backend>() {
    // One handler, so the second operation gets the box ids the first freed.
    let handler = handler::<B>(None);
    let two_boxes = |command: &str| {
        operation(
            vec![env("solution"), env("checker")],
            vec![
                sh("solution", "solution", command),
                sh("checker", "checker", command),
            ],
            vec![],
        )
    };

    let first = handler
        .execute(&two_boxes("echo answer > leftover"))
        .await
        .unwrap();
    assert!(first.success, "{first:?}");
    let second = handler
        .execute(&two_boxes("test ! -e leftover"))
        .await
        .unwrap();
    assert!(second.success, "a box kept a file: {second:?}");
}

pub async fn shared_channel_fifo_between_two_environments<B: Backend>() {
    let fifo = B::mounted("channels/pipe1");
    let operation = operation(
        vec![env("writer-env"), env("reader-env")],
        vec![
            sh(
                "writer",
                "writer-env",
                &format!("printf 'hello-via-fifo' > {fifo}"),
            ),
            sh("reader", "reader-env", &format!("cat {fifo}")),
        ]
        .into_iter()
        .collect(),
        vec![Channel {
            name: "pipe1".to_string(),
            producer_step: Some("writer".to_string()),
            consumer_step: Some("reader".to_string()),
        }],
    );

    let (result, operation_result) = run_task::<B>("task-shared-channel", operation).await;

    assert!(result.success, "task failed: {:?}", operation_result);
    assert!(operation_result.success);

    let writer = operation_result.task_results.get("writer").unwrap();
    assert!(writer.success, "writer should succeed");

    let reader = operation_result.task_results.get("reader").unwrap();
    assert!(reader.success, "reader should succeed");
    assert!(
        reader.sandbox_result.stdout.contains("hello-via-fifo"),
        "reader should receive data written via channel FIFO, got: '{}'",
        reader.sandbox_result.stdout
    );
}

/// Two players each talk to a manager over a channel of their own: a player
/// sees neither the other's FIFO nor a step without a channel any, and the
/// manager reads what each wrote.
pub async fn a_step_reaches_only_its_own_channels<B: Backend>() {
    let channels = B::mounted("channels");
    let player = |id: &str, own: &str, other: &str| {
        sh(
            id,
            id,
            &format!("test ! -e {channels}/{other} && echo {id} > {channels}/{own}"),
        )
    };
    let mut manager = sh(
        "manager",
        "manager",
        &format!("cat {channels}/from-p0 {channels}/from-p1"),
    );
    manager.conf.resource_limits.wall_time_limit = Some(20.0);
    let declared = |player: &str| Channel {
        name: format!("from-{player}"),
        producer_step: Some(player.to_string()),
        consumer_step: Some("manager".to_string()),
    };
    let op = operation(
        ["p0", "p1", "manager", "bystander"].map(env).into(),
        vec![
            player("p0", "from-p0", "from-p1"),
            player("p1", "from-p1", "from-p0"),
            manager,
            sh("bystander", "bystander", &format!("test ! -e {channels}")),
        ],
        vec![declared("p0"), declared("p1")],
    );

    let (_result, result) = run_task::<B>("task-own-channels", op).await;

    assert!(result.success, "{result:?}");
    assert_eq!(
        result.task_results["manager"].sandbox_result.stdout.trim(),
        "p0\np1"
    );
}

/// A program can leave nothing in its channels directory, nor put anything in
/// place of its FIFO, so neither end can plant a file for the other box or a
/// link for the worker to follow. isolate-only: the mock's steps run as the
/// worker's own user.
pub async fn a_channels_directory_is_not_the_programs_to_change<B: Backend>() {
    let mut player = sh(
        "player",
        "player",
        "echo leak > /channels/for-the-other && exit 3; \
         rm -f /channels/to-reader && exit 4; \
         ln -sf /etc/passwd /channels/to-reader && exit 5; \
         echo hello > /channels/to-reader",
    );
    player.io.stderr = file("stderr.txt");
    let mut reader = sh("reader", "reader", "cat /channels/to-reader; ls /channels");
    reader.conf.resource_limits.wall_time_limit = Some(20.0);
    let op = operation(
        vec![env("player"), env("reader")],
        vec![player, reader],
        vec![Channel {
            name: "to-reader".to_string(),
            producer_step: Some("player".to_string()),
            consumer_step: Some("reader".to_string()),
        }],
    );

    let (_result, result) = run_task::<B>("task-channels-read-only", op).await;

    assert!(result.success, "{result:?}");
    assert_eq!(
        result.task_results["reader"].sandbox_result.stdout.trim(),
        "hello\nto-reader"
    );
}

pub async fn channel_pipe_io_redirect_between_environments<B: Backend>() {
    let mut producer = sh("producer", "producer-env", "echo channel-data-42");
    producer.io.stdout = pipe("data_pipe");
    let mut consumer = sh("consumer", "consumer-env", "head -n1");
    consumer.io.stdin = pipe("data_pipe");

    let operation = operation(
        vec![env("producer-env"), env("consumer-env")],
        vec![producer, consumer],
        vec![channel("data_pipe")],
    );

    let (result, operation_result) = run_task::<B>("task-channel-io-redirect", operation).await;

    assert!(result.success, "task failed: {:?}", operation_result);
    assert!(operation_result.success);

    let consumer = operation_result.task_results.get("consumer").unwrap();
    assert!(consumer.success, "consumer should succeed");
    assert!(
        consumer.sandbox_result.stdout.contains("channel-data-42"),
        "consumer should receive data via channel IO redirect, got: '{}'",
        consumer.sandbox_result.stdout
    );
}

/// A pipe is a declared channel. A pipe naming none fails its step before
/// anything runs: a FIFO inside a box cannot join two steps, since isolate runs
/// one step per box at a time and unlinks the box's special files before each.
pub async fn a_pipe_naming_no_channel_fails_the_step<B: Backend>() {
    let mut writer = sh("writer", "env-1", "echo local-pipe-data");
    writer.io.stdout = pipe("local_pipe");
    let mut reader = sh("reader", "env-1", "head -n1");
    reader.io.stdin = pipe("local_pipe");

    let operation = operation(
        vec![env("env-1")],
        vec![writer, reader],
        vec![channel("some_other_channel")],
    );

    let (result, operation_result) = run_task::<B>("task-pipe-no-channel", operation).await;

    assert!(!result.success);
    for id in ["writer", "reader"] {
        let step = &operation_result.task_results[id];
        assert!(!step.success, "{id}: {step:?}");
        assert_eq!(step.sandbox_result.exit_code, None, "{id} ran: {step:?}");
    }
}

// A streamed checker (broccoli-compare, testlib) reads the solution output on
// stdin and drains it to EOF. EOF on a FIFO requires every write end to close,
// so the consumer's OWN stdin fd must be read-only - a read+write stdin keeps a
// writer open and the consumer hangs forever. (`head -n1` consumers elsewhere
// exit early and never exercise EOF, so they don't catch this.)
pub async fn stdin_fifo_consumer_observes_eof_when_writer_closes<B: Backend>() {
    // Fail fast (kill -> success=false) instead of hanging the suite forever if
    // the consumer never sees EOF.
    let guard = |mut step: Step| {
        step.conf.resource_limits.wall_time_limit = Some(15.0);
        step
    };
    let mut producer = sh("producer", "producer-env", "printf 'streamed-to-eof\\n'");
    producer.io.stdout = pipe("s");
    // `cat` reads stdin to EOF: it only terminates once the writer closes AND
    // the consumer holds no write end of its own.
    let mut consumer = sh("consumer", "consumer-env", "cat");
    consumer.io.stdin = pipe("s");
    consumer.io.stdout = file("got.txt");

    let operation = operation(
        vec![env("producer-env"), env("consumer-env")],
        vec![guard(producer), guard(consumer)],
        vec![channel("s")],
    );

    let (_result, operation_result) = run_task::<B>("task-stdin-fifo-eof", operation).await;

    let consumer = operation_result.task_results.get("consumer").unwrap();
    assert!(
        consumer.success,
        "an EOF-draining stdin consumer must terminate at EOF, not hang: {:?}",
        consumer.sandbox_result
    );
    assert!(
        consumer.sandbox_result.stdout.contains("streamed-to-eof"),
        "consumer should have read the streamed bytes; got: {:?}",
        consumer.sandbox_result.stdout
    );
}

// A consumer that stops reading early (a manager that has its verdict, a
// checker that found a mismatch) leaves its producer writing to a channel
// nobody reads. As on any pipe whose reader has gone, the producer's writes
// fail (EPIPE, SIGPIPE by default) instead of blocking on a full pipe until its
// wall time.
pub async fn a_producer_whose_consumer_finished_is_never_blocked_writing<B: Backend>() {
    let guard = |mut step: Step| {
        step.conf.resource_limits.wall_time_limit = Some(20.0);
        step
    };
    // A producer that writes without end ends only by its reader's end,
    // however much a pipe holds on this host.
    let mut producer = sh(
        "producer",
        "producer-env",
        "cat /dev/zero; echo \"cat $?\" >&2",
    );
    producer.io.stdout = pipe("big");
    let mut consumer = sh("consumer", "consumer-env", "head -c 10 > /dev/null");
    consumer.io.stdin = pipe("big");

    let operation = operation(
        vec![env("producer-env"), env("consumer-env")],
        vec![guard(producer), guard(consumer)],
        vec![channel("big")],
    );

    let (_result, operation_result) = run_task::<B>("task-cut-producer", operation).await;

    let consumer = operation_result.task_results.get("consumer").unwrap();
    assert!(
        consumer.success,
        "the consumer reads its ten bytes: {consumer:?}"
    );
    let producer = &operation_result
        .task_results
        .get("producer")
        .unwrap()
        .sandbox_result;
    assert_ne!(
        producer.sandbox_status,
        SandboxStatus::TimedOut,
        "the producer is not left blocked: {producer:?}"
    );
    // `cat` dies of SIGPIPE (exit status 128 + 13) writing to the gone reader.
    assert!(producer.stderr.contains("cat 141"), "{producer:?}");
    assert!(producer.reader_finished, "{producer:?}");
}

// An operation's arbiter decides it: once the arbiter ends, a step still
// running beside it is stopped at once, instead of holding the worker until
// its wall time.
pub async fn the_arbiter_ending_stops_the_steps_still_running<B: Backend>() {
    let guard = |mut step: Step| {
        step.conf.resource_limits.wall_time_limit = Some(60.0);
        step
    };
    let mut op = operation(
        vec![env("judge-env"), env("player-env")],
        vec![
            guard(sh("judge", "judge-env", "exit 0")),
            guard(sh("player", "player-env", "sleep 100")),
        ],
        vec![],
    );
    op.arbiter = Some("judge".to_string());

    let (_result, operation_result) = run_task::<B>("task-arbiter", op).await;

    let judge = &operation_result.task_results["judge"].sandbox_result;
    let player = &operation_result.task_results["player"].sandbox_result;
    assert!(!judge.stopped, "the arbiter runs to its end: {judge:?}");
    assert!(
        player.stopped,
        "the step it outlived is stopped: {player:?}"
    );
    assert_ne!(player.sandbox_status, SandboxStatus::TimedOut, "{player:?}");
}

// The arbiter's end never reaches a step it stops through a channel: a step
// still reading the arbiter's channel reads no end of input and a step still
// writing the arbiter's channel gets no EPIPE, so neither acts on the
// arbiter's exit before its stop lands.
pub async fn the_arbiters_end_reaches_no_step_through_a_channel<B: Backend>() {
    let guard = |mut step: Step| {
        step.conf.resource_limits.wall_time_limit = Some(60.0);
        step
    };
    let mut judge = sh("judge", "judge-env", "head -c 1 > /dev/null; exit 0");
    judge.io.stdout = pipe("to-reader");
    judge.io.stdin = pipe("from-writer");
    let mut writer = sh("writer", "writer-env", "while :; do echo a; done");
    writer.io.stdout = pipe("from-writer");
    let mut reader = sh("reader", "reader-env", "cat > /dev/null; exit 3");
    reader.io.stdin = pipe("to-reader");
    let mut op = operation(
        vec![env("judge-env"), env("writer-env"), env("reader-env")],
        vec![guard(judge), guard(writer), guard(reader)],
        vec![channel("to-reader"), channel("from-writer")],
    );
    op.arbiter = Some("judge".to_string());

    let (_result, operation_result) = run_task::<B>("task-arbiter-channels", op).await;

    let writer = &operation_result.task_results["writer"].sandbox_result;
    let reader = &operation_result.task_results["reader"].sandbox_result;
    assert!(
        writer.stopped,
        "the writer is stopped, not piped: {writer:?}"
    );
    assert!(!writer.reader_finished, "{writer:?}");
    assert!(
        reader.stopped,
        "the reader is stopped, not ended: {reader:?}"
    );
    assert_ne!(reader.exit_code, Some(3), "{reader:?}");
}

// A step that ends on its own just before the arbiter does keeps its own
// ending: its end reaches the arbiter, and the arbiter's end stops nothing.
pub async fn a_step_ending_before_the_arbiter_keeps_its_ending<B: Backend>() {
    let guard = |mut step: Step| {
        step.conf.resource_limits.wall_time_limit = Some(60.0);
        step
    };
    let mut judge = sh("judge", "judge-env", "cat > /dev/null; exit 0");
    judge.io.stdin = pipe("from-player");
    let mut player = sh("player", "player-env", "echo a; kill -SEGV $$");
    player.io.stdout = pipe("from-player");
    let mut op = operation(
        vec![env("judge-env"), env("player-env")],
        vec![guard(judge), guard(player)],
        vec![channel("from-player")],
    );
    op.arbiter = Some("judge".to_string());

    let (_result, operation_result) = run_task::<B>("task-ends-first", op).await;

    let judge = &operation_result.task_results["judge"];
    let player = &operation_result.task_results["player"].sandbox_result;
    assert!(judge.success, "the judge reads the player's end: {judge:?}");
    assert!(!player.stopped, "{player:?}");
    assert_eq!(player.signal, Some(libc::SIGSEGV), "{player:?}");
}

// A step stopped because its arbiter ended is charged the CPU time it used up
// to then, so a step that had already overrun its limit is judged on it.
// The arbiter can end before a step it stops has started: the backend
// reports the step stopped without starting it.
pub async fn a_step_the_stop_reaches_before_it_starts_never_runs<B: Backend>() {
    let manager = B::manager();
    let box_id = "61";
    manager.create_sandbox(Some(box_id)).await.expect("a box");
    let (_ended, watch) = tokio::sync::watch::channel(true);
    let mut options = RunOptions::default();
    options.resource_limits.process_limit = None;
    let result = manager
        .execute_until(
            box_id,
            vec!["/bin/sh".into(), "-c".into(), "echo ran".into()],
            &options,
            Stop::when(watch),
        )
        .await
        .expect("a stopped step reports");
    let _ = manager.remove_sandbox(box_id).await;
    assert!(result.stopped, "{result:?}");
    // Nothing was started, so nothing was killed.
    assert!(!result.killed, "{result:?}");
    assert!(!result.stdout.contains("ran"), "the step ran: {result:?}");
}

pub async fn a_stopped_step_reports_the_cpu_time_it_used<B: Backend>() {
    let guard = |mut step: Step| {
        step.conf.resource_limits.wall_time_limit = Some(60.0);
        step
    };
    let mut op = operation(
        vec![env("judge-env"), env("player-env")],
        vec![
            guard(sh("judge", "judge-env", "sleep 1")),
            guard(sh("player", "player-env", "while :; do :; done")),
        ],
        vec![],
    );
    op.arbiter = Some("judge".to_string());

    let (_result, operation_result) = run_task::<B>("task-stopped-cpu", op).await;

    let player = &operation_result.task_results["player"].sandbox_result;
    assert!(player.stopped, "{player:?}");
    assert!(
        player.time_used > 0.5,
        "a second of spinning is charged: {player:?}"
    );
}

// The arbiter stops only the steps running beside it: a step that depends on
// the arbiter starts after it ended and runs to its own end.
pub async fn a_step_after_the_arbiter_runs_to_its_end<B: Backend>() {
    let mut after = sh("after", "after-env", "echo done");
    after.depends_on = vec!["judge".to_string()];
    let mut op = operation(
        vec![env("judge-env"), env("after-env")],
        vec![sh("judge", "judge-env", "exit 0"), after],
        vec![],
    );
    op.arbiter = Some("judge".to_string());

    let (_result, operation_result) = run_task::<B>("task-after-arbiter", op).await;

    let after = &operation_result.task_results["after"];
    assert!(!after.sandbox_result.stopped, "{after:?}");
    assert!(after.success, "{after:?}");
}

// A SIGPIPE of a step's own making (a pipe inside it) is not a channel's
// reader finishing: the step writes no channel.
pub async fn a_step_whose_own_pipe_kills_it_had_no_reader_finish<B: Backend>() {
    let op = operation(
        vec![env("env")],
        vec![sh("solo", "env", "kill -PIPE $$")],
        vec![],
    );

    let (_result, operation_result) = run_task::<B>("task-own-sigpipe", op).await;

    let solo = &operation_result.task_results["solo"].sandbox_result;
    assert_eq!(solo.signal, Some(13), "{solo:?}");
    assert!(!solo.reader_finished, "{solo:?}");
}

// ---------------------------------------------------------------------------
// What a cached step sees
// ---------------------------------------------------------------------------

/// A cached compile running `compile`, which declares only `main.src`, then a
/// run of `run`, in a box whose environment also holds a test's `input.txt`.
fn compile_and_run(compile: &str, run: &str) -> OperationTask {
    let content = |text: &str| SessionFile::Content {
        content: text.to_string(),
    };
    let mut environment = env("env-1");
    environment.files_in = vec![
        ("main.src".to_string(), content("source")),
        ("input.txt".to_string(), content("hidden test")),
    ];
    let mut compile = sh("compile", "env-1", compile);
    compile.kind = StepKind::Compile;
    compile.cache = Some(StepCacheConfig {
        key_inputs: vec!["main.src".to_string()],
        outputs: vec![OutputSpec::file("main.bin")],
    });
    let mut run = sh("run", "env-1", run);
    run.depends_on = vec!["compile".to_string()];
    operation(vec![environment], vec![compile, run], vec![])
}

/// A compile that could read the test's input would carry it into the runs of
/// other tests: it sees the files it declares, and the run sees every file.
pub async fn a_cached_step_sees_only_the_files_it_declares<B: Backend>() {
    let op = compile_and_run(
        "test ! -e input.txt && cat main.src > main.bin",
        "cat main.bin input.txt",
    );
    let result = handler::<B>(None).execute(&op).await.unwrap();
    assert!(result.success, "{result:?}");
    let stdout = &result.task_results["run"].sandbox_result.stdout;
    assert!(stdout.contains("sourcehidden test"), "{stdout:?}");
}

/// The worker writes the later files into a box a program has owned: a link
/// left at a file's path, or at a directory on its way, never leads the write
/// out of the box.
pub async fn a_later_file_replaces_a_link_the_cached_step_planted<B: Backend>() {
    let outside = tools_dir();
    let host_file = outside.join("host.txt");
    std::fs::write(&host_file, "host").unwrap();
    let mut op = compile_and_run(
        &format!(
            "ln -s {} input.txt && ln -s {} data",
            host_file.display(),
            outside.display()
        ),
        "cat input.txt data/host.txt",
    );
    let more = SessionFile::Content {
        content: " and more".to_string(),
    };
    op.environments[0]
        .files_in
        .push(("data/host.txt".to_string(), more));

    let result = handler::<B>(None).execute(&op).await.unwrap();

    assert!(result.success, "{result:?}");
    let stdout = &result.task_results["run"].sandbox_result.stdout;
    assert!(stdout.contains("hidden test and more"), "{stdout:?}");
    assert_eq!(std::fs::read_to_string(&host_file).unwrap(), "host");
    let _ = std::fs::remove_dir_all(&outside);
}

/// An uncached step sees every file of its environment, so a cached step may
/// not follow it there: the operation is malformed and fails as a whole.
pub async fn a_cached_step_after_an_uncached_one_in_its_box_is_refused<B: Backend>() {
    let mut op = compile_and_run("true", "true");
    op.tasks[0].depends_on = vec!["run".to_string()];
    op.tasks[1].depends_on = vec![];
    let err = handler::<B>(None).execute(&op).await.unwrap_err();
    assert!(err.to_string().contains("cached steps come first"), "{err}");
}

// ---------------------------------------------------------------------------
// Step output mounts: MountSource::StepOutput is the intra-op handoff. A
// dependent step reads a prior step's captured output file directly from that
// step's working dir, with NO blob round-trip, and sees ONLY that file
// (read-only), never the producer's whole environment.
// ---------------------------------------------------------------------------

fn step_output_op<B: Backend>(
    producer_cmd: &str,
    consumer_cmd: &str,
    consumer_deps: Vec<String>,
) -> OperationTask {
    // out.txt is NOT collected -> it is never uploaded as a blob.
    let producer = sh("producer", "a", producer_cmd);
    let mut consumer = sh("consumer", "b", consumer_cmd);
    consumer.depends_on = consumer_deps;
    // A step output is staged as a copy in the consumer's working dir, so its
    // mount point is box-relative on every backend.
    consumer.mounts = vec![MountSpec {
        inside_path: "in.txt".to_string(),
        source: MountSource::StepOutput {
            from_step: "producer".to_string(),
            file: "out.txt".to_string(),
        },
    }];
    operation(vec![env("a"), env("b")], vec![producer, consumer], vec![])
}

pub async fn step_output_mount_exposes_only_that_file_to_dependent_step<B: Backend>() {
    let handler = handler::<B>(None);
    let operation = step_output_op::<B>(
        "printf payload-xyz > out.txt; printf SECRET > other.txt",
        // Read the mounted file, then prove the producer's OTHER files are absent.
        // Shell builtins only, so the step needs no second process.
        "IFS= read -r got < in.txt; printf %s \"$got\"; \
         if [ -e other.txt ] || [ -e out.txt ]; then printf ' LEAK'; fi",
        vec!["producer".to_string()],
    );

    let result = handler.execute(&operation).await.unwrap();

    let producer = result.task_results.get("producer").unwrap();
    assert!(
        producer.success,
        "producer failed: {:?}",
        producer.sandbox_result
    );
    let consumer = result.task_results.get("consumer").unwrap();
    assert!(
        consumer.success,
        "consumer failed: {:?}",
        consumer.sandbox_result
    );
    // The dependent step reads the producer's output through the mount...
    assert!(
        consumer.sandbox_result.stdout.contains("payload-xyz"),
        "consumer did not see the mounted output; stdout: {:?}",
        consumer.sandbox_result.stdout
    );
    // ...but sees ONLY that file - not the producer's other files.
    assert!(
        !consumer.sandbox_result.stdout.contains("LEAK"),
        "consumer leaked producer files: {:?}",
        consumer.sandbox_result.stdout
    );
}

pub async fn step_output_mount_without_declared_dependency_fails_the_step<B: Backend>() {
    let handler = handler::<B>(None);
    // Consumer mounts the producer's output but omits it from depends_on.
    let operation = step_output_op::<B>(
        "printf payload > out.txt",
        "cat in.txt",
        vec![], // <-- no dependency declared
    );

    let result = handler.execute(&operation).await.unwrap();
    let consumer = result.task_results.get("consumer").unwrap();
    assert!(
        !consumer.success,
        "a StepOutput mount without a declared dependency must fail the step"
    );
}

/// A producer whose standard output goes to `out.txt`, and a consumer that
/// takes that file and prints its size.
fn redirected_step_output_op<B: Backend>(producer_cmd: &str) -> OperationTask {
    let mut op = step_output_op::<B>(producer_cmd, "wc -c < in.txt", vec!["producer".to_string()]);
    op.tasks[0].io.stdout = file("out.txt");
    op.tasks[0].io.stderr = file("err.txt");
    op
}

/// A program can take the permissions off the files its output goes to, and
/// off the box: what it wrote is its output all the same, read back inline
/// and handed to the next step, never a sandbox failure to judge again.
pub async fn a_program_taking_its_files_permissions_still_wrote_them<B: Backend>() {
    let op = redirected_step_output_op::<B>("echo four; echo oops >&2; chmod 0 out.txt err.txt .");
    let result = handler::<B>(None).execute(&op).await.unwrap();
    assert!(result.success, "{result:?}");
    let producer = &result.task_results["producer"].sandbox_result;
    assert_eq!(producer.stdout, "four\n");
    assert_eq!(producer.stderr, "oops\n");
    let consumer = &result.task_results["consumer"].sandbox_result;
    assert_eq!(consumer.stdout.trim(), "5");
}

/// A program that deletes the file its output goes to, or puts a FIFO, a link
/// or a directory in its place, wrote nothing: the next step runs on an empty
/// file.
pub async fn a_program_replacing_its_output_file_wrote_nothing<B: Backend>() {
    for replace in [
        "true",
        "mkfifo out.txt",
        "ln -s /etc/passwd out.txt",
        "mkdir out.txt",
    ] {
        let op = redirected_step_output_op::<B>(&format!("echo four; rm out.txt; {replace}"));
        let result = handler::<B>(None).execute(&op).await.unwrap();
        assert!(result.success, "{replace}: {result:?}");
        let consumer = &result.task_results["consumer"].sandbox_result;
        assert_eq!(consumer.stdout.trim(), "0", "{replace}");
    }
}

// ---------------------------------------------------------------------------
// Checker fusion: a REAL fused operation runs the REAL broccoli-compare
// comparator. Exercises the three primitives fusion depends on: a FIFO
// streaming the solution output -> comparator (Stream mode), broccoli-compare
// provided via a PlatformTool mount, and the answer living ONLY in the checker
// env. The exit-code -> Verdict mapping is unit-tested separately (SDK
// interpret_fused_result + the checker plugin's interpret_builtin); here we prove
// the comparator receives the streamed output and emits the right exit code,
// and that the display preview is captured inline.
// ---------------------------------------------------------------------------

/// A Stream-mode fused op mirroring the resolver's stage: a `solution` step
/// runs `solution_cmd` and pipes its stdout to a `check` step that runs
/// broccoli-compare (mounted from the tools dir) against `answer` (a file in
/// the checker env ONLY). `exec_stderr_file`, when set, captures the solution
/// step's stderr (for the answer-isolation probe, since its stdout goes to the
/// FIFO and isn't captured).
fn fused_stream_op<B: Backend>(
    solution_cmd: &str,
    answer: &str,
    mode: &str,
    exec_stderr_file: Option<&str>,
) -> OperationTask {
    // Fail-fast guard: a wall-time limit turns any future FIFO deadlock into a
    // quick timeout (killed -> exit_code None -> AC assertion fails) instead of
    // an infinite hang that wedges the whole suite.
    let mut guarded = RunOptions::default();
    guarded.resource_limits.wall_time_limit = Some(20.0);

    let mut exec = sh("exec", "solution", solution_cmd);
    exec.conf = guarded.clone();
    // Solution output streams to the checker via a FIFO; the full output is
    // never written to a file or collected.
    exec.io.stdout = pipe("sol_out");
    if let Some(path) = exec_stderr_file {
        exec.io.stderr = file(path);
    }

    let check = Step {
        id: "check".to_string(),
        kind: StepKind::Checker,
        env_ref: "checker".to_string(),
        argv: vec![
            B::mounted("tools/broccoli-compare"),
            "--mode".to_string(),
            mode.to_string(),
            "--answer".to_string(),
            "answer.txt".to_string(),
        ],
        conf: guarded,
        io: IOConfig {
            stdin: pipe("sol_out"),
            // broccoli-compare: stdout = preview, stderr = message.
            stdout: file("preview.txt"),
            stderr: file("msg.txt"),
        },
        collect: vec![],
        // Concurrent with exec (Stream): no dependency on it.
        depends_on: vec![],
        cache: None,
        mounts: vec![platform_tool("broccoli-compare")],
        start_failure: None,
    };

    let mut checker_env = env("checker");
    checker_env.files_in = vec![(
        "answer.txt".to_string(),
        SessionFile::Content {
            content: answer.to_string(),
        },
    )];

    operation(
        vec![env("solution"), checker_env],
        vec![exec, check],
        vec![channel("sol_out")],
    )
}

pub async fn fused_builtin_stream_accepts_matching_output<B: Backend>() {
    let tools_dir = broccoli_compare_tools_dir();
    let handler = handler::<B>(Some(tools_dir.clone()));

    let op = fused_stream_op::<B>("printf '3 1 4\\n'", "3 1 4\n", "tokens", None);
    let result = handler.execute(&op).await.unwrap();

    let check = result.task_results.get("check").unwrap();
    assert!(
        check.success,
        "check step failed: {:?}",
        check.sandbox_result
    );
    // Matching output -> broccoli-compare exits 0 (Accepted).
    assert_eq!(
        check.sandbox_result.exit_code,
        Some(0),
        "expected AC (exit 0); msg: {:?}",
        check.sandbox_result.stderr
    );
    // The solution output streamed through the FIFO into the comparator, which
    // tee'd it to stdout -> preview.txt -> read back inline.
    assert!(
        check.sandbox_result.stdout.contains("3 1 4"),
        "preview should carry the streamed solution output; got: {:?}",
        check.sandbox_result.stdout
    );
    // The full solution output is never collected (no blob upload).
    let exec = result.task_results.get("exec").unwrap();
    assert!(
        exec.collected_outputs.is_empty(),
        "solution output must not be collected/uploaded: {:?}",
        exec.collected_outputs
    );

    let _ = std::fs::remove_dir_all(&tools_dir);
}

pub async fn fused_builtin_stream_rejects_mismatched_output<B: Backend>() {
    let tools_dir = broccoli_compare_tools_dir();
    let handler = handler::<B>(Some(tools_dir.clone()));

    let op = fused_stream_op::<B>("printf '9 9 9\\n'", "3 1 4\n", "tokens", None);
    let result = handler.execute(&op).await.unwrap();

    let check = result.task_results.get("check").unwrap();
    // Mismatch -> exit 1 (WrongAnswer).
    assert_eq!(
        check.sandbox_result.exit_code,
        Some(1),
        "expected WA (exit 1); msg: {:?}",
        check.sandbox_result.stderr
    );
    // Preview is still captured even when the verdict is decided early.
    assert!(
        check.sandbox_result.stdout.contains("9 9 9"),
        "preview should be captured even on WA; got: {:?}",
        check.sandbox_result.stdout
    );

    let _ = std::fs::remove_dir_all(&tools_dir);
}

pub async fn fused_solution_env_cannot_read_answer<B: Backend>() {
    let tools_dir = broccoli_compare_tools_dir();
    let handler = handler::<B>(Some(tools_dir.clone()));

    // A "cheating" solution probes for the answer in its own env. The answer is
    // ONLY in the checker env, so every probe must miss. Its real output (to the
    // FIFO) still matches, so the verdict is AC - proving isolation does not
    // depend on the solution failing.
    let cheat = "for f in answer.txt expected expected_output.txt ../answer.txt /answer.txt; do \
                 [ -e \"$f\" ] && echo LEAK >&2; done; printf '3 1 4\\n'";
    let op = fused_stream_op::<B>(cheat, "3 1 4\n", "tokens", Some("exec_err.txt"));
    let result = handler.execute(&op).await.unwrap();

    let exec = result.task_results.get("exec").unwrap();
    assert!(
        !exec.sandbox_result.stderr.contains("LEAK"),
        "solution env must NOT contain the answer file; stderr: {:?}",
        exec.sandbox_result.stderr
    );
    assert!(
        exec.collected_outputs.is_empty(),
        "solution output must not be collected: {:?}",
        exec.collected_outputs
    );
    let check = result.task_results.get("check").unwrap();
    assert_eq!(
        check.sandbox_result.exit_code,
        Some(0),
        "verdict should still be AC; msg: {:?}",
        check.sandbox_result.stderr
    );

    let _ = std::fs::remove_dir_all(&tools_dir);
}
