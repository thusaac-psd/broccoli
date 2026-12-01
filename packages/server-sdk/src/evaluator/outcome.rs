//! How a sandbox step ended, classified once for every evaluator.
//!
//! An evaluator turns each of its steps into a verdict through
//! [`CompileOutcome`] or [`RunOutcome`], so whose fault an ending is (the
//! submission's, which stands, or the platform's, which is judged again)
//! follows one rule whatever the evaluator.

use crate::types::{ExecutionResult, SandboxStatus, StartFailureFinding, TaskExecutionResult};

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
    /// start (its output reads so by its language's signs, and the worker's
    /// probe compile with the same toolchain failed too), or exited non-zero
    /// without a word. The platform is at fault and judges it again.
    Fault { reason: String },
}

impl CompileOutcome {
    /// Classify a compile step's result.
    pub fn of(step: &TaskExecutionResult) -> Self {
        Self::classify(step.success, &step.sandbox_result)
    }

    /// Classify a compile that ended as `sandbox`, `success` saying whether
    /// the worker counted the step as passed.
    pub fn classify(success: bool, sandbox: &ExecutionResult) -> Self {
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
                    // Output its toolchain's signs read as a failure to
                    // start counts only when the worker's probe, a trivial
                    // compile with the same toolchain and limits, failed
                    // too: otherwise the failure depends on the source.
                    Some(output) => match &sandbox.start_failure {
                        Some(StartFailureFinding::ProbeFailed) => Self::Fault {
                            reason: format!("compilation could not run: {output}"),
                        },
                        Some(StartFailureFinding::Unchecked { reason }) => Self::Fault {
                            reason: format!(
                                "compilation may not have run, and the worker could not \
                                 check ({reason}): {output}"
                            ),
                        },
                        Some(StartFailureFinding::ProbeCompiled | StartFailureFinding::NoProbe)
                        | None => Self::Rejected {
                            diagnostics: output.to_string(),
                        },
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
        let outcome =
            CompileOutcome::of(&step(false, exited(1, "main.cpp:1: error: expected ';'")));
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
            CompileOutcome::of(&step(false, on_stdout)),
            CompileOutcome::Rejected { .. }
        ));
    }

    #[test]
    fn a_compile_the_platform_broke_is_a_fault() {
        let silent = exited(1, "");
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
        for sandbox in [silent, internal, starved] {
            assert!(
                matches!(
                    CompileOutcome::of(&step(false, sandbox.clone())),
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
                CompileOutcome::of(&step(false, out_of_cpu)),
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
                    CompileOutcome::of(&step(false, exited(code, stderr))),
                    CompileOutcome::Fault { .. }
                ),
                "exit {code}"
            );
        }
    }

    #[test]
    fn a_cached_compile_compiled() {
        assert_eq!(
            CompileOutcome::of(&step(true, ExecutionResult::default())),
            CompileOutcome::Compiled
        );
        assert_eq!(
            CompileOutcome::of(&step(true, exited(0, "warning: x"))),
            CompileOutcome::Compiled
        );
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

    fn failed_with(found: Option<StartFailureFinding>) -> CompileOutcome {
        let sandbox = ExecutionResult {
            start_failure: found,
            ..exited(1, "toolchain: cannot start")
        };
        CompileOutcome::of(&step(false, sandbox))
    }

    /// Output that reads as the toolchain failing to start is the platform's
    /// fault only when the worker's probe failed too, or the worker could not
    /// check: a probe that compiled shows the failure depends on the source.
    #[test]
    fn a_failure_to_start_counts_only_when_the_worker_confirmed_it() {
        for found in [
            StartFailureFinding::ProbeFailed,
            StartFailureFinding::Unchecked {
                reason: "the probe could not be run".into(),
            },
        ] {
            assert!(
                matches!(
                    failed_with(Some(found.clone())),
                    CompileOutcome::Fault { .. }
                ),
                "{found:?}"
            );
        }
        for found in [
            Some(StartFailureFinding::ProbeCompiled),
            Some(StartFailureFinding::NoProbe),
            None,
        ] {
            assert_eq!(
                failed_with(found.clone()),
                CompileOutcome::Rejected {
                    diagnostics: "toolchain: cannot start".into()
                },
                "{found:?}"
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
            CompileOutcome::of(&step(false, oom)),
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
