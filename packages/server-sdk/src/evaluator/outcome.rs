//! How a sandbox step ended, classified once for every evaluator.
//!
//! An evaluator turns each of its steps into a verdict through
//! [`CompileOutcome`] or [`RunOutcome`], so whose fault an ending is (the
//! submission's, which stands, or the platform's, which is judged again)
//! follows one rule whatever the evaluator.

use crate::types::{ExecutionResult, SandboxStatus, TaskExecutionResult};

/// How a compile step ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompileOutcome {
    /// It compiled, or its outputs came from the cache.
    Compiled,
    /// The compiler rejected the source and said why, or spent its whole CPU
    /// time limit on it: the source asks more of the compiler than a compile
    /// may take, on every attempt alike. The submission is at fault: a
    /// compile error.
    Rejected { diagnostics: String },
    /// The compile did not get to judge the source: the sandbox failed, the
    /// compiler was killed, ran out of wall-clock time while still under its
    /// CPU limit (it waited for a CPU the host did not give it), could not
    /// start (its output says it could not create a thread or fork), or
    /// exited non-zero without a word. The platform is at fault and judges it
    /// again.
    Fault { reason: String },
}

impl CompileOutcome {
    /// Classify a compile step's result. `sources` is the text of each
    /// source file the compile was given when a submission wrote them, or
    /// empty for the problem's own code (a manager, a checker): output that
    /// repeats a submission's words is the compiler's echo of them.
    pub fn of(step: &TaskExecutionResult, sources: &[&str]) -> Self {
        Self::classify(step.success, &step.sandbox_result, sources)
    }

    /// Classify a compile that ended as `sandbox`, `success` saying whether
    /// the worker counted the step as passed; `sources` as in [`Self::of`].
    pub fn classify(success: bool, sandbox: &ExecutionResult, sources: &[&str]) -> Self {
        // A clobbered box can make the compiler exit non-zero with its
        // diagnostics file gone; the sandbox tags that, and it decides first.
        if sandbox.sandbox_status == SandboxStatus::InternalError {
            return Self::Fault {
                reason: nonempty(&sandbox.message)
                    .unwrap_or("the compilation sandbox reported an internal error")
                    .to_string(),
            };
        }
        // The compiler is the process the memory limit kills: the source asks
        // more memory of it than a compile may take, on every attempt alike.
        if sandbox.cg_oom_killed {
            return Self::Rejected {
                diagnostics: "Compilation exceeded its memory limit".to_string(),
            };
        }
        match sandbox.sandbox_status {
            SandboxStatus::TimedOut => {
                return Self::Rejected {
                    diagnostics: "Compilation exceeded its CPU time limit".to_string(),
                };
            }
            SandboxStatus::WallTimedOut => {
                return Self::Fault {
                    reason: "compilation ran out of wall-clock time while under its CPU \
                             time limit: the host did not give it a CPU"
                        .to_string(),
                };
            }
            _ => {}
        }
        match sandbox.exit_code {
            Some(0) => Self::Compiled,
            // The shell's "not found" and "cannot execute": the compile
            // command never reached a compiler, so the host lacks its
            // toolchain.
            Some(code @ (126 | 127)) => Self::Fault {
                reason: format!(
                    "the compiler could not be run (exit status {code}): {}",
                    nonempty(&sandbox.stderr).unwrap_or("no output")
                ),
            },
            Some(code) => {
                // A compiler that rejects source always says why; one that
                // ran into the machine says so in words only a failure to
                // run produces.
                match nonempty(&sandbox.stderr).or_else(|| nonempty(&sandbox.stdout)) {
                    None => Self::Fault {
                        reason: format!(
                            "compilation exited with status {code} without diagnostics"
                        ),
                    },
                    Some(output) if compile_output_is_infra_fault(output, sources) => Self::Fault {
                        reason: format!("compilation could not run: {output}"),
                    },
                    Some(output) => Self::Rejected {
                        diagnostics: output.to_string(),
                    },
                }
            }
            // No exit code: a cache hit, or a compile killed before it exited.
            None if success => Self::Compiled,
            None => Self::Fault {
                reason: match nonempty(&sandbox.stderr) {
                    Some(stderr) => format!("compilation did not finish: {stderr}"),
                    None => format!(
                        "compilation did not finish (sandbox status {})",
                        sandbox.status
                    ),
                },
            },
        }
    }
}

/// POSIX signal number for SIGPIPE.
const SIGPIPE: i32 = 13;

/// POSIX signal number for SIGKILL.
const SIGKILL: i32 = 9;

/// How a run of a program ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunOutcome {
    /// It ran and exited 0.
    Exited,
    /// It never ran: a step it depends on failed.
    NotRun,
    /// The sandbox failed around it, so what it did is unknown. The
    /// platform is at fault and judges it again.
    SandboxFault,
    /// The kernel killed it for exceeding its memory limit.
    MemoryLimitExceeded,
    /// It exceeded its CPU or wall-time limit.
    TimedOut,
    /// The worker stopped it because its operation's arbiter had ended
    /// (`OperationTask::arbiter`): the arbiter's outcome decides, whatever
    /// the program would have done next.
    Stopped,
    /// SIGPIPE terminated it after a channel it wrote lost its reader, which
    /// had read what it needed ([`ExecutionResult::reader_finished`]). What decides is that reader,
    /// not the incidental signal. A SIGPIPE of a step that writes no channel
    /// is its own failure, [`RunOutcome::Signaled`].
    ReaderGone,
    /// SIGKILL with none of its limits reached and not stopped by the
    /// worker: for a trusted program (a manager, a checker), something
    /// outside the sandbox killed it, so what it would have done is unknown
    /// and the platform judges it again. A submission's own program is
    /// classified with [`RunOutcome::of_contestant`], which never gives this.
    KilledOutside,
    /// A signal terminated it.
    Signaled(Option<i32>),
    /// It exited with this non-zero code.
    NonZeroExit(i32),
}

impl RunOutcome {
    /// Classify a run step's result.
    pub fn of(step: &TaskExecutionResult) -> Self {
        let sandbox = &step.sandbox_result;
        match sandbox.sandbox_status {
            SandboxStatus::InternalError => Self::SandboxFault,
            // An OOM kill is the program's own ending, even when the stop
            // reached it in the same pass of the keeper.
            _ if sandbox.cg_oom_killed => Self::MemoryLimitExceeded,
            _ if sandbox.stopped => Self::Stopped,
            SandboxStatus::TimedOut | SandboxStatus::WallTimedOut => Self::TimedOut,
            SandboxStatus::Signaled
                if sandbox.signal == Some(SIGPIPE) && sandbox.reader_finished =>
            {
                Self::ReaderGone
            }
            SandboxStatus::Signaled if sandbox.signal == Some(SIGKILL) => Self::KilledOutside,
            SandboxStatus::Signaled => Self::Signaled(sandbox.signal),
            SandboxStatus::NonZeroExit => Self::NonZeroExit(sandbox.exit_code.unwrap_or(-1)),
            SandboxStatus::Ok => Self::Exited,
            SandboxStatus::Unknown if step.success => Self::Exited,
            SandboxStatus::Unknown => Self::NotRun,
        }
    }
}

impl RunOutcome {
    /// Classify a run step of the submission's own program. Nothing outside
    /// the sandbox kills it except the OOM killer, which reports as
    /// `cg_oom_killed`, so a SIGKILL with none of its limits reached is the
    /// program's own (`raise(SIGKILL)`, `kill -9 $$`): a runtime error, the
    /// same on every attempt. [`RunOutcome::KilledOutside`] stays for the
    /// trusted programs beside it, such as a manager or a checker.
    pub fn of_contestant(step: &TaskExecutionResult) -> Self {
        match Self::of(step) {
            Self::KilledOutside => Self::Signaled(Some(SIGKILL)),
            outcome => outcome,
        }
    }
}

fn nonempty(s: &str) -> Option<&str> {
    (!s.trim().is_empty()).then_some(s)
}

/// Whether a **failed compile step's** captured output says the toolchain
/// could not run, rather than that it rejected the source.
///
/// Such a failure is transient host pressure (thread or process exhaustion),
/// so the platform judges it again instead of pinning a compile error on
/// valid code. A compiler repeats the source it rejects, and a linker the
/// names the source gives it, so a marker counts only when all of these hold:
///
/// - The line starts with the marker at column 0, in the exact shape its
///   runtime prints: the JVM's thread and memory failures (javac and kotlinc
///   are JVMs), the Go runtime or the `go` command refused a thread or a
///   process, rustc refused a thread or the linker process, or a C/C++ driver
///   that could not start its backend.
/// - The submitted source does not contain the marker's words: output that
///   repeats them is an echo, whatever shape it takes.
/// - rustc did not run the linker: a failed link prints the linker's command
///   line and output, which carry the names the source declares, so it is
///   the source's fault. Only rustc failing to start the linker at all for
///   want of a process is the platform's.
/// - No line is a source-positioned diagnostic (`main.cpp:3:5: `,
///   `Main.java:3: `, `File "solution.py", line 3`, ` --> main.rs:3:5`,
///   `solution.pas(3,5) `), unless the marker is the JVM's own: a compiler
///   that rejects source names a place in it, but the JVM that runs javac or
///   kotlinc can fail after they warned about a line.
fn compile_output_is_infra_fault(output: &str, sources: &[&str]) -> bool {
    let lower = output.to_ascii_lowercase();
    if lower
        .lines()
        .any(|line| line.starts_with(RUSTC_LINK_FAILED))
    {
        return false;
    }
    let positioned = lower
        .lines()
        .any(|line| is_source_positioned(line.trim_start()));
    let sources: Vec<String> = sources.iter().map(|s| s.to_ascii_lowercase()).collect();
    let echoed = |words: &str| sources.iter().any(|source| source.contains(words));
    lower.lines().any(|line| {
        toolchain_failure(line, &lower)
            .is_some_and(|marker| !echoed(marker.words) && (marker.from_the_jvm || !positioned))
    })
}

/// The line rustc prints when the linker it ran exited non-zero.
const RUSTC_LINK_FAILED: &str = "error: linking with `";

/// A marker of a toolchain that could not run, found on one line.
struct ToolchainFailure {
    /// The words that make it a marker; a source that contains them can make
    /// a compiler print them.
    words: &'static str,
    /// Printed by the JVM that runs the compiler, not by the compiler.
    from_the_jvm: bool,
}

/// The marker a line of compile output starts with at column 0, lower-cased,
/// when the toolchain itself cannot run; `output` is the whole output,
/// lower-cased.
fn toolchain_failure(line: &str, output: &str) -> Option<ToolchainFailure> {
    const JVM_LINE_STARTS: &[&str] = &[
        "error occurred during initialization of vm",
        "java.lang.outofmemoryerror: unable to create native thread",
        "# there is insufficient memory for the java runtime environment",
    ];
    const GO_LINE_STARTS: &[&str] = &[
        "runtime: failed to create new os thread",
        "fatal error: newosproc",
    ];
    const EAGAIN: &str = "resource temporarily unavailable";
    let jvm = |words: &'static str| {
        Some(ToolchainFailure {
            words,
            from_the_jvm: true,
        })
    };
    let native = |words: &'static str| {
        Some(ToolchainFailure {
            words,
            from_the_jvm: false,
        })
    };

    if let Some(start) = JVM_LINE_STARTS
        .iter()
        .find(|start| line.starts_with(**start))
    {
        return jvm(*start);
    }
    // `Exception in thread "main" java.lang.OutOfMemoryError: unable to create native thread`
    if line.starts_with("exception in thread ")
        && line.contains(" java.lang.outofmemoryerror: unable to create native thread")
    {
        return jvm("unable to create native thread");
    }
    // `[0.028s][warning][os,thread] Failed to start thread ...`
    if line.starts_with('[') && line.contains("][warning][os,thread] failed to start") {
        return jvm("[warning][os,thread] failed to start");
    }
    if let Some(start) = GO_LINE_STARTS
        .iter()
        .find(|start| line.starts_with(**start))
    {
        return native(*start);
    }
    // `go build: fork/exec /usr/lib/go/pkg/tool/linux_amd64/compile: resource temporarily unavailable`
    let go = line
        .strip_prefix("go build: ")
        .or_else(|| line.strip_prefix("go: "))
        .unwrap_or(line);
    if (go.starts_with("fork/exec /") || go.starts_with("error obtaining buildid"))
        && go.contains("fork/exec /")
        && go.ends_with(&format!(": {EAGAIN}"))
    {
        return native("fork/exec");
    }
    // `thread 'rustc' panicked at ...: failed to spawn thread: Os { code: 11, ... "Resource temporarily unavailable" }`
    if (line.starts_with("thread '") || line.starts_with("failed to spawn thread"))
        && line.contains("failed to spawn thread")
        && line.contains(EAGAIN)
    {
        return native("failed to spawn thread");
    }
    // `error: could not exec the linker `cc``, its note naming EAGAIN.
    if line.starts_with("error: could not exec the linker `")
        && output
            .lines()
            .any(|note| note.trim_start().starts_with("= note: ") && note.contains(EAGAIN))
    {
        return native("could not exec the linker");
    }
    // A C/C++ driver, or the collect2 wrapper it links through, that could
    // not start the next program.
    const DRIVERS: &[&str] = &["gcc", "g++", "cc", "c++", "collect2"];
    const DRIVER_FAILURES: &[&str] = &[
        "fatal error: cannot execute",
        "fatal error: cannot fork",
        "fatal error: vfork:",
        "fatal error: fork:",
    ];
    let (driver, rest) = line.split_once(": ")?;
    if !DRIVERS.contains(&driver) {
        return None;
    }
    DRIVER_FAILURES
        .iter()
        .find(|failure| rest.starts_with(**failure))
        .and_then(|failure| native(*failure))
}

/// Whether a line, lower-cased and trimmed at the start, names a place in a
/// source file, as a compiler's diagnostic does.
fn is_source_positioned(line: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    // Python: `File "solution.py", line 3`.
    if line.starts_with("file \"") && line.contains("\", line ") {
        return true;
    }
    // rustc: `--> main.rs:3:5`.
    if let Some(place) = line.strip_prefix("--> ") {
        return place.split(':').nth(1).is_some_and(digits);
    }
    // gcc, clang, javac, kotlinc, go: `<file>:<line>:` or `<file>:<line>:<col>:`.
    let mut parts = line.splitn(4, ':');
    if let (Some(file), Some(line_no), Some(rest)) = (parts.next(), parts.next(), parts.next())
        && !file.is_empty()
        && !file.contains(char::is_whitespace)
        && digits(line_no)
        && (rest.is_empty() || rest.starts_with(' ') || digits(rest))
    {
        return true;
    }
    // fpc: `<file>(<line>,<col>) `.
    if let Some((file, rest)) = line.split_once('(')
        && !file.is_empty()
        && !file.contains(char::is_whitespace)
        && let Some((place, after)) = rest.split_once(')')
        && after.starts_with(' ')
        && let Some((line_no, col)) = place.split_once(',')
    {
        return digits(line_no) && digits(col);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(success: bool, sandbox: ExecutionResult) -> TaskExecutionResult {
        TaskExecutionResult {
            task_id: "step".into(),
            success,
            sandbox_result: sandbox,
            collected_outputs: Default::default(),
        }
    }

    fn exited(code: i32, stderr: &str) -> ExecutionResult {
        ExecutionResult {
            exit_code: Some(code),
            status: if code == 0 { "OK" } else { "RE" }.into(),
            sandbox_status: if code == 0 {
                SandboxStatus::Ok
            } else {
                SandboxStatus::NonZeroExit
            },
            stderr: stderr.into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_compiler_that_names_the_error_rejects_the_source() {
        let outcome = CompileOutcome::of(
            &step(false, exited(1, "main.cpp:1: error: expected ';'")),
            &[],
        );
        assert_eq!(
            outcome,
            CompileOutcome::Rejected {
                diagnostics: "main.cpp:1: error: expected ';'".into()
            }
        );
        let on_stdout = ExecutionResult {
            stdout: "Main.java:1: error".into(),
            ..exited(1, "")
        };
        assert!(matches!(
            CompileOutcome::of(&step(false, on_stdout), &[]),
            CompileOutcome::Rejected { .. }
        ));
    }

    #[test]
    fn a_compile_the_platform_broke_is_a_fault() {
        let silent = exited(1, "");
        let jvm = exited(
            1,
            "Error occurred during initialization of VM\njava.lang.OutOfMemoryError: unable to create native thread",
        );
        let fork = exited(
            1,
            "g++: fatal error: cannot execute 'cc1': Resource temporarily unavailable",
        );
        let internal = ExecutionResult {
            sandbox_status: SandboxStatus::InternalError,
            ..exited(1, "error: x.cpp vanished")
        };
        let starved = ExecutionResult {
            exit_code: None,
            status: "TO".into(),
            sandbox_status: SandboxStatus::WallTimedOut,
            ..Default::default()
        };
        for sandbox in [silent, jvm, fork, internal, starved] {
            assert!(
                matches!(
                    CompileOutcome::of(&step(false, sandbox.clone()), &[]),
                    CompileOutcome::Fault { .. }
                ),
                "{sandbox:?}"
            );
        }
    }

    /// A compiler that spends its whole CPU time limit on a source does so on
    /// every attempt: the source is at fault, never the platform.
    #[test]
    fn a_compile_out_of_cpu_time_is_the_sources_fault() {
        let out_of_cpu = ExecutionResult {
            exit_code: None,
            status: "TO".into(),
            sandbox_status: SandboxStatus::TimedOut,
            message: "Time limit exceeded".into(),
            ..Default::default()
        };
        assert!(
            matches!(
                CompileOutcome::of(&step(false, out_of_cpu), &[]),
                CompileOutcome::Rejected { .. }
            ),
            "a compile out of CPU time is rejected"
        );
    }

    /// A compile command the box cannot find or run (the shell's 127 and
    /// 126) never reached a compiler: the toolchain is missing on the host,
    /// whatever the source.
    #[test]
    fn a_compiler_the_box_cannot_run_is_the_platforms_fault() {
        for (code, stderr) in [
            (127, "env: '/usr/bin/go': No such file or directory"),
            (126, "env: '/usr/bin/go': Permission denied"),
        ] {
            assert!(
                matches!(
                    CompileOutcome::of(&step(false, exited(code, stderr)), &[]),
                    CompileOutcome::Fault { .. }
                ),
                "exit {code}"
            );
        }
    }

    /// The Go runtime aborts with `newosproc` when the box refuses it a
    /// thread; `go build` then reports only the compiler's exit status.
    #[test]
    fn a_toolchain_refused_a_thread_is_the_platforms_fault() {
        let stderr = "# command-line-arguments\n\
            go tool compile: exit status 2\n\
            runtime: failed to create new OS thread (have 2 already; errno=11)\n\
            runtime: may need to increase max user processes (ulimit -u)\n\
            fatal error: newosproc";
        assert!(matches!(
            CompileOutcome::of(&step(false, exited(2, stderr)), &[]),
            CompileOutcome::Fault { .. }
        ));
    }

    #[test]
    fn a_cached_compile_compiled() {
        assert_eq!(
            CompileOutcome::of(&step(true, ExecutionResult::default()), &[]),
            CompileOutcome::Compiled
        );
        assert_eq!(
            CompileOutcome::of(&step(true, exited(0, "warning: x")), &[]),
            CompileOutcome::Compiled
        );
    }

    #[test]
    fn real_diagnostics_never_read_as_a_platform_fault() {
        for diagnostics in [
            "main.cpp:3:5: error: 'foo' was not declared in this scope",
            "Main.java:1: error: class, interface, enum, or record expected",
            "  File \"main.py\", line 1\nSyntaxError: invalid syntax",
            "main.cpp: In function 'int main()': error: cannot convert 'std::string'",
        ] {
            assert!(
                !compile_output_is_infra_fault(diagnostics, &[]),
                "{diagnostics}"
            );
        }
    }

    #[test]
    fn a_run_is_classified_by_its_normalized_status() {
        let signaled = ExecutionResult {
            exit_code: None,
            signal: Some(11),
            status: "SG".into(),
            sandbox_status: SandboxStatus::Signaled,
            ..Default::default()
        };
        let oom = ExecutionResult {
            cg_oom_killed: true,
            ..signaled.clone()
        };
        let internal = ExecutionResult {
            sandbox_status: SandboxStatus::InternalError,
            ..exited(0, "")
        };
        let timed_out = ExecutionResult {
            status: "TO".into(),
            sandbox_status: SandboxStatus::TimedOut,
            ..Default::default()
        };
        assert_eq!(
            RunOutcome::of(&step(true, exited(0, ""))),
            RunOutcome::Exited
        );
        assert_eq!(
            RunOutcome::of(&step(false, exited(3, ""))),
            RunOutcome::NonZeroExit(3)
        );
        assert_eq!(
            RunOutcome::of(&step(false, signaled)),
            RunOutcome::Signaled(Some(11))
        );
        assert_eq!(
            RunOutcome::of(&step(false, oom)),
            RunOutcome::MemoryLimitExceeded
        );
        assert_eq!(
            RunOutcome::of(&step(false, timed_out)),
            RunOutcome::TimedOut
        );
        assert_eq!(
            RunOutcome::of(&step(false, internal)),
            RunOutcome::SandboxFault
        );
        assert_eq!(
            RunOutcome::of(&step(false, ExecutionResult::default())),
            RunOutcome::NotRun
        );
        // Stopped by the worker, a run is neither its signal nor a failure.
        let stopped = ExecutionResult {
            stopped: true,
            signal: Some(9),
            ..signaled_like_sigkill()
        };
        assert_eq!(RunOutcome::of(&step(false, stopped)), RunOutcome::Stopped);
        let sigpipe = ExecutionResult {
            signal: Some(13),
            reader_finished: true,
            ..signaled_like_sigkill()
        };
        assert_eq!(
            RunOutcome::of(&step(false, sigpipe)),
            RunOutcome::ReaderGone
        );
    }

    #[test]
    fn a_sigpipe_of_a_step_whose_channel_never_lost_its_reader_is_its_own_failure() {
        // A batch solution writes a file; a SIGPIPE comes from a pipe of its
        // own and judges it, never a reader it has not got.
        let sigpipe = ExecutionResult {
            signal: Some(13),
            ..signaled_like_sigkill()
        };
        assert_eq!(
            RunOutcome::of(&step(false, sigpipe)),
            RunOutcome::Signaled(Some(13))
        );
    }

    #[test]
    fn a_sigkill_no_limit_explains_was_from_outside() {
        assert_eq!(
            RunOutcome::of(&step(false, signaled_like_sigkill())),
            RunOutcome::KilledOutside
        );
        let oom = ExecutionResult {
            cg_oom_killed: true,
            ..signaled_like_sigkill()
        };
        assert_eq!(
            RunOutcome::of(&step(false, oom)),
            RunOutcome::MemoryLimitExceeded
        );
    }

    #[test]
    fn a_contestants_sigkill_with_no_limit_reached_is_its_own() {
        assert_eq!(
            RunOutcome::of_contestant(&step(false, signaled_like_sigkill())),
            RunOutcome::Signaled(Some(9))
        );
        let oom = ExecutionResult {
            cg_oom_killed: true,
            ..signaled_like_sigkill()
        };
        assert_eq!(
            RunOutcome::of_contestant(&step(false, oom)),
            RunOutcome::MemoryLimitExceeded
        );
    }

    /// An OOM kill and the stop can land in the same pass of the keeper: the
    /// program's own ending decides.
    #[test]
    fn an_oom_kill_outranks_the_stop() {
        let both = ExecutionResult {
            cg_oom_killed: true,
            stopped: true,
            ..signaled_like_sigkill()
        };
        assert_eq!(
            RunOutcome::of(&step(false, both)),
            RunOutcome::MemoryLimitExceeded
        );
    }

    fn compiled(output: &str, source: &str) -> CompileOutcome {
        CompileOutcome::of(&step(false, exited(1, output)), &[source])
    }

    /// A compiler echoes the source it rejects, so a marker the source spells
    /// out is never the toolchain failing, whatever line it lands on.
    #[test]
    fn a_source_that_spells_out_a_marker_is_rejected() {
        let echoes = [
            (
                "#error cannot allocate memory",
                "main.cpp:1:2: error: #error cannot allocate memory\n    1 | #error cannot allocate memory\n      |  ^~~~~",
            ),
            (
                "#error Resource temporarily unavailable",
                "main.cpp:1:2: error: #error Resource temporarily unavailable",
            ),
            (
                "#error g++: fatal error: cannot execute cc1",
                "main.cpp:1:2: error: #error g++: fatal error: cannot execute cc1",
            ),
            (
                "import \"failed to create new os thread\"",
                "./main.go:3:8: package failed to create new os thread is not in std (/usr/lib/go-1.13/src/failed to create new os thread)",
            ),
            (
                "runtime: failed to create new OS thread",
                "./main.go:5:2: syntax error\nruntime: failed to create new OS thread",
            ),
            (
                "Error occurred during initialization of VM",
                "Main.java:3: error: not a statement\nError occurred during initialization of VM\n^",
            ),
            (
                "java.lang.OutOfMemoryError: unable to create native thread",
                "Main.java:1: error: class, interface, or enum expected\njava.lang.OutOfMemoryError: unable to create native thread\n^",
            ),
            (
                "print('x')\npthread_create failed (EAGAIN)",
                "  File \"solution.py\", line 2\n    pthread_create failed (EAGAIN)\n                  ^\nSyntaxError: invalid syntax",
            ),
            (
                "cannot fork",
                "solution.pas(1,1) Fatal: Syntax error, \"BEGIN\" expected but \"identifier CANNOT\" found\ncannot fork",
            ),
            (
                "g++: fatal error: cannot execute 'cc1'",
                "error: expected item, found `g`\n --> solution.rs:1:1\n  |\n1 | g++: fatal error: cannot execute 'cc1'",
            ),
        ];
        for (source, output) in echoes {
            assert!(
                matches!(compiled(output, source), CompileOutcome::Rejected { .. }),
                "{output}"
            );
        }
    }

    /// A library or symbol name the source declares reaches the linker's
    /// command line and its errors, which rustc prints under the failed
    /// link, unpositioned and with any newline in the name kept.
    #[test]
    fn a_rust_link_carrying_a_marker_is_rejected() {
        let source = "#[link(name = \"x\\ng++: fatal error: cannot execute cc1\")]\n\
            extern \"C\" { fn f(); }\n\
            fn main(){ unsafe { f() } }\n";
        for output in [
            "error: linking with `cc` failed: exit status: 1\n  |\n  = note: LC_ALL=\"C\" \"cc\" \"-m64\" \"/tmp/main.o\" \"-l\" \"x\ng++: fatal error: cannot execute cc1\" \"-o\" \"main\"\n  = note: /usr/bin/ld: cannot find -lx\n          g++: fatal error: cannot execute cc1: No such file or directory\n          collect2: error: ld returned 1 exit status\n\nerror: aborting due to 1 previous error",
            "error: linking with `cc` failed: exit status: 1\n  |\n  = note: g++: fatal error: cannot execute cc1\n\nerror: aborting due to 1 previous error",
        ] {
            assert!(
                matches!(compiled(output, source), CompileOutcome::Rejected { .. }),
                "{output}"
            );
            assert!(
                matches!(compiled(output, ""), CompileOutcome::Rejected { .. }),
                "a failed link is the source's even without its text: {output}"
            );
        }
        let escaped = "#[link_name = \"x\\x0ag++: fatal error: cannot execute cc1\"]";
        let output = "error: linking with `cc` failed: exit status: 1\n  |\n  = note: /usr/bin/ld: main.o: undefined reference to `x\ng++: fatal error: cannot execute cc1'\n          collect2: error: ld returned 1 exit status";
        assert!(matches!(
            compiled(output, escaped),
            CompileOutcome::Rejected { .. }
        ));
    }

    /// A marker counts only at column 0: a toolchain prints its own failure
    /// there, and what it indents is a note about something else.
    #[test]
    fn a_marker_counts_only_at_column_zero() {
        for output in [
            "  g++: fatal error: cannot execute cc1",
            "\tfatal error: newosproc",
            "    Error occurred during initialization of VM",
        ] {
            assert!(
                matches!(compiled(output, ""), CompileOutcome::Rejected { .. }),
                "{output:?}"
            );
        }
    }

    /// Each toolchain's own failure to start, in the shape it prints.
    #[test]
    fn a_toolchain_that_could_not_start_is_the_platforms_fault() {
        for output in [
            "thread 'rustc' panicked at library/std/src/thread/mod.rs:722:29:\nfailed to spawn thread: Os { code: 11, kind: WouldBlock, message: \"Resource temporarily unavailable\" }",
            "thread 'main' panicked at compiler/rustc_interface/src/util.rs:220:10: failed to spawn thread: Os { code: 11, kind: WouldBlock, message: \"Resource temporarily unavailable\" }",
            "error: could not exec the linker `cc`\n  |\n  = note: Resource temporarily unavailable (os error 11)\n  = note: \"cc\" \"-m64\" \"main.o\"",
            "go build: fork/exec /usr/lib/go-1.13/pkg/tool/linux_amd64/compile: resource temporarily unavailable",
            "# command-line-arguments\nfork/exec /usr/lib/go-1.13/pkg/tool/linux_amd64/link: resource temporarily unavailable",
            "collect2: fatal error: vfork: Resource temporarily unavailable\ncompilation terminated.",
            "Main.java:3: warning: [deprecation] Integer(int) in Integer has been deprecated\n[0.031s][warning][os,thread] Failed to start thread \"Unknown thread\" - pthread_create failed (EAGAIN) for attributes: stacksize: 1024k\nError occurred during initialization of VM",
        ] {
            assert!(
                matches!(
                    compiled(output, "int main() { return 0; }"),
                    CompileOutcome::Fault { .. }
                ),
                "{output}"
            );
        }
    }

    /// A marker counts only in the line shape its runtime prints, not
    /// anywhere in the output.
    #[test]
    fn a_marker_counts_only_in_the_shape_its_runtime_prints() {
        for output in [
            "note: cannot allocate memory",
            "warning: Resource temporarily unavailable",
            "something says: failed to create new os thread",
        ] {
            assert!(
                matches!(
                    CompileOutcome::of(&step(false, exited(1, output)), &[]),
                    CompileOutcome::Rejected { .. }
                ),
                "{output}"
            );
        }
        for output in [
            "[0.028s][warning][os,thread] Failed to start thread \"Unknown thread\" - pthread_create failed (EAGAIN) for attributes: stacksize: 1024k\n#\n# There is insufficient memory for the Java Runtime Environment to continue.",
            "Exception in thread \"main\" java.lang.OutOfMemoryError: unable to create native thread: possibly out of memory",
            "g++: fatal error: cannot fork: Resource temporarily unavailable\ncompilation terminated.",
            "gcc: fatal error: vfork: Resource temporarily unavailable",
        ] {
            assert!(
                matches!(
                    CompileOutcome::of(&step(false, exited(1, output)), &[]),
                    CompileOutcome::Fault { .. }
                ),
                "{output}"
            );
        }
    }

    /// The compiler (rustc, fpc, a Python byte-compile) is the process the
    /// memory limit kills, so a source that makes it blow its memory asks
    /// more than a compile may take, on every attempt alike.
    #[test]
    fn a_compile_killed_for_memory_is_rejected() {
        let oom = ExecutionResult {
            cg_oom_killed: true,
            ..signaled_like_sigkill()
        };
        assert!(matches!(
            CompileOutcome::of(&step(false, oom), &[]),
            CompileOutcome::Rejected { .. }
        ));
    }

    fn signaled_like_sigkill() -> ExecutionResult {
        ExecutionResult {
            signal: Some(9),
            status: "SG".into(),
            sandbox_status: SandboxStatus::Signaled,
            ..Default::default()
        }
    }
}
