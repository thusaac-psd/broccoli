//! How a sandbox step ended, classified once for every evaluator.
//!
//! An evaluator turns each of its steps into a verdict through
//! [`CompileOutcome`] or [`RunOutcome`], so whose fault an ending is (the
//! submission's, which stands, or the platform's, which is judged again)
//! follows one rule whatever the evaluator.

use crate::types::{ExecutionResult, SandboxStatus, StartFailureSigns, TaskExecutionResult};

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
    /// Classify a compile step's result. `signs` reads the compiling
    /// toolchain's [`StartFailureSigns`]; it is called only for a compile
    /// that failed with output, and an error from it leaves the compile to be
    /// judged again.
    pub fn of(
        step: &TaskExecutionResult,
        signs: impl FnOnce() -> Result<StartFailureSigns, String>,
    ) -> Self {
        Self::classify(step.success, &step.sandbox_result, signs)
    }

    /// Classify a compile that ended as `sandbox`, `success` saying whether
    /// the worker counted the step as passed; `signs` as in [`Self::of`].
    pub fn classify(
        success: bool,
        sandbox: &ExecutionResult,
        signs: impl FnOnce() -> Result<StartFailureSigns, String>,
    ) -> Self {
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
                    Some(output) => match signs()
                        .and_then(|signs| compile_output_is_infra_fault(output, &signs))
                    {
                        Ok(true) => Self::Fault {
                            reason: format!("compilation could not run: {output}"),
                        },
                        Ok(false) => Self::Rejected {
                            diagnostics: output.to_string(),
                        },
                        Err(why) => Self::Fault {
                            reason: format!(
                                "the compiler's start-failure signs could not be read ({why}): \
                                 {output}"
                            ),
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

/// Whether a **failed compile step's** captured output says the toolchain
/// could not start, read by its toolchain's `signs` (see
/// [`StartFailureSigns`]): the first non-empty line past the preamble is a
/// sign, every other non-empty line is preamble, a sign or a trailer, and no
/// line names a place in a source file (`main.cpp:3:5: `, `Main.java:3: `,
/// `File "solution.py", line 3`, ` --> main.rs:3:5`, `solution.pas(3,5) `).
/// A compiler that rejects a source adds its own words to every line it
/// prints, whatever of the source they carry, so its output never matches
/// whole lines of a toolchain's report. A pattern that does not parse is an
/// error.
fn compile_output_is_infra_fault(output: &str, signs: &StartFailureSigns) -> Result<bool, String> {
    let parse = |patterns: &[String]| -> Result<Vec<Vec<Token>>, String> {
        patterns.iter().map(|pattern| tokens(pattern)).collect()
    };
    let (preamble, sign, trailer) = (
        parse(&signs.preamble)?,
        parse(&signs.signs)?,
        parse(&signs.trailers)?,
    );
    let any =
        |patterns: &[Vec<Token>], line: &str| patterns.iter().any(|pattern| matches(pattern, line));
    if output
        .lines()
        .any(|line| is_source_positioned(&line.trim_start().to_ascii_lowercase()))
    {
        return Ok(false);
    }
    let mut signed = false;
    for line in output.lines().filter(|line| !line.trim().is_empty()) {
        if any(&sign, line) {
            signed = true;
        } else if !(any(&preamble, line) || (signed && any(&trailer, line))) {
            return Ok(false);
        }
    }
    Ok(signed)
}

/// A part of a [`StartFailureSigns`] pattern.
#[derive(Debug, Clone, PartialEq)]
enum Token {
    Literal(char),
    Digits,
    Name,
    Word,
    Text,
    OneOf(Vec<String>),
}

/// The parts of `pattern`.
fn tokens(pattern: &str) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                out.push(Token::Literal('{'));
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                out.push(Token::Literal('}'));
            }
            '{' => {
                let mut inner = String::new();
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some(c) => inner.push(c),
                        None => return Err(format!("unclosed `{{` in pattern {pattern:?}")),
                    }
                }
                out.push(match inner.as_str() {
                    "digits" => Token::Digits,
                    "name" => Token::Name,
                    "word" => Token::Word,
                    "text" => Token::Text,
                    _ if inner.contains('|') => {
                        Token::OneOf(inner.split('|').map(str::to_string).collect())
                    }
                    _ => return Err(format!("unknown `{{{inner}}}` in pattern {pattern:?}")),
                });
            }
            '}' => return Err(format!("unpaired `}}` in pattern {pattern:?}")),
            c => out.push(Token::Literal(c)),
        }
    }
    Ok(out)
}

/// Whether the whole of `line` matches `pattern`.
fn matches(pattern: &[Token], line: &str) -> bool {
    let Some((token, rest)) = pattern.split_first() else {
        return line.is_empty();
    };
    // Every end of a run of `class` characters at least `at_least` long,
    // longest first.
    let run = |class: fn(char) -> bool, at_least: usize| {
        let ends: Vec<usize> = std::iter::once(0)
            .chain(
                line.char_indices()
                    .take_while(|(_, c)| class(*c))
                    .map(|(at, c)| at + c.len_utf8()),
            )
            .skip(at_least)
            .collect();
        ends.into_iter()
            .rev()
            .any(|end| matches(rest, &line[end..]))
    };
    match token {
        Token::Literal(c) => line
            .strip_prefix(*c)
            .is_some_and(|tail| matches(rest, tail)),
        Token::Digits => run(|c| c.is_ascii_digit(), 1),
        Token::Name => run(|c| c.is_ascii_alphanumeric() || "._+-/".contains(c), 1),
        Token::Word => run(|c| !c.is_whitespace(), 1),
        Token::Text => run(|_| true, 0),
        Token::OneOf(choices) => choices.iter().any(|choice| {
            line.strip_prefix(choice.as_str())
                .is_some_and(|tail| matches(rest, tail))
        }),
    }
}

/// Every pattern of `signs` that does not parse, with why.
pub fn unparsed_start_failure_signs(signs: &StartFailureSigns) -> Vec<String> {
    signs
        .preamble
        .iter()
        .chain(&signs.signs)
        .chain(&signs.trailers)
        .filter_map(|pattern| tokens(pattern).err())
        .collect()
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
            no_signs,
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
            CompileOutcome::of(&step(false, on_stdout), no_signs),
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
                    CompileOutcome::of(&step(false, sandbox.clone()), no_signs),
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
                CompileOutcome::of(&step(false, out_of_cpu), no_signs),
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
                    CompileOutcome::of(&step(false, exited(code, stderr)), no_signs),
                    CompileOutcome::Fault { .. }
                ),
                "exit {code}"
            );
        }
    }

    #[test]
    fn a_cached_compile_compiled() {
        assert_eq!(
            CompileOutcome::of(&step(true, ExecutionResult::default()), no_signs),
            CompileOutcome::Compiled
        );
        assert_eq!(
            CompileOutcome::of(&step(true, exited(0, "warning: x")), no_signs),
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
            "main.cpp:1:13: error: static assertion failed: x\ntoolchain: cannot start",
        ] {
            assert!(
                !compile_output_is_infra_fault(diagnostics, &signs()).unwrap(),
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

    /// A toolchain's signs, made up: the core reads them as data.
    fn signs() -> StartFailureSigns {
        StartFailureSigns {
            preamble: vec!["[runtime] warning: {text}".into(), "#".into()],
            signs: vec![
                "toolchain: cannot start".into(),
                "toolchain: cannot start: {EAGAIN|ENOMEM}".into(),
                "toolchain: refused (errno {digits}) a thread".into(),
            ],
            trailers: vec!["detail: {word}".into(), "# {text}".into()],
        }
    }

    fn no_signs() -> Result<StartFailureSigns, String> {
        Ok(StartFailureSigns::default())
    }

    fn compiled(output: &str) -> CompileOutcome {
        CompileOutcome::of(&step(false, exited(1, output)), || Ok(signs()))
    }

    /// A toolchain that cannot start prints its own report, whole lines
    /// of it, its failure first after at most its preamble.
    #[test]
    fn a_report_of_a_toolchain_that_could_not_start_is_the_platforms_fault() {
        for output in [
            "toolchain: cannot start",
            "\n  \ntoolchain: refused (errno 11) a thread\ndetail: pid=7",
            "[runtime] warning: low on threads\n#\ntoolchain: cannot start: EAGAIN\n# see the log",
        ] {
            assert!(
                matches!(compiled(output), CompileOutcome::Fault { .. }),
                "{output:?}"
            );
        }
    }

    /// A compiler adds words of its own to each line it prints: a file name
    /// and a place, a heading, a quoted echo. Whatever of a report the source
    /// makes it print, through a line directive, an escape, a concatenation
    /// or a message the compiler prints verbatim, some line is not one of
    /// the toolchain's whole lines.
    #[test]
    fn output_that_is_not_whole_lines_of_the_report_is_rejected() {
        for output in [
            "main.cpp: In function 'int main()':\ntoolchain: cannot start",
            "toolchain: cannot start:1:9: error: x",
            "toolchain: cannot start\nerror: aborting",
            "error: aborting\ntoolchain: cannot start",
            "[runtime] warning: x\nsomething else\ntoolchain: cannot start",
            "detail: x\ntoolchain: cannot start",
            "  toolchain: cannot start",
            "toolchain: cannot start: EAGAIN ",
            "toolchain: cannot start: EINTR",
            "toolchain: refused (errno ) a thread",
            "toolchain: refused (errno 11x) a thread",
            "toolchain: refused (errno 11) a thread\ndetail: two words",
            "[runtime] warning: alone",
        ] {
            assert!(
                matches!(compiled(output), CompileOutcome::Rejected { .. }),
                "{output:?}"
            );
        }
    }

    /// A pattern spells its literal braces doubled; one that does not parse
    /// is reported, and leaves the compile to be judged again.
    #[test]
    fn a_pattern_that_does_not_parse_is_reported() {
        let braces = StartFailureSigns {
            signs: vec!["Os {{ code: {digits} }}".into()],
            ..Default::default()
        };
        assert!(unparsed_start_failure_signs(&braces).is_empty());
        assert!(matches!(
            CompileOutcome::of(&step(false, exited(1, "Os { code: 11 }")), || Ok(
                braces.clone()
            )),
            CompileOutcome::Fault { .. }
        ));
        for broken in ["{digits", "{nothing}", "a } b"] {
            let signs = StartFailureSigns {
                signs: vec![broken.into()],
                ..Default::default()
            };
            assert_eq!(unparsed_start_failure_signs(&signs).len(), 1, "{broken}");
            assert!(matches!(
                CompileOutcome::of(&step(false, exited(1, "x")), || Ok(signs.clone())),
                CompileOutcome::Fault { .. }
            ));
        }
    }

    /// Output that names a place in a source file is a compiler's, whatever
    /// its first line says.
    #[test]
    fn a_sign_beside_a_positioned_diagnostic_is_rejected() {
        for output in [
            "toolchain: cannot start\nmain.cpp:1:13: error: static assertion failed",
            "toolchain: cannot start\n --> main.rs:1:1",
            "toolchain: cannot start\n  File \"solution.py\", line 2",
        ] {
            assert!(
                matches!(compiled(output), CompileOutcome::Rejected { .. }),
                "{output:?}"
            );
        }
    }

    /// A toolchain with no signs never fails to start in words; one whose
    /// signs cannot be read is judged again.
    #[test]
    fn the_signs_decide_and_an_unread_one_is_judged_again() {
        let output = "toolchain: cannot start";
        assert!(matches!(
            CompileOutcome::of(&step(false, exited(1, output)), no_signs),
            CompileOutcome::Rejected { .. }
        ));
        assert!(matches!(
            CompileOutcome::of(&step(false, exited(1, output)), || Err(
                "no language".to_string()
            )),
            CompileOutcome::Fault { .. }
        ));
    }

    /// The signs are read only for a compile that failed with output.
    #[test]
    fn the_signs_are_read_only_for_a_failed_compile_with_output() {
        let unread = || -> Result<StartFailureSigns, String> { panic!("read the signs") };
        for (success, sandbox) in [
            (true, ExecutionResult::default()),
            (true, exited(0, "warning: x")),
            (false, exited(1, "")),
            (false, exited(127, "env: not found")),
        ] {
            let _ = CompileOutcome::of(&step(success, sandbox), unread);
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
            CompileOutcome::of(&step(false, oom), no_signs),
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
