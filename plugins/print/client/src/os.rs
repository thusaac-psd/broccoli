//! Every program the station runs. A command whose output is read runs in the
//! C locale (CUPS) or answers in UTF-8 (PowerShell), whatever language the
//! station's system speaks, and none may run past its limit: a hung print
//! system must not hang the station.

use std::fmt;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// How long a question to the print system may take. The loop that asks also
/// sends the heartbeat, and the server counts a station silent for 45 seconds
/// as offline.
pub const ASK_LIMIT: Duration = Duration::from_secs(5);

/// The same for PowerShell, which takes seconds only to start.
pub const POWERSHELL_LIMIT: Duration = Duration::from_secs(15);

/// How long handing one document to the print system may take.
pub const SEND_LIMIT: Duration = Duration::from_secs(120);

/// A CUPS command (`lp`, `lpstat`, `cancel`, `ipptool`) whose output reads as
/// the parsers expect: CUPS translates its messages, job ids included, into
/// the user's language.
pub fn cups(program: &str) -> Command {
    let mut command = Command::new(program);
    command.env("LC_ALL", "C").env_remove("LANGUAGE");
    command
}

/// A PowerShell script that writes UTF-8: by default it writes the system's
/// code page (GBK on a Chinese Windows), which garbles printer names.
pub fn powershell(script: &str) -> Command {
    let mut command = Command::new("powershell");
    command.args(["-NoProfile", "-Command", &utf8_script(script)]);
    command
}

fn utf8_script(script: &str) -> String {
    format!("[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; {script}")
}

/// Why a program did not do its work. A program that never started did
/// nothing; one that started may have done part of it.
#[derive(Debug)]
pub enum RunError {
    NotStarted(String),
    Failed(String),
    TimedOut(String),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotStarted(m) | Self::Failed(m) | Self::TimedOut(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for RunError {}

/// Runs `command` for at most `limit`, answering what it printed. One that
/// takes longer is killed.
pub fn run(command: &mut Command, limit: Duration) -> Result<String, RunError> {
    let deadline = Instant::now() + limit;
    let stdout = finish(command, limit, deadline)?;
    Ok(collect(&stdout, deadline))
}

/// [`run`] for a program whose output says nothing: it is done once it exits,
/// even while a child it left in the background holds its output open.
pub fn run_silent(command: &mut Command, limit: Duration) -> Result<(), RunError> {
    finish(command, limit, Instant::now() + limit).map(drop)
}

/// Runs `command` to a successful exit before `deadline`, answering its output
/// as it is read.
fn finish(
    command: &mut Command,
    limit: Duration,
    deadline: Instant,
) -> Result<Receiver<Vec<u8>>, RunError> {
    let program = command.get_program().to_string_lossy().into_owned();
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            RunError::NotStarted(format!(
                "running `{program}` (is it installed and on PATH?): {e}"
            ))
        })?;
    // Read as it runs: a child that fills a pipe nobody reads never exits.
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(e) => return Err(RunError::Failed(format!("waiting for `{program}`: {e}"))),
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(RunError::TimedOut(format!(
                "`{program}` did not finish in {}s",
                limit.as_secs()
            )));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    if !status.success() {
        let stderr = collect(&stderr, deadline);
        return Err(RunError::Failed(format!(
            "`{program}` exited with {status}: {}",
            stderr.trim()
        )));
    }
    Ok(stdout)
}

/// Reads `pipe` to its end on a thread of its own, whether or not anyone still
/// listens: a child left in the background writes on after the program exits,
/// and a closed pipe would kill it.
fn drain(pipe: Option<impl Read + Send + 'static>) -> Receiver<Vec<u8>> {
    let (sender, receiver) = channel();
    if let Some(mut pipe) = pipe {
        std::thread::spawn(move || {
            let mut chunk = [0; 8192];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) => return,
                    Ok(n) => drop(sender.send(chunk[..n].to_vec())),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => return,
                }
            }
        });
    }
    receiver
}

/// What `pipe` gives until it closes or `deadline` passes: a child left in the
/// background holds it open for as long as that child runs.
fn collect(pipe: &Receiver<Vec<u8>>, deadline: Instant) -> String {
    let mut bytes = Vec::new();
    while let Ok(chunk) = pipe.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        bytes.extend(chunk);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cups_command_speaks_the_c_locale() {
        let command = cups("lpstat");
        let env: Vec<_> = command.get_envs().collect();
        assert!(env.contains(&("LC_ALL".as_ref(), Some("C".as_ref()))));
        assert!(
            env.contains(&("LANGUAGE".as_ref(), None)),
            "LANGUAGE outranks LC_ALL for some translations: {env:?}"
        );
    }

    #[test]
    fn a_powershell_script_answers_in_utf8() {
        let command = powershell("Get-Printer");
        let script = command.get_args().last().unwrap().to_string_lossy();
        assert!(
            script.starts_with("[Console]::OutputEncoding = [System.Text.Encoding]::UTF8;"),
            "{script}"
        );
        assert!(script.ends_with("Get-Printer"), "{script}");
    }

    #[cfg(unix)]
    #[test]
    fn a_command_past_its_limit_is_killed() {
        let err = run(Command::new("sleep").arg("600"), Duration::ZERO).unwrap_err();
        assert!(matches!(err, RunError::TimedOut(_)), "{err:?}");
        assert!(err.to_string().contains("did not finish"), "{err}");
    }

    #[test]
    fn a_missing_program_never_started() {
        let err = run(&mut Command::new("no-such-program-here"), ASK_LIMIT).unwrap_err();
        assert!(matches!(err, RunError::NotStarted(_)), "{err:?}");
    }

    #[test]
    fn output_a_background_child_holds_open_is_read_only_to_the_deadline() {
        let (held_open, pipe) = channel();
        held_open.send(b"request id is HP-1".to_vec()).unwrap();
        assert_eq!(collect(&pipe, Instant::now()), "request id is HP-1");
        drop(held_open);
    }

    #[cfg(unix)]
    #[test]
    fn a_silent_program_is_done_once_it_exits() {
        let mut command = Command::new("sh");
        command.args(["-c", "echo started; exit 0"]);
        assert!(run_silent(&mut command, Duration::from_secs(60)).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_command_answers_its_output_or_its_complaint() {
        let limit = Duration::from_secs(60);
        // More than a pipe holds.
        let out = run(
            Command::new("sh").args(["-c", "head -c 300000 /dev/zero | tr '\\0' x"]),
            limit,
        );
        assert_eq!(out.unwrap().len(), 300_000);
        let err = run(
            Command::new("sh").args(["-c", "echo no paper >&2; exit 3"]),
            limit,
        );
        assert!(err.unwrap_err().to_string().contains("no paper"));
    }
}
