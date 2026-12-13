//! `broccoli-source-guard` - refuses pragmas and attributes a contest does
//! not allow in a C or C++ submission, then runs the compile.
//!
//! CLI contract:
//! ```text
//! broccoli-source-guard --pragmas <all|optimize> --flags <n> \
//!     [--check <file>]... [--trust <file>]... -- <compiler> <args>...
//! ```
//!
//! * `--check` names a contestant's file. Each is read as written (see
//!   [`scan::directives`]) and preprocessed with the compiler and the first
//!   `--flags` arguments after it, the configured flags (see
//!   [`scan::preprocessed`]).
//! * `--trust` names a file the problem supplies, such as a grader header,
//!   whose lines are never checked.
//! * After `--` comes the compile itself, which the guard becomes (`exec`)
//!   when nothing is refused, so the compiler's output, exit status and
//!   failures to start are its own.
//!
//! When something is refused the guard prints one `file:line: error:` line a
//! finding and exits 1, a compile error. When the preprocessor fails, the
//! guard prints what it said and exits with its status: the compile would
//! fail the same way, and a toolchain that could not start says so in the
//! words the compiler's start-failure signs match. The guard never compiles
//! a source it could not check.

mod lex;
mod scan;

use std::collections::BTreeSet;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

use scan::{Finding, Policy};

/// Exit status for a malformed command line: the resolver's mistake, never
/// the contestant's.
const USAGE: u8 = 64;

struct Args {
    policy: Policy,
    flags: usize,
    check: Vec<String>,
    trust: BTreeSet<String>,
    compile: Vec<String>,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut policy = None;
    let mut flags = None;
    let mut check = Vec::new();
    let mut trust = BTreeSet::new();
    loop {
        let Some(arg) = args.next() else {
            return Err("missing `--` before the compile command".into());
        };
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--pragmas" => {
                let v = value()?;
                policy = Some(Policy::parse(&v).ok_or_else(|| format!("unknown policy '{v}'"))?);
            }
            "--flags" => {
                let v = value()?;
                flags = Some(
                    v.parse()
                        .map_err(|_| format!("--flags '{v}' is not a count"))?,
                );
            }
            "--check" => check.push(value()?),
            "--trust" => {
                trust.insert(scan::display_name(&value()?));
            }
            "--" => break,
            other => return Err(format!("unknown argument '{other}'")),
        }
    }
    let compile: Vec<String> = args.collect();
    let policy = policy.ok_or("--pragmas is required")?;
    let flags = flags.ok_or("--flags is required")?;
    if compile.is_empty() || compile.len() <= flags {
        return Err("the compile command is shorter than its --flags".into());
    }
    Ok(Args {
        policy,
        flags,
        check,
        trust,
        compile,
    })
}

/// What stops the compile.
enum Stop {
    Refused(BTreeSet<Finding>),
    /// The preprocessor failed; its diagnostics and status.
    Preprocessor {
        stderr: Vec<u8>,
        code: u8,
    },
    /// The compiler could not be started at all.
    Spawn(String),
}

fn check(args: &Args) -> Result<(), Stop> {
    let compiler = &args.compile[0];
    let flags = &args.compile[1..=args.flags];
    let mut findings = BTreeSet::new();
    for file in &args.check {
        let name = scan::display_name(file);
        let source =
            std::fs::read(file).map_err(|e| Stop::Spawn(format!("cannot read '{name}': {e}")))?;
        findings.extend(scan::directives(
            args.policy,
            &name,
            &String::from_utf8_lossy(&source),
        ));
        let output = Command::new(compiler)
            .args(flags)
            .arg("-E")
            .arg(file)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| {
                Stop::Spawn(format!(
                    "{}: fatal error: cannot execute '{compiler}': posix_spawn: {e}",
                    tool_name(compiler)
                ))
            })?;
        if !output.status.success() {
            return Err(Stop::Preprocessor {
                stderr: output.stderr,
                code: output
                    .status
                    .code()
                    .and_then(|c| u8::try_from(c).ok())
                    .filter(|&c| c != 0)
                    .unwrap_or(1),
            });
        }
        findings.extend(scan::preprocessed(
            args.policy,
            &String::from_utf8_lossy(&output.stdout),
            &args.trust,
        ));
    }
    if findings.is_empty() {
        Ok(())
    } else {
        Err(Stop::Refused(findings))
    }
}

/// How the compiler driver names itself in its own diagnostics.
fn tool_name(compiler: &str) -> String {
    Path::new(compiler).file_name().map_or_else(
        || compiler.to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

fn main() -> ExitCode {
    let args = match parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(why) => {
            eprintln!("broccoli-source-guard: {why}");
            return ExitCode::from(USAGE);
        }
    };
    let mut stderr = std::io::stderr().lock();
    match check(&args) {
        Ok(()) => {}
        Err(Stop::Refused(findings)) => {
            for finding in &findings {
                let _ = writeln!(stderr, "{finding}");
            }
            let _ = writeln!(stderr, "note: {}", args.policy.note());
            return ExitCode::from(1);
        }
        Err(Stop::Preprocessor { stderr: text, code }) => {
            let _ = stderr.write_all(&text);
            return ExitCode::from(code);
        }
        Err(Stop::Spawn(message)) => {
            let _ = writeln!(stderr, "{message}");
            let _ = writeln!(stderr, "compilation terminated.");
            return ExitCode::from(1);
        }
    }
    drop(stderr);
    let error = Command::new(&args.compile[0])
        .args(&args.compile[1..])
        .exec();
    eprintln!(
        "{}: fatal error: cannot execute '{}': execvp: {error}",
        tool_name(&args.compile[0]),
        args.compile[0]
    );
    eprintln!("compilation terminated.");
    ExitCode::from(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Args, String> {
        parse(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn the_command_line_names_the_policy_files_and_compile() {
        let parsed = args(&[
            "--pragmas",
            "all",
            "--flags",
            "1",
            "--check",
            "./main.cpp",
            "--trust",
            "./grader.h",
            "--",
            "g++",
            "-O2",
            "./main.cpp",
            "-o",
            "main",
        ])
        .unwrap();
        assert_eq!(parsed.policy, Policy::All);
        assert_eq!(parsed.check, ["./main.cpp"]);
        assert!(parsed.trust.contains("grader.h"));
        assert_eq!(&parsed.compile[1..=parsed.flags], ["-O2"]);
    }

    #[test]
    fn a_malformed_command_line_is_refused() {
        assert!(args(&["--pragmas", "all", "--flags", "0", "g++"]).is_err());
        assert!(args(&["--pragmas", "some", "--flags", "0", "--", "g++"]).is_err());
        assert!(args(&["--pragmas", "all", "--flags", "3", "--", "g++", "-O2"]).is_err());
        assert!(args(&["--flags", "0", "--", "g++"]).is_err());
    }
}
