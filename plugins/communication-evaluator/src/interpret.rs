use broccoli_server_sdk::evaluator::{CompileOutcome, RunOutcome, testlib};

use crate::config::ManagerProtocol;
use broccoli_server_sdk::types::{
    OperationResult, SandboxStatus, StartFailureSigns, TaskExecutionResult, TestCaseVerdict,
    Verdict,
};

/// Interpret the communication operation result into a TestCaseVerdict, for
/// contestants each limited to `time_limit_ms` of their own CPU time.
/// `contestant_signs` and `manager_signs` are the start-failure signs of the
/// toolchains that compile each (see [`CompileOutcome::of`]).
pub fn interpret_result(
    test_case_id: i32,
    result: &OperationResult,
    num_processes: usize,
    protocol: ManagerProtocol,
    time_limit_ms: i32,
    contestant_signs: &StartFailureSigns,
    manager_signs: &StartFailureSigns,
) -> TestCaseVerdict {
    if result.is_cancelled_by_host() {
        return TestCaseVerdict {
            test_case_id,
            verdict: Verdict::Cancelled,
            score: 0.0,
            time_used_ms: None,
            memory_used_kb: None,
            message: result.error.clone(),
            stdout: None,
            stderr: None,
            problem_failure: None,
        };
    }

    // Operation-level failure with no results
    if !result.success && result.task_results.is_empty() {
        return TestCaseVerdict {
            test_case_id,
            verdict: Verdict::SystemError,
            score: 0.0,
            time_used_ms: None,
            memory_used_kb: None,
            message: result.error.clone().or(Some("Operation failed".into())),
            stdout: None,
            stderr: None,
            problem_failure: None,
        };
    }

    if let Some(compile_mgr) = result.task_results.get("compile_manager") {
        match CompileOutcome::of(compile_mgr, || Ok(manager_signs.clone())) {
            CompileOutcome::Compiled => {}
            // The compiler rejected the problem's manager: every attempt
            // fails alike, so the failure stands.
            CompileOutcome::Rejected { diagnostics } => {
                let failure = truncate(&diagnostics, "Manager compilation failed");
                return TestCaseVerdict {
                    problem_failure: Some(failure.clone()),
                    ..without_run(test_case_id, Verdict::SystemError, failure)
                };
            }
            CompileOutcome::Fault { reason } => {
                return without_run(
                    test_case_id,
                    Verdict::SystemError,
                    format!("Manager: {}", truncate(&reason, "compilation failed")),
                );
            }
        }
    }

    for i in 0..num_processes {
        let Some(compile) = result.task_results.get(&format!("compile_contestant_{i}")) else {
            continue;
        };
        match CompileOutcome::of(compile, || Ok(contestant_signs.clone())) {
            CompileOutcome::Compiled => {}
            CompileOutcome::Rejected { diagnostics } => {
                return without_run(
                    test_case_id,
                    Verdict::CompileError,
                    truncate(&diagnostics, "Compilation failed"),
                );
            }
            CompileOutcome::Fault { reason } => {
                return without_run(
                    test_case_id,
                    Verdict::SystemError,
                    format!(
                        "Contestant {i}: {}",
                        truncate(&reason, "compilation failed")
                    ),
                );
            }
        }
    }

    let mut contestants = Vec::with_capacity(num_processes);
    for i in 0..num_processes {
        let step_id = format!("run_contestant_{i}");
        let Some(run) = result.task_results.get(&step_id) else {
            return without_run(
                test_case_id,
                Verdict::SystemError,
                format!("Missing expected step '{step_id}' in operation result"),
            );
        };
        contestants.push(run);
    }
    let Some(manager) = result.task_results.get("run_manager") else {
        return without_run(
            test_case_id,
            Verdict::SystemError,
            "Manager run step missing".to_string(),
        );
    };
    let usage = Usage::of(&contestants);
    let outcome = |verdict: Verdict, message: String| TestCaseVerdict {
        test_case_id,
        verdict,
        score: 0.0,
        time_used_ms: usage.time_ms,
        memory_used_kb: usage.memory_kb,
        message: Some(message),
        stdout: None,
        stderr: None,
        problem_failure: None,
    };

    // What the sandbox failed around says nothing about the submission or
    // the problem: the platform judges it again.
    for (i, run) in contestants.iter().enumerate() {
        match RunOutcome::of(run) {
            RunOutcome::SandboxFault => {
                return outcome(
                    Verdict::SystemError,
                    format!(
                        "Contestant {i}: {}",
                        truncate(
                            &run.sandbox_result.message,
                            "the sandbox reported an internal error"
                        )
                    ),
                );
            }
            RunOutcome::NotRun => {
                return outcome(
                    Verdict::SystemError,
                    format!("Contestant {i} run step was skipped"),
                );
            }
            _ => {}
        }
    }

    // A contestant that ran out of wall-clock time while the manager spent
    // at least as long on its own CPU waited on a manager too slow for the
    // problem's limits: every attempt fails alike.
    if let Some(i) = contestants.iter().position(|run| {
        run.sandbox_result.sandbox_status == SandboxStatus::WallTimedOut
            && manager.sandbox_result.time_used >= run.sandbox_result.wall_time_used
    }) {
        let failure = format!(
            "The manager spent {:.3} s of CPU time, past contestant {i}'s wall-clock limit",
            manager.sandbox_result.time_used
        );
        return TestCaseVerdict {
            problem_failure: Some(failure.clone()),
            ..outcome(Verdict::SystemError, failure)
        };
    }

    // The worker keeps the manager's ends of the channels open until every
    // contestant has ended or been stopped, so nothing a contestant did
    // after the manager ended was caused by it: a contestant's own failure
    // always counts, whatever the manager made of the interaction, and one
    // stopped within its time defers to the manager.
    let own_failure = contestants.iter().enumerate().find_map(|(i, run)| {
        contestant_failure(i, run, time_limit_ms).map(|(verdict, message)| TestCaseVerdict {
            stderr: opt_nonempty(&run.sandbox_result.stderr),
            ..outcome(verdict, message)
        })
    });

    match manager_outcome(manager, protocol) {
        ManagerOutcome::Decided(decision) => own_failure.unwrap_or(TestCaseVerdict {
            test_case_id,
            time_used_ms: usage.time_ms,
            memory_used_kb: usage.memory_kb,
            ..decision
        }),
        // The manager wrote to contestants that had all gone: they left
        // before the interaction was over.
        ManagerOutcome::Left => own_failure.unwrap_or_else(|| {
            outcome(
                Verdict::WrongAnswer,
                "The contestant exited before the interaction was over".into(),
            )
        }),
        // Killed from outside, by nothing of its own: judged again.
        ManagerOutcome::KilledOutside => outcome(
            Verdict::SystemError,
            "The manager was killed from outside the sandbox".into(),
        ),
        // The manager failed: when a contestant failed on its own first
        // (a manager that asserts on the end of input a crashed contestant
        // left), the contestant's failure is the verdict. Otherwise every
        // attempt fails alike, so the problem's failure stands.
        ManagerOutcome::Failed { failure, detail } => {
            own_failure.unwrap_or_else(|| TestCaseVerdict {
                stderr: opt_nonempty(&manager.sandbox_result.stderr),
                problem_failure: Some(failure.clone()),
                ..outcome(Verdict::SystemError, format!("{failure}: {detail}"))
            })
        }
        ManagerOutcome::SandboxFault(why) => outcome(Verdict::SystemError, why),
    }
}

/// The contestants' resources: their CPU time added up and the most memory
/// any of them used.
struct Usage {
    time_ms: Option<i64>,
    memory_kb: Option<i64>,
}

impl Usage {
    fn of(contestants: &[&TaskExecutionResult]) -> Self {
        let time_s: f64 = contestants
            .iter()
            .map(|run| run.sandbox_result.time_used)
            .sum();
        Self {
            time_ms: time_to_ms(time_s),
            memory_kb: contestants
                .iter()
                .filter_map(|run| run.sandbox_result.memory_used)
                .max()
                .map(i64::from),
        }
    }
}

/// A contestant's own failure, with its verdict: running out of its time or
/// memory, or crashing. A contestant stopped once the manager ended failed
/// only when it had spent more than `time_limit_ms` of CPU time by then; one
/// that exited, or wrote to a channel whose reader had finished, did not
/// fail.
fn contestant_failure(
    i: usize,
    run: &TaskExecutionResult,
    time_limit_ms: i32,
) -> Option<(Verdict, String)> {
    let sandbox = &run.sandbox_result;
    match RunOutcome::of_contestant(run) {
        RunOutcome::Stopped if sandbox.time_used * 1000.0 > f64::from(time_limit_ms) => Some((
            Verdict::TimeLimitExceeded,
            format!("Time limit exceeded (contestant {i})"),
        )),
        RunOutcome::Exited
        | RunOutcome::Stopped
        | RunOutcome::ReaderGone
        | RunOutcome::SandboxFault
        | RunOutcome::NotRun => None,
        RunOutcome::MemoryLimitExceeded => Some((
            Verdict::MemoryLimitExceeded,
            format!(
                "Memory limit exceeded (contestant {i}, {}KB)",
                sandbox.memory_used.unwrap_or(0)
            ),
        )),
        RunOutcome::TimedOut => Some((
            Verdict::TimeLimitExceeded,
            format!("Time limit exceeded (contestant {i})"),
        )),
        // `of_contestant` gives no `KilledOutside`: a contestant's SIGKILL
        // with no limit reached is its own signal.
        RunOutcome::Signaled(_) | RunOutcome::KilledOutside => Some((
            Verdict::RuntimeError,
            format!("Signal received (contestant {i}): {}", sandbox.message),
        )),
        RunOutcome::NonZeroExit(code) => Some((
            Verdict::RuntimeError,
            format!("Runtime error (contestant {i}, exit code: {code})"),
        )),
    }
}

/// What the manager's run came to.
enum ManagerOutcome {
    /// It ran to its end and gave a verdict: the score a CMS manager printed,
    /// or a testlib interactor's exit code. Its message is what it wrote to
    /// stderr; its own output is never shown as the contestant's.
    Decided(TestCaseVerdict),
    /// It died of SIGPIPE writing to contestants that had all gone.
    Left,
    /// SIGKILL with none of its own limits reached: something outside the
    /// sandbox killed it, the OOM killer of the machine or an operator.
    KilledOutside,
    /// It failed on its own: crashed, exited non-zero, gave no score, or ran
    /// out of its own time or memory (it outlives every contestant,
    /// `config::manager_limits`, so it was not left waiting on one).
    Failed { failure: String, detail: String },
    /// The sandbox failed around it, or it never ran.
    SandboxFault(String),
}

fn manager_outcome(manager: &TaskExecutionResult, protocol: ManagerProtocol) -> ManagerOutcome {
    let sandbox = &manager.sandbox_result;
    let detail = || truncate(&sandbox.stderr, "manager error");
    let failed = |failure: String| ManagerOutcome::Failed {
        failure,
        detail: detail(),
    };
    let decided = |verdict: Verdict, score: f64, message: Option<String>| {
        ManagerOutcome::Decided(TestCaseVerdict {
            test_case_id: 0,
            verdict,
            score,
            time_used_ms: None,
            memory_used_kb: None,
            message,
            stdout: None,
            stderr: None,
            problem_failure: None,
        })
    };
    let interactor = |code: i32| {
        let verdict = testlib::verdict_of_exit(code, &sandbox.stderr);
        match verdict.checker_failure {
            Some(failure) => failed(failure),
            None => decided(verdict.verdict, verdict.score, verdict.message),
        }
    };
    match RunOutcome::of(manager) {
        RunOutcome::Exited if protocol == ManagerProtocol::Testlib => interactor(0),
        RunOutcome::NonZeroExit(code) if protocol == ManagerProtocol::Testlib => interactor(code),
        RunOutcome::Exited => {
            let score = sandbox.stdout.lines().next().unwrap_or("").trim();
            match score.parse::<f64>() {
                Ok(score) if score.is_finite() => {
                    let score = score.clamp(0.0, 1.0);
                    let verdict = if score >= 1.0 {
                        Verdict::Accepted
                    } else {
                        Verdict::WrongAnswer
                    };
                    let message = sandbox.stderr.trim();
                    decided(
                        verdict,
                        score,
                        (!message.is_empty()).then(|| truncate(message, "")),
                    )
                }
                _ => failed(format!("Manager stdout is not a valid score: '{score}'")),
            }
        }
        RunOutcome::ReaderGone => ManagerOutcome::Left,
        RunOutcome::KilledOutside => ManagerOutcome::KilledOutside,
        RunOutcome::NonZeroExit(code) => failed(format!("Manager exited with code {code}")),
        RunOutcome::Signaled(signal) => failed(match signal {
            Some(n) => format!("Manager was terminated by signal {n}"),
            None => "Manager was terminated by a signal".to_string(),
        }),
        RunOutcome::TimedOut => failed("Manager timed out".to_string()),
        RunOutcome::MemoryLimitExceeded => failed("Manager exceeded its memory limit".to_string()),
        RunOutcome::SandboxFault => ManagerOutcome::SandboxFault(format!(
            "Manager sandbox reported an internal error: {}",
            detail()
        )),
        RunOutcome::NotRun => {
            ManagerOutcome::SandboxFault("Manager run step was skipped".to_string())
        }
        // The manager is the arbiter, which nothing stops.
        RunOutcome::Stopped => {
            ManagerOutcome::SandboxFault("Manager was stopped by the worker".to_string())
        }
    }
}

/// A verdict for a case whose contestants never ran.
fn without_run(test_case_id: i32, verdict: Verdict, message: String) -> TestCaseVerdict {
    TestCaseVerdict {
        test_case_id,
        verdict,
        score: 0.0,
        time_used_ms: None,
        memory_used_kb: None,
        message: Some(message),
        stdout: None,
        stderr: None,
        problem_failure: None,
    }
}

fn time_to_ms(secs: f64) -> Option<i64> {
    if secs >= 0.0 && secs.is_finite() && secs < (i64::MAX as f64 / 1000.0) {
        Some((secs * 1000.0) as i64)
    } else {
        None
    }
}

fn opt_nonempty(s: &str) -> Option<String> {
    if s.is_empty() {
        None
    } else {
        Some(s.to_string())
    }
}

fn truncate(s: &str, fallback: &str) -> String {
    if s.is_empty() {
        return fallback.to_string();
    }
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(4096).collect();
    if chars.next().is_some() {
        format!("{head}... (truncated)")
    } else {
        head
    }
}

#[cfg(test)]
mod tests {
    /// POSIX signal number for SIGPIPE.
    const SIGPIPE: i32 = 13;
    use super::*;
    use broccoli_server_sdk::types::{ExecutionResult, SandboxStatus, TaskExecutionResult};
    use std::collections::HashMap;

    const MEM_LIMIT: u32 = 262_144; // 256 MB

    fn no_signs() -> StartFailureSigns {
        StartFailureSigns::default()
    }

    fn ok_sandbox(exit_code: i32, time: f64, memory: u32) -> ExecutionResult {
        ExecutionResult {
            exit_code: Some(exit_code),
            time_used: time,
            wall_time_used: time * 2.0,
            memory_used: Some(memory),
            status: if exit_code == 0 {
                "OK".to_string()
            } else {
                "RE".to_string()
            },
            sandbox_status: if exit_code == 0 {
                SandboxStatus::Ok
            } else {
                SandboxStatus::NonZeroExit
            },
            ..Default::default()
        }
    }

    fn task_result(
        id: &str,
        success: bool,
        sandbox: ExecutionResult,
    ) -> (String, TaskExecutionResult) {
        (
            id.to_string(),
            TaskExecutionResult {
                task_id: id.to_string(),
                success,
                sandbox_result: sandbox,
                collected_outputs: HashMap::new(),
            },
        )
    }

    fn mgr_result(score: &str, message: &str) -> ExecutionResult {
        ExecutionResult {
            exit_code: Some(0),
            time_used: 0.5,
            wall_time_used: 1.0,
            memory_used: Some(4096),
            status: "OK".to_string(),
            sandbox_status: SandboxStatus::Ok,
            stdout: score.to_string(),
            stderr: message.to_string(),
            ..Default::default()
        }
    }

    fn operation(tasks: Vec<(String, TaskExecutionResult)>) -> OperationResult {
        OperationResult {
            success: true,
            task_results: HashMap::from_iter(tasks),
            error: None,
        }
    }

    /// An operation whose manager compile ended as `sandbox`.
    fn manager_build(success: bool, sandbox: ExecutionResult) -> OperationResult {
        operation(vec![task_result("compile_manager", success, sandbox)])
    }

    /// An operation whose contestant exited 0 and whose manager ran as
    /// `sandbox`.
    fn manager_run(success: bool, sandbox: ExecutionResult) -> OperationResult {
        operation(vec![
            task_result("compile_manager", true, ok_sandbox(0, 1.0, 8192)),
            task_result("compile_contestant_0", true, ok_sandbox(0, 1.0, 8192)),
            task_result("run_contestant_0", true, ok_sandbox(0, 0.3, 2048)),
            task_result("run_manager", success, sandbox),
        ])
    }

    /// A testlib interactor's exit code is its verdict, by testlib's own
    /// codes: 0 accepts, 1 rejects, 7 gives the `points` it names; whatever
    /// it writes to stderr is the message, and a stdout of its own is the
    /// contestant's channel, never a score.
    #[test]
    fn a_testlib_interactor_says_its_verdict_by_its_exit_code() {
        let interactor = |code: i32, stderr: &str| {
            let status = if code == 0 {
                SandboxStatus::Ok
            } else {
                SandboxStatus::NonZeroExit
            };
            let result = manager_run(
                code == 0,
                ExecutionResult {
                    exit_code: Some(code),
                    status: if code == 0 { "OK" } else { "RE" }.to_string(),
                    sandbox_status: status,
                    stderr: stderr.to_string(),
                    ..Default::default()
                },
            );
            interpret_result(
                42,
                &result,
                1,
                ManagerProtocol::Testlib,
                1000,
                &no_signs(),
                &no_signs(),
            )
        };
        let ok = interactor(0, "ok 20 queries\n");
        assert_eq!((ok.verdict, ok.score), (Verdict::Accepted, 1.0));
        let wa = interactor(1, "wrong answer the answer 3 is wrong\n");
        assert_eq!((wa.verdict, wa.score), (Verdict::WrongAnswer, 0.0));
        assert!(wa.message.unwrap().contains("answer 3 is wrong"));
        let half = interactor(7, "points 0.5 twice the queries\n");
        assert_eq!((half.verdict, half.score), (Verdict::WrongAnswer, 0.5));
        let failed = interactor(3, "FAIL the test is broken\n");
        assert_eq!(failed.verdict, Verdict::SystemError);
        // The same exit codes mean a crash under the CMS protocol.
        let cms = interpret_result(
            42,
            &manager_run(false, ended(SandboxStatus::NonZeroExit, Some(1), "")),
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert!(cms.problem_failure.is_some(), "{cms:?}");
    }

    fn ended(
        sandbox_status: SandboxStatus,
        exit_code: Option<i32>,
        stderr: &str,
    ) -> ExecutionResult {
        ExecutionResult {
            exit_code,
            status: "XX".to_string(),
            sandbox_status,
            stderr: stderr.to_string(),
            ..Default::default()
        }
    }

    /// The problem is at fault (`problem_failure`, which stands) only for a
    /// failure every attempt repeats and no contestant can cause: the
    /// manager's compiler rejecting its source or spending its whole CPU
    /// time on it, or the manager exiting non-zero or dying of its own
    /// signal. A compile or run the platform broke (a sandbox fault, a killed
    /// compiler or one the host starved of a CPU, a step that never ran) is
    /// judged again.
    #[test]
    fn only_the_managers_own_failure_is_the_problems_fault() {
        let rejected = manager_build(
            false,
            ended(
                SandboxStatus::NonZeroExit,
                Some(1),
                "manager.cpp:3: error: expected ';'",
            ),
        );
        let verdict = interpret_result(
            42,
            &rejected,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::SystemError);
        assert!(
            verdict
                .problem_failure
                .as_deref()
                .is_some_and(|f| f.contains("expected ';'")),
            "{verdict:?}"
        );

        for (name, success, sandbox) in [
            (
                "silent non-zero compile",
                false,
                ended(SandboxStatus::NonZeroExit, Some(1), ""),
            ),
            (
                "compile sandbox fault",
                false,
                ended(SandboxStatus::InternalError, Some(1), "box clobbered"),
            ),
            (
                "compiler killed",
                false,
                ended(SandboxStatus::Signaled, None, ""),
            ),
            (
                "compiler starved of a CPU",
                false,
                ended(SandboxStatus::WallTimedOut, None, ""),
            ),
            (
                "compiler could not fork",
                false,
                ended(
                    SandboxStatus::NonZeroExit,
                    Some(1),
                    "g++: fatal error: cannot fork: Resource temporarily unavailable",
                ),
            ),
        ] {
            let gcc = StartFailureSigns {
                signs: vec![
                    "g++: fatal error: cannot fork: Resource temporarily unavailable".into(),
                ],
                ..StartFailureSigns::default()
            };
            let verdict = interpret_result(
                42,
                &manager_build(success, sandbox),
                1,
                ManagerProtocol::Cms,
                1000,
                &no_signs(),
                &gcc,
            );
            assert_eq!(verdict.verdict, Verdict::SystemError, "{name}");
            assert_eq!(verdict.problem_failure, None, "{name}: {verdict:?}");
        }

        let out_of_cpu = interpret_result(
            42,
            &manager_build(false, ended(SandboxStatus::TimedOut, None, "")),
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(out_of_cpu.verdict, Verdict::SystemError);
        assert!(out_of_cpu.problem_failure.is_some(), "{out_of_cpu:?}");

        let exited = interpret_result(
            42,
            &manager_run(
                false,
                ended(SandboxStatus::NonZeroExit, Some(3), "assertion failed"),
            ),
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(exited.verdict, Verdict::SystemError);
        assert_eq!(
            exited.problem_failure.as_deref(),
            Some("Manager exited with code 3")
        );

        let garbled = interpret_result(
            42,
            &manager_run(true, mgr_result("abc\n", "")),
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(garbled.verdict, Verdict::SystemError);
        assert!(
            garbled
                .problem_failure
                .as_deref()
                .is_some_and(|f| f.contains("'abc'")),
            "a manager that exits 0 without a score fails every attempt alike: {garbled:?}"
        );

        let crashed = interpret_result(
            42,
            &manager_run(false, signal_sandbox(11)),
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(crashed.verdict, Verdict::SystemError);
        assert_eq!(
            crashed.problem_failure.as_deref(),
            Some("Manager was terminated by signal 11")
        );

        for (name, success, sandbox) in [
            (
                "run sandbox fault",
                false,
                ended(SandboxStatus::InternalError, None, "cgroup gone"),
            ),
            (
                "run never ran",
                false,
                ended(SandboxStatus::Unknown, None, ""),
            ),
        ] {
            let verdict = interpret_result(
                42,
                &manager_run(success, sandbox),
                1,
                ManagerProtocol::Cms,
                1000,
                &no_signs(),
                &no_signs(),
            );
            assert_eq!(verdict.verdict, Verdict::SystemError, "{name}");
            assert_eq!(verdict.problem_failure, None, "{name}: {verdict:?}");
        }

        // Out of time or memory once its contestants have finished, the
        // manager failed on its own: it outlives every contestant, so it was
        // not left waiting on one, and every attempt repeats the failure.
        let out_of_memory = ExecutionResult {
            cg_oom_killed: true,
            ..ended(SandboxStatus::Signaled, None, "")
        };
        for (name, sandbox) in [
            ("run timed out", ended(SandboxStatus::TimedOut, None, "")),
            ("run out of memory", out_of_memory),
        ] {
            let verdict = interpret_result(
                42,
                &manager_run(false, sandbox),
                1,
                ManagerProtocol::Cms,
                1000,
                &no_signs(),
                &no_signs(),
            );
            assert_eq!(verdict.verdict, Verdict::SystemError, "{name}");
            assert!(verdict.problem_failure.is_some(), "{name}: {verdict:?}");
        }

        let lost = OperationResult {
            success: false,
            task_results: HashMap::new(),
            error: Some("worker gone".into()),
        };
        let verdict = interpret_result(
            42,
            &lost,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::SystemError);
        assert_eq!(verdict.problem_failure, None, "the platform's failure");
    }

    /// Timing never decides whose fault a manager's failure is: contestants
    /// normally exit before the manager scores. The manager's own failure
    /// (a non-zero exit, its own signal, a missing or invalid score) is the
    /// problem's and stands, however early the contestant left. The
    /// contestant is at fault only on protocol evidence: the manager died
    /// of SIGPIPE writing to a contestant that had exited, or it scored the
    /// short interaction itself.
    #[test]
    fn a_managers_own_failure_stands_however_early_the_contestant_left() {
        let contestant = |wall: f64| ExecutionResult {
            wall_time_used: wall,
            ..ok_sandbox(0, 0.1, 2048)
        };
        let manager = |sandbox: ExecutionResult| ExecutionResult {
            wall_time_used: 0.5,
            ..sandbox
        };
        let signaled = |signal: i32| ExecutionResult {
            signal: Some(signal),
            reader_finished: signal == SIGPIPE,
            ..ended(SandboxStatus::Signaled, None, "")
        };
        const SIGFPE: i32 = 8;
        const SIGABRT: i32 = 6;
        let case = |contestant_wall: f64, mgr: ExecutionResult| {
            interpret_result(
                42,
                &operation(vec![
                    task_result("compile_manager", true, ok_sandbox(0, 1.0, 8192)),
                    task_result("compile_contestant_0", true, ok_sandbox(0, 1.0, 8192)),
                    task_result("run_contestant_0", true, contestant(contestant_wall)),
                    task_result("run_manager", true, manager(mgr)),
                ]),
                1,
                ManagerProtocol::Cms,
                1000,
                &no_signs(),
                &no_signs(),
            )
        };
        enum Expect {
            ProblemFailure,
            WrongAnswer,
            Accepted,
        }
        for (name, contestant_wall, mgr, expect) in [
            (
                "prints AC",
                0.2,
                mgr_result("AC\n", ""),
                Expect::ProblemFailure,
            ),
            (
                "prints no score",
                0.2,
                mgr_result("", ""),
                Expect::ProblemFailure,
            ),
            (
                "SIGFPE while scoring",
                0.2,
                signaled(SIGFPE),
                Expect::ProblemFailure,
            ),
            ("aborts", 0.2, signaled(SIGABRT), Expect::ProblemFailure),
            (
                "exits 3",
                0.2,
                ended(SandboxStatus::NonZeroExit, Some(3), "assertion failed"),
                Expect::ProblemFailure,
            ),
            (
                "exits 3 while the contestant ran",
                0.9,
                ended(SandboxStatus::NonZeroExit, Some(3), ""),
                Expect::ProblemFailure,
            ),
            (
                "SIGPIPE writing to the contestant",
                0.2,
                signaled(SIGPIPE),
                Expect::WrongAnswer,
            ),
            (
                "scores the short read 0",
                0.2,
                mgr_result("0\n", "too few answers"),
                Expect::WrongAnswer,
            ),
            (
                "scores the interaction 1",
                0.2,
                mgr_result("1\n", ""),
                Expect::Accepted,
            ),
        ] {
            let verdict = case(contestant_wall, mgr);
            match expect {
                Expect::ProblemFailure => {
                    assert_eq!(verdict.verdict, Verdict::SystemError, "{name}: {verdict:?}");
                    assert!(verdict.problem_failure.is_some(), "{name}: {verdict:?}");
                }
                Expect::WrongAnswer => {
                    assert_eq!(verdict.verdict, Verdict::WrongAnswer, "{name}: {verdict:?}");
                    assert_eq!(verdict.problem_failure, None, "{name}");
                }
                Expect::Accepted => {
                    assert_eq!(verdict.verdict, Verdict::Accepted, "{name}: {verdict:?}");
                }
            }
        }
    }

    /// A manager killed by SIGPIPE wrote to a contestant that had already
    /// left: every contestant exited before the interaction was over, which
    /// is the submission's failure, not the problem's.
    #[test]
    fn a_manager_writing_to_a_contestant_that_left_is_the_contestants_failure() {
        let verdict = interpret_result(
            42,
            &manager_run(false, signal_sandbox(SIGPIPE)),
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::WrongAnswer, "{verdict:?}");
        assert_eq!(verdict.score, 0.0);
        assert_eq!(verdict.problem_failure, None);
    }

    /// When the contestant died of SIGPIPE too, on a channel whose reader had
    /// finished, nothing failed on its own and the manager wrote to a
    /// contestant that had gone: every attempt repeats it, a wrong answer.
    #[test]
    fn a_manager_and_contestant_both_dying_of_sigpipe_is_a_wrong_answer() {
        let verdict = interpret_result(
            42,
            &operation(vec![
                task_result("compile_contestant_0", true, ok_sandbox(0, 1.0, 8192)),
                task_result("run_contestant_0", false, signal_sandbox(SIGPIPE)),
                task_result("run_manager", false, signal_sandbox(SIGPIPE)),
            ]),
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::WrongAnswer, "{verdict:?}");
        assert_eq!(verdict.problem_failure, None);
    }

    #[test]
    fn accepted_when_score_is_1() {
        let result = OperationResult {
            success: true,
            task_results: HashMap::from([
                task_result("compile_manager", true, ok_sandbox(0, 1.0, 8192)),
                task_result("compile_contestant_0", true, ok_sandbox(0, 1.0, 8192)),
                task_result("run_manager", true, mgr_result("1.0\n", "Correct\n")),
                task_result("run_contestant_0", true, ok_sandbox(0, 0.5, 4096)),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::Accepted);
        assert_eq!(verdict.score, 1.0);
        assert_eq!(verdict.message, Some("Correct".into()));
    }

    /// A manager's message is capped like every other text a verdict
    /// carries.
    #[test]
    fn a_long_manager_message_is_truncated() {
        let message = "x".repeat(10_000);
        let result = manager_run(true, mgr_result("1\n", &message));

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );

        let shown = verdict.message.expect("the message is kept");
        assert!(
            shown.chars().count() < 4200,
            "{} chars",
            shown.chars().count()
        );
        assert!(shown.ends_with("... (truncated)"), "{shown}");
    }

    #[test]
    fn partial_score_when_between_0_and_1() {
        let result = OperationResult {
            success: true,
            task_results: HashMap::from([
                task_result("run_manager", true, mgr_result("0.75\n", "Partial\n")),
                task_result("run_contestant_0", true, ok_sandbox(0, 0.3, 2048)),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::WrongAnswer);
        assert_eq!(verdict.score, 0.75);
    }

    #[test]
    fn wrong_answer_when_score_is_0() {
        let result = OperationResult {
            success: true,
            task_results: HashMap::from([
                task_result("run_manager", true, mgr_result("0.0\n", "Wrong\n")),
                task_result("run_contestant_0", true, ok_sandbox(0, 0.2, 1024)),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::WrongAnswer);
        assert_eq!(verdict.score, 0.0);
    }

    #[test]
    fn contestant_tle() {
        let mut tle_sandbox = ok_sandbox(0, 2.0, 4096);
        tle_sandbox.killed = true;
        tle_sandbox.status = "TO".to_string();
        tle_sandbox.sandbox_status = SandboxStatus::TimedOut;
        tle_sandbox.exit_code = None;

        let result = OperationResult {
            success: false,
            task_results: HashMap::from([
                task_result("run_manager", true, mgr_result("0.0", "")),
                task_result("run_contestant_0", false, tle_sandbox),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::TimeLimitExceeded);
    }

    #[test]
    fn contestant_killed_by_the_oom_killer_exceeded_memory() {
        let mut mle_sandbox = ok_sandbox(0, 0.5, MEM_LIMIT);
        mle_sandbox.killed = true;
        mle_sandbox.cg_oom_killed = true;
        mle_sandbox.exit_code = None;
        mle_sandbox.status = "SG".to_string();
        mle_sandbox.sandbox_status = SandboxStatus::Signaled;

        let result = OperationResult {
            success: false,
            task_results: HashMap::from([
                task_result("run_manager", true, mgr_result("0.0", "")),
                task_result("run_contestant_0", false, mle_sandbox),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::MemoryLimitExceeded);
    }

    /// A worker that lost a contestant's run (isolate `XX`, a step it could
    /// not collect) says nothing about the solution: judged again, never a
    /// runtime error.
    #[test]
    fn contestant_sandbox_internal_error_is_system_error() {
        let lost = ExecutionResult {
            exit_code: Some(1),
            status: "XX".to_string(),
            sandbox_status: SandboxStatus::InternalError,
            message: "box clobbered".to_string(),
            ..Default::default()
        };
        let result = OperationResult {
            success: false,
            task_results: HashMap::from([
                task_result("run_manager", true, mgr_result("1.0", "")),
                task_result("run_contestant_0", false, lost),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::SystemError);
    }

    #[test]
    fn contestant_runtime_error() {
        let result = OperationResult {
            success: false,
            task_results: HashMap::from([
                task_result("run_manager", true, mgr_result("0.0", "")),
                task_result("run_contestant_0", false, ok_sandbox(11, 0.1, 2048)),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::RuntimeError);
    }

    fn signal_sandbox(signal: i32) -> ExecutionResult {
        ExecutionResult {
            exit_code: None,
            signal: Some(signal),
            status: "SG".to_string(),
            sandbox_status: SandboxStatus::Signaled,
            time_used: 0.1,
            memory_used: Some(2048),
            reader_finished: signal == SIGPIPE,
            ..Default::default()
        }
    }

    #[test]
    fn contestant_sigpipe_defers_to_manager_accepted() {
        // A correct solution that writes once more after the interactor has
        // decided + closed the pipe gets SIGPIPE. The manager's clean AC must
        // win - reporting RuntimeError here is the classic interactive bug.
        let result = OperationResult {
            success: false,
            task_results: HashMap::from([
                task_result("run_manager", true, mgr_result("1.0\n", "Correct\n")),
                task_result("run_contestant_0", false, signal_sandbox(SIGPIPE)),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::Accepted);
        assert_eq!(verdict.score, 1.0);
    }

    #[test]
    fn contestant_sigpipe_defers_to_manager_wrong_answer() {
        // Interactor decided WA and closed the pipe first; the solution's next
        // write -> SIGPIPE. Verdict must be the manager's WA, not RuntimeError.
        let result = OperationResult {
            success: false,
            task_results: HashMap::from([
                task_result("run_manager", true, mgr_result("0.0\n", "Wrong\n")),
                task_result("run_contestant_0", false, signal_sandbox(SIGPIPE)),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::WrongAnswer);
    }

    #[test]
    fn contestant_non_sigpipe_signal_is_runtime_error() {
        // A genuine crash (SIGSEGV = 11) is still RuntimeError, even when the
        // manager would have produced a score.
        let result = OperationResult {
            success: false,
            task_results: HashMap::from([
                task_result("run_manager", true, mgr_result("1.0\n", "")),
                task_result("run_contestant_0", false, signal_sandbox(11)),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::RuntimeError);
    }

    #[test]
    fn contestant_compile_error() {
        let mut ce = ok_sandbox(1, 1.0, 8192);
        ce.stderr = "error: expected ';'".to_string();

        let result = OperationResult {
            success: false,
            task_results: HashMap::from([
                task_result("compile_manager", true, ok_sandbox(0, 1.0, 8192)),
                task_result("compile_contestant_0", false, ce),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::CompileError);
        assert!(verdict.message.unwrap().contains("expected ';'"));
    }

    #[test]
    fn contestant_compile_nonzero_without_diagnostics_is_system_error() {
        // A contestant Java compile that fails to spawn its VM threads under
        // transient per-uid RLIMIT_NPROC pressure exits non-zero writing nothing.
        // A real compile error always carries diagnostics, so silence is the
        // platform's fault and judged again.
        let mut silent = ok_sandbox(1, 1.0, 8192);
        silent.stderr = String::new();
        silent.stdout = String::new();

        let result = OperationResult {
            success: false,
            task_results: HashMap::from([
                task_result("compile_manager", true, ok_sandbox(0, 1.0, 8192)),
                task_result("compile_contestant_0", false, silent),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::SystemError);
    }

    #[test]
    fn contestant_compile_nonzero_with_diagnostics_is_compile_error() {
        // The real-error path must survive the silent-infra reclassification: any
        // diagnostics present -> terminal CompileError.
        let mut ce = ok_sandbox(1, 1.0, 8192);
        ce.stderr = "error: cannot find symbol".to_string();

        let result = OperationResult {
            success: false,
            task_results: HashMap::from([
                task_result("compile_manager", true, ok_sandbox(0, 1.0, 8192)),
                task_result("compile_contestant_0", false, ce),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::CompileError);
        assert!(verdict.message.unwrap().contains("cannot find symbol"));
    }

    #[test]
    fn contestant_compile_jvm_thread_eagain_is_system_error() {
        // A Java compile that cannot start its VM threads says so instead of
        // diagnosing the source: the platform's fault.
        let mut infra = ok_sandbox(1, 1.0, 8192);
        infra.stderr = "[0.028s][warning][os,thread] Failed to start thread \"Unknown thread\" \
                        - pthread_create failed (EAGAIN)\nError occurred during initialization \
                        of VM\n\
                        java.lang.OutOfMemoryError: unable to create native thread"
            .to_string();

        let result = OperationResult {
            success: false,
            task_results: HashMap::from([
                task_result("compile_manager", true, ok_sandbox(0, 1.0, 8192)),
                task_result("compile_contestant_0", false, infra),
            ]),
            error: None,
        };

        let jvm = StartFailureSigns {
            preamble: vec!["[{name}][warning][os,thread] Failed to start thread {text}".into()],
            signs: vec!["Error occurred during initialization of VM".into()],
            trailers: vec!["java.lang.OutOfMemoryError: unable to create native thread".into()],
        };
        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &jvm,
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::SystemError);
    }

    #[test]
    fn contestant_compile_aborted_without_exit_is_system_error() {
        // A compile killed before it could exit by its wall clock, with CPU
        // time to spare, was starved by the host: even with partial output it
        // is an infra fault, not a source error. One that spent its whole CPU
        // time limit is the source's.
        let compile = |status: SandboxStatus| {
            let mut aborted = ok_sandbox(1, 1.0, 8192);
            aborted.exit_code = None;
            aborted.status = "TO".to_string();
            aborted.sandbox_status = status;
            aborted.stderr = "partial diagnostics before the kill".to_string();
            OperationResult {
                success: false,
                task_results: HashMap::from([
                    task_result("compile_manager", true, ok_sandbox(0, 1.0, 8192)),
                    task_result("compile_contestant_0", false, aborted),
                ]),
                error: None,
            }
        };

        let starved = compile(SandboxStatus::WallTimedOut);
        let verdict = interpret_result(
            42,
            &starved,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::SystemError);
        let out_of_cpu = compile(SandboxStatus::TimedOut);
        let verdict = interpret_result(
            42,
            &out_of_cpu,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::CompileError, "{verdict:?}");
    }

    #[test]
    fn contestant_compile_internal_error_is_system_error() {
        // An isolate-tagged internal error (clobbered box, vanished redirect file)
        // outranks any exit_code and diagnostics -> SystemError. Precedence must
        // match server-sdk: InternalError is checked before exit_code.
        let mut internal = ok_sandbox(1, 1.0, 8192);
        internal.status = "XX".to_string();
        internal.sandbox_status = SandboxStatus::InternalError;
        internal.stderr = "error: looks like a real diagnostic".to_string();

        let result = OperationResult {
            success: false,
            task_results: HashMap::from([
                task_result("compile_manager", true, ok_sandbox(0, 1.0, 8192)),
                task_result("compile_contestant_0", false, internal),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::SystemError);
    }

    #[test]
    fn manager_compile_failure_is_system_error() {
        let mut ce = ok_sandbox(1, 1.0, 8192);
        ce.stderr = "manager.cpp: error".to_string();

        let result = OperationResult {
            success: false,
            task_results: HashMap::from([task_result("compile_manager", false, ce)]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::SystemError);
    }

    #[test]
    fn manager_nonzero_exit_is_system_error() {
        let mut mgr = mgr_result("0.5", "internal error");
        mgr.exit_code = Some(1);
        mgr.status = "RE".to_string();
        mgr.sandbox_status = SandboxStatus::NonZeroExit;

        let result = OperationResult {
            success: false,
            task_results: HashMap::from([
                task_result("run_manager", false, mgr),
                task_result("run_contestant_0", true, ok_sandbox(0, 0.3, 2048)),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::SystemError);
    }

    #[test]
    fn invalid_manager_score_is_system_error() {
        let result = OperationResult {
            success: true,
            task_results: HashMap::from([
                task_result("run_manager", true, mgr_result("not_a_number", "")),
                task_result("run_contestant_0", true, ok_sandbox(0, 0.3, 2048)),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::SystemError);
        assert!(verdict.message.unwrap().contains("not a valid score"));
    }

    #[test]
    fn nan_score_is_system_error() {
        let result = OperationResult {
            success: true,
            task_results: HashMap::from([
                task_result("run_manager", true, mgr_result("NaN", "")),
                task_result("run_contestant_0", true, ok_sandbox(0, 0.3, 2048)),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::SystemError);
        assert!(verdict.message.unwrap().contains("not a valid score"));
    }

    #[test]
    fn inf_score_is_system_error() {
        let result = OperationResult {
            success: true,
            task_results: HashMap::from([
                task_result("run_manager", true, mgr_result("inf", "")),
                task_result("run_contestant_0", true, ok_sandbox(0, 0.3, 2048)),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::SystemError);
    }

    #[test]
    fn n2_aggregates_time_and_memory() {
        let result = OperationResult {
            success: true,
            task_results: HashMap::from([
                task_result("run_manager", true, mgr_result("1.0\n", "")),
                task_result("run_contestant_0", true, ok_sandbox(0, 0.3, 2048)),
                task_result("run_contestant_1", true, ok_sandbox(0, 0.7, 4096)),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            2,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::Accepted);
        // Time = sum: 0.3 + 0.7 = 1.0s = 1000ms
        assert_eq!(verdict.time_used_ms, Some(1000));
        // Memory = max: 4096
        assert_eq!(verdict.memory_used_kb, Some(4096));
    }

    #[test]
    fn score_capped_at_1() {
        let result = OperationResult {
            success: true,
            task_results: HashMap::from([
                task_result("run_manager", true, mgr_result("1.5\n", "")),
                task_result("run_contestant_0", true, ok_sandbox(0, 0.1, 1024)),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::Accepted);
        assert_eq!(verdict.score, 1.0);
    }

    #[test]
    fn negative_score_clamped_to_0() {
        let result = OperationResult {
            success: true,
            task_results: HashMap::from([
                task_result("run_manager", true, mgr_result("-0.5\n", "")),
                task_result("run_contestant_0", true, ok_sandbox(0, 0.1, 1024)),
            ]),
            error: None,
        };

        let verdict = interpret_result(
            42,
            &result,
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(verdict.verdict, Verdict::WrongAnswer);
        assert_eq!(verdict.score, 0.0);
    }

    /// One rule decides every pairing of the manager's outcome with a
    /// contestant's. The worker keeps the manager's channel ends open until
    /// every contestant has ended, so no contestant failure is the manager's
    /// doing: a contestant's own failure always counts, one stopped within
    /// its time or cut off writing defers to the manager, and the verdict
    /// never depends on the order the two ended in.
    #[test]
    fn one_rule_decides_every_pairing_of_manager_and_contestant() {
        let ended = |status: SandboxStatus, exit: Option<i32>, signal: Option<i32>| {
            ExecutionResult {
                exit_code: exit,
                signal,
                status: "XX".into(),
                sandbox_status: status,
                // A SIGPIPE here is always a write to a channel whose
                // reader had finished.
                reader_finished: signal == Some(13),
                wall_time_used: 1.0,
                ..Default::default()
            }
        };
        let manager = |sandbox: ExecutionResult, stdout: &str| ExecutionResult {
            stdout: stdout.into(),
            stderr: "manager says".into(),
            ..sandbox
        };
        let managers: [(&str, ExecutionResult); 7] = [
            (
                "decides AC",
                manager(ended(SandboxStatus::Ok, Some(0), None), "1\n"),
            ),
            (
                "decides WA",
                manager(ended(SandboxStatus::Ok, Some(0), None), "0\n"),
            ),
            (
                "crashes",
                manager(ended(SandboxStatus::Signaled, None, Some(11)), ""),
            ),
            (
                "is killed outside",
                manager(ended(SandboxStatus::Signaled, None, Some(9)), ""),
            ),
            (
                "times out",
                manager(ended(SandboxStatus::TimedOut, None, None), ""),
            ),
            (
                "gives no score",
                manager(ended(SandboxStatus::Ok, Some(0), None), ""),
            ),
            (
                "left",
                manager(ended(SandboxStatus::Signaled, None, Some(SIGPIPE)), ""),
            ),
        ];
        let stopped = ExecutionResult {
            stopped: true,
            ..ended(SandboxStatus::Signaled, None, Some(15))
        };
        let stopped_past_its_limit = ExecutionResult {
            stopped: true,
            time_used: 1.5,
            ..ended(SandboxStatus::Signaled, None, Some(15))
        };
        let contestants: [(&str, ExecutionResult); 9] = [
            ("exits", ended(SandboxStatus::Ok, Some(0), None)),
            ("is stopped", stopped),
            (
                "writes to a finished reader",
                ended(SandboxStatus::Signaled, None, Some(SIGPIPE)),
            ),
            ("crashes", ended(SandboxStatus::NonZeroExit, Some(1), None)),
            (
                "runs out of CPU time",
                ended(SandboxStatus::TimedOut, None, None),
            ),
            (
                "waits past its wall clock on an idle manager",
                ended(SandboxStatus::WallTimedOut, None, None),
            ),
            (
                "runs out of memory",
                ExecutionResult {
                    cg_oom_killed: true,
                    ..ended(SandboxStatus::Signaled, None, Some(9))
                },
            ),
            (
                "kills itself",
                ended(SandboxStatus::Signaled, None, Some(9)),
            ),
            ("is stopped past its time limit", stopped_past_its_limit),
        ];
        // Expected: the verdict, and whether it stands as the problem's
        // failure. "SE" alone is judged again.
        #[rustfmt::skip]
        let expected: [[&str; 9]; 7] = [
            // exits  stopped late   crash  tle    idle   mle    sigkill stopped past
            ["AC",   "AC",   "AC",   "RE",  "TLE", "TLE", "MLE", "RE",  "TLE"], // decides AC
            ["WA",   "WA",   "WA",   "RE",  "TLE", "TLE", "MLE", "RE",  "TLE"], // decides WA
            ["PF",   "PF",   "PF",   "RE",  "TLE", "TLE", "MLE", "RE",  "TLE"], // crashes
            ["SE",   "SE",   "SE",   "SE",  "SE",  "SE",  "SE",  "SE",  "SE"],  // killed outside
            ["PF",   "PF",   "PF",   "RE",  "TLE", "TLE", "MLE", "RE",  "TLE"], // times out
            ["PF",   "PF",   "PF",   "RE",  "TLE", "TLE", "MLE", "RE",  "TLE"], // no score
            ["WA",   "WA",   "WA",   "RE",  "TLE", "TLE", "MLE", "RE",  "TLE"], // left
        ];
        let mut wrong = Vec::new();
        for (m, (manager_name, manager_run)) in managers.iter().enumerate() {
            for (c, (contestant_name, contestant_run)) in contestants.iter().enumerate() {
                let result = operation(vec![
                    task_result("run_contestant_0", false, contestant_run.clone()),
                    task_result("run_manager", false, manager_run.clone()),
                ]);
                let got = interpret_result(
                    42,
                    &result,
                    1,
                    ManagerProtocol::Cms,
                    1000,
                    &no_signs(),
                    &no_signs(),
                );
                let short = match (got.verdict, got.problem_failure.is_some()) {
                    (Verdict::SystemError, true) => "PF",
                    (Verdict::SystemError, false) => "SE",
                    (Verdict::Accepted, _) => "AC",
                    (Verdict::WrongAnswer, _) => "WA",
                    (Verdict::RuntimeError, _) => "RE",
                    (Verdict::TimeLimitExceeded, _) => "TLE",
                    (Verdict::MemoryLimitExceeded, _) => "MLE",
                    _ => "??",
                };
                if short != expected[m][c] {
                    wrong.push(format!(
                        "manager {manager_name}, contestant {contestant_name}: expected {}, got {short} ({:?})",
                        expected[m][c], got.message
                    ));
                }
                // The manager's own output is never shown as the contestant's.
                assert_ne!(got.stdout.as_deref(), Some("1\n"), "{manager_name}");
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// A contestant that ran out of wall-clock time while the manager spent
    /// that long on its own CPU waited on a manager too slow for the
    /// problem: the problem's failure, never the contestant's TLE.
    #[test]
    fn a_contestant_kept_waiting_by_a_busy_manager_is_the_problems_failure() {
        let contestant = ExecutionResult {
            status: "TO".into(),
            sandbox_status: SandboxStatus::WallTimedOut,
            time_used: 0.01,
            wall_time_used: 5.0,
            ..Default::default()
        };
        let manager = ExecutionResult {
            exit_code: Some(0),
            status: "OK".into(),
            sandbox_status: SandboxStatus::Ok,
            time_used: 5.2,
            stdout: "1\n".into(),
            ..Default::default()
        };
        let got = interpret_result(
            42,
            &operation(vec![
                task_result("run_contestant_0", false, contestant),
                task_result("run_manager", true, manager),
            ]),
            1,
            ManagerProtocol::Cms,
            1000,
            &no_signs(),
            &no_signs(),
        );
        assert_eq!(got.verdict, Verdict::SystemError, "{got:?}");
        assert!(got.problem_failure.is_some(), "{got:?}");
    }
}
