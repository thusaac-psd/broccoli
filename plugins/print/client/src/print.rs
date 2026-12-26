//! Printing backends. A folder sink, a command template, or the OS default.
//! The OS default is CUPS `lp` on macOS/Linux and a bundled SumatraPDF on
//! Windows, which prints silently with no dialog and no separate install.

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result};

use crate::config::PrinterCfg;
use crate::health::{self, Probe};
use crate::os::{self, RunError};

/// Why a document did not reach a printer for certain.
#[derive(Debug)]
pub enum SendError {
    /// Nothing was sent: another printer may print it.
    NotSent(String),
    /// The program that prints started and did not end well, so some or all of
    /// the pages may be on paper.
    MaybePrinted(String),
}

impl std::fmt::Display for SendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotSent(m) | Self::MaybePrinted(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for SendError {}

impl SendError {
    /// For a program that prints by itself (SumatraPDF, a command).
    fn printing(e: RunError) -> Self {
        match e {
            RunError::NotStarted(m) => Self::NotSent(m),
            RunError::Failed(m) | RunError::TimedOut(m) => Self::MaybePrinted(m),
        }
    }

    /// For `lp`, which fails without queueing the document. One that hangs may
    /// have queued it.
    #[cfg_attr(windows, allow(dead_code))]
    fn queueing(e: RunError) -> Self {
        match e {
            RunError::NotStarted(m) | RunError::Failed(m) => Self::NotSent(m),
            RunError::TimedOut(m) => Self::MaybePrinted(m),
        }
    }
}

/// What a printer took: the job's id in the system's queue, when it names one.
pub type SendResult = Result<Option<String>, SendError>;

/// The print system as the station uses it.
pub trait Spooler: Send + Sync {
    fn probe(&self, printer: &PrinterCfg) -> Probe;
    /// Sends a PDF laid out for `paper`, answering its id in the system's
    /// queue when the system names one.
    fn print(&self, printer: &PrinterCfg, paper: &str, pdf_path: &Path) -> SendResult;
    fn cancel(&self, os_job: &str) -> Result<()>;
    fn outcome(&self, os_job: &str) -> Outcome;
}

/// The operating system's: CUPS or Windows.
pub struct SystemSpooler;

impl Spooler for SystemSpooler {
    fn probe(&self, printer: &PrinterCfg) -> Probe {
        health::probe(printer)
    }

    fn print(&self, printer: &PrinterCfg, paper: &str, pdf_path: &Path) -> SendResult {
        print_pdf(printer, paper, pdf_path)
    }

    fn cancel(&self, os_job: &str) -> Result<()> {
        cancel_os_job(os_job)
    }

    fn outcome(&self, os_job: &str) -> Outcome {
        os_job_outcome(os_job)
    }
}

const FOLDER_PREFIX: &str = "folder:";

/// Returns the target dir when this printer is a folder sink.
fn sink_dir(printer: &PrinterCfg) -> Option<String> {
    for v in [printer.command.as_deref(), printer.os_id.as_deref()]
        .into_iter()
        .flatten()
    {
        if let Some(dir) = v.strip_prefix(FOLDER_PREFIX) {
            return Some(dir.trim().to_string());
        }
    }
    None
}

/// Sends `pdf_path`, laid out for `paper`, to `printer`. Answers the job's id
/// in the system's queue when the system names one (CUPS), so the station can
/// tell when it has printed; otherwise the job counts as printed once it is
/// sent.
pub fn print_pdf(printer: &PrinterCfg, paper: &str, pdf_path: &Path) -> SendResult {
    if let Some(dir) = sink_dir(printer) {
        return write_to_folder(&dir, pdf_path)
            .map(|()| None)
            .map_err(|e| SendError::NotSent(format!("{e:#}")));
    }
    if let Some(template) = printer
        .command
        .as_deref()
        .filter(|c| !c.starts_with(FOLDER_PREFIX))
    {
        return run_template(template, printer, pdf_path).map(|()| None);
    }
    default_print(printer, paper, pdf_path)
}

/// Whether `printer` is driven by a command that only calls `lp` or `lpr`,
/// which `os_id` does better: the station cannot ask about a command printer,
/// so it sees neither a jam nor when a job has printed.
pub fn command_hides_health(printer: &PrinterCfg) -> bool {
    printer
        .command
        .as_deref()
        .filter(|c| !c.starts_with(FOLDER_PREFIX))
        .and_then(|c| c.split_whitespace().next())
        .and_then(|program| program.rsplit('/').next())
        .is_some_and(|program| matches!(program, "lp" | "lpr"))
}

/// Cancels job `os_job` in the system's queue (CUPS).
fn cancel_os_job(os_job: &str) -> Result<()> {
    os::run(os::cups("cancel").arg(os_job), os::ASK_LIMIT)?;
    Ok(())
}

/// What the print system says became of a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Completed,
    Canceled,
    /// The system gave the job up: its filter or the printer's connection
    /// failed.
    Aborted,
    /// Still waiting or printing.
    Active,
    /// The system does not say, or no longer remembers the job.
    Unknown,
}

/// What became of `os_job`. `ipptool` reads the job's state itself; `lpstat`
/// shows only the reasons behind it, which some CUPS releases leave the same
/// for a printed and an aborted job, so it is asked when `ipptool` is missing.
/// A job moved to another queue (`lpmove`) keeps its number and is found by it.
fn os_job_outcome(os_job: &str) -> Outcome {
    let Some((queue, number)) = os_job.rsplit_once('-') else {
        return Outcome::Unknown;
    };
    let state = os::run(
        os::cups("ipptool").args([
            "-tv",
            &format!("ipp://localhost/jobs/{number}"),
            "get-job-attributes.test",
        ]),
        os::ASK_LIMIT,
    )
    .map_or(Outcome::Unknown, |text| parse_job_state(&text, queue));
    if state != Outcome::Unknown {
        return state;
    }
    let waiting = os::run(
        os::cups("lpstat").args(["-W", "not-completed", "-o"]),
        os::ASK_LIMIT,
    );
    if waiting.is_ok_and(|text| lists_number(&text, number)) {
        return Outcome::Active;
    }
    os::run(
        os::cups("lpstat").args(["-W", "completed", "-l", "-o", queue]),
        os::ASK_LIMIT,
    )
    .map_or(Outcome::Unknown, |text| parse_completed(&text, os_job))
}

/// Whether `lpstat -o` lists job `number`, in whichever queue.
fn lists_number(text: &str, number: &str) -> bool {
    text.lines()
        .filter_map(|line| line.split_whitespace().next()?.rsplit_once('-'))
        .any(|(_, listed)| listed == number)
}

/// The `job-state` `ipptool -tv` prints, of a job in `queue`. A job of another
/// queue is another print server's with the same number.
fn parse_job_state(text: &str, queue: &str) -> Outcome {
    let value = |name: &str| {
        text.lines().find_map(|line| {
            let (attribute, value) = line.split_once(" = ")?;
            (attribute.split_whitespace().next() == Some(name)).then(|| value.trim())
        })
    };
    if value("job-printer-uri").and_then(|uri| uri.rsplit('/').next()) != Some(queue) {
        return Outcome::Unknown;
    }
    match value("job-state") {
        Some("completed") => Outcome::Completed,
        Some("canceled") => Outcome::Canceled,
        Some("aborted") => Outcome::Aborted,
        Some("pending" | "pending-held" | "processing" | "processing-stopped") => Outcome::Active,
        _ => Outcome::Unknown,
    }
}

/// `os_job`'s end, from the reasons `lpstat -W completed -l -o` lists under it.
fn parse_completed(text: &str, os_job: &str) -> Outcome {
    let reasons: Vec<&str> = text
        .lines()
        .skip_while(|line| {
            line.starts_with(char::is_whitespace) || line.split_whitespace().next() != Some(os_job)
        })
        .skip(1)
        .take_while(|line| line.starts_with(char::is_whitespace))
        .filter_map(|line| line.trim().strip_prefix("Alerts:"))
        .flat_map(str::split_whitespace)
        .collect();
    let any = |word: &str| reasons.iter().any(|r| r.contains(word));
    if any("aborted") {
        Outcome::Aborted
    } else if any("canceled") {
        Outcome::Canceled
    } else if any("job-completed") {
        Outcome::Completed
    } else {
        Outcome::Unknown
    }
}

/// The job id `lp` prints: `request id is HP-12 (1 file(s))`.
#[cfg_attr(windows, allow(dead_code))]
fn parse_lp_request_id(stdout: &str) -> Option<String> {
    stdout
        .lines()
        .find_map(|line| line.trim().strip_prefix("request id is "))
        .and_then(|rest| rest.split_whitespace().next())
        .map(String::from)
}

fn write_to_folder(dir: &str, pdf_path: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating sink dir {dir}"))?;
    let name = pdf_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "print.pdf".to_string());
    let dest = Path::new(dir).join(name);
    std::fs::copy(pdf_path, &dest).with_context(|| format!("copying to {}", dest.display()))?;
    println!("    → wrote {}", dest.display());
    Ok(())
}

/// Substitute per-token so paths with spaces survive.
fn run_template(template: &str, printer: &PrinterCfg, pdf_path: &Path) -> Result<(), SendError> {
    let printer_id = printer
        .os_id
        .clone()
        .unwrap_or_else(|| printer.name.clone());
    let file = pdf_path.to_string_lossy().to_string();
    let mut tokens = template.split_whitespace();
    let program = tokens.next().ok_or_else(|| {
        SendError::NotSent(format!(
            "empty print command for printer '{}'",
            printer.name
        ))
    })?;
    let args = tokens.map(|tok| {
        tok.replace("{printer}", &printer_id)
            .replace("{file}", &file)
    });
    os::run_silent(Command::new(program).args(args), os::SEND_LIMIT).map_err(SendError::printing)
}

/// CUPS prints silently to any installed printer, including USB and driverless
/// queues, so macOS/Linux need nothing more.
#[cfg(not(windows))]
fn default_print(printer: &PrinterCfg, paper: &str, pdf_path: &Path) -> SendResult {
    let args = lp_args(printer.os_id.as_deref(), paper, &pdf_path.to_string_lossy());
    os::run(os::cups("lp").args(args), os::SEND_LIMIT)
        .map(|stdout| parse_lp_request_id(&stdout))
        .map_err(SendError::queueing)
}

/// The `lp` arguments: the paper is named, or the printer's default tray is
/// used whatever size it holds.
#[cfg_attr(windows, allow(dead_code))]
fn lp_args(os_id: Option<&str>, paper: &str, file: &str) -> Vec<String> {
    let mut args = Vec::new();
    if let Some(p) = os_id.filter(|s| !s.is_empty()) {
        args.extend(["-d".to_string(), p.to_string()]);
    }
    let media = crate::render::Paper::named(paper).media;
    args.extend(["-o".to_string(), format!("media={media}")]);
    args.push(file.to_string());
    args
}

/// Windows has no built-in silent PDF print, so print through the bundled
/// SumatraPDF. It prints and exits, so the exit status is a real result.
#[cfg(windows)]
fn default_print(printer: &PrinterCfg, _paper: &str, pdf_path: &Path) -> SendResult {
    let exe =
        windows_backend::ensure_sumatra().map_err(|e| SendError::NotSent(format!("{e:#}")))?;
    let target = printer.os_id.as_deref().filter(|s| !s.is_empty());
    let args = sumatra_args(target, &pdf_path.to_string_lossy());
    os::run_silent(Command::new(exe).args(args), os::SEND_LIMIT)
        .map(|()| None)
        .map_err(SendError::printing)
}

/// Build the SumatraPDF silent-print arguments. Pure, so it is tested on every
/// platform even though it only runs on Windows.
#[cfg_attr(not(windows), allow(dead_code))]
fn sumatra_args(os_id: Option<&str>, file: &str) -> Vec<String> {
    let mut args = Vec::new();
    match os_id {
        Some(p) if !p.is_empty() => {
            args.push("-print-to".into());
            args.push(p.to_string());
        }
        _ => args.push("-print-to-default".into()),
    }
    args.push("-silent".into());
    args.push(file.to_string());
    args
}

/// The bundled SumatraPDF, embedded only in the Windows build and extracted to a
/// stable per-user path on first use.
#[cfg(windows)]
mod windows_backend {
    use std::path::PathBuf;

    use anyhow::{Context, Result};

    /// Pinned version of the vendored exe. Bump when the asset is updated so the
    /// extracted copy is replaced.
    const SUMATRA_VERSION: &str = "3.5.2";
    const SUMATRA_EXE: &[u8] = include_bytes!("../assets/windows/SumatraPDF.exe");

    /// Extract SumatraPDF to a per-user cache dir on first use and return its
    /// path. Idempotent: a matching existing copy is reused.
    pub fn ensure_sumatra() -> Result<PathBuf> {
        let dir = cache_dir();
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let exe = dir.join(format!("SumatraPDF-{SUMATRA_VERSION}.exe"));
        let up_to_date = std::fs::metadata(&exe)
            .map(|m| m.len() == SUMATRA_EXE.len() as u64)
            .unwrap_or(false);
        if !up_to_date {
            // Write then rename so a concurrent station never sees a partial exe.
            let tmp = dir.join(format!("SumatraPDF-{SUMATRA_VERSION}.exe.tmp"));
            std::fs::write(&tmp, SUMATRA_EXE)
                .with_context(|| format!("writing {}", tmp.display()))?;
            std::fs::rename(&tmp, &exe).with_context(|| format!("installing {}", exe.display()))?;
        }
        Ok(exe)
    }

    fn cache_dir() -> PathBuf {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("broccoli-print")
    }
}

/// The queues the system lists. A failure to ask lists none.
pub fn enumerate_printers() -> Vec<String> {
    let listed = if cfg!(target_os = "windows") {
        os::run(
            &mut os::powershell("Get-Printer | Select-Object -ExpandProperty Name"),
            os::POWERSHELL_LIMIT,
        )
        .map(|text| text.lines().map(|l| l.trim().to_string()).collect())
    } else {
        os::run(os::cups("lpstat").arg("-a"), os::ASK_LIMIT).map(|text| {
            text.lines()
                .filter_map(|l| l.split_whitespace().next().map(String::from))
                .collect()
        })
    };
    let mut names: Vec<String> = listed.unwrap_or_default();
    names.retain(|name| !name.is_empty());
    names
}

/// On Windows, make sure the bundled silent print helper is extracted and
/// report its status. Returns `None` on macOS/Linux, where CUPS needs no helper.
pub fn silent_helper_status() -> Option<String> {
    #[cfg(windows)]
    {
        Some(match windows_backend::ensure_sumatra() {
            Ok(p) => format!("bundled SumatraPDF ready ({})", p.display()),
            Err(e) => format!("bundled SumatraPDF unavailable: {e}"),
        })
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printer(command: Option<&str>, os_id: Option<&str>) -> PrinterCfg {
        PrinterCfg {
            name: "p".into(),
            os_id: os_id.map(String::from),
            command: command.map(String::from),
        }
    }

    #[test]
    fn detects_folder_sink_from_command_or_os_id() {
        assert_eq!(
            sink_dir(&printer(Some("folder:/tmp/out"), None)).as_deref(),
            Some("/tmp/out")
        );
        assert_eq!(
            sink_dir(&printer(None, Some("folder:/var/spool"))).as_deref(),
            Some("/var/spool")
        );
        assert_eq!(sink_dir(&printer(Some("lp -d X {file}"), None)), None);
    }

    #[test]
    fn reads_the_job_id_lp_prints() {
        assert_eq!(
            parse_lp_request_id("request id is HP_LaserJet-12 (1 file(s))\n").as_deref(),
            Some("HP_LaserJet-12")
        );
        assert_eq!(parse_lp_request_id(""), None);
    }

    #[test]
    fn lp_is_told_the_printer_and_the_paper() {
        assert_eq!(
            lp_args(Some("HP"), "letter", "/tmp/a.pdf"),
            ["-d", "HP", "-o", "media=Letter", "/tmp/a.pdf"]
        );
        assert_eq!(
            lp_args(None, "A4", "/tmp/a.pdf"),
            ["-o", "media=A4", "/tmp/a.pdf"]
        );
    }

    #[test]
    fn a_command_that_only_calls_lp_hides_the_printers_health() {
        for command in ["lp -d HP {file}", "/usr/bin/lpr {file}"] {
            assert!(command_hides_health(&printer(Some(command), None)));
        }
        for command in ["folder:/tmp/lp", "my-lp {file}"] {
            assert!(!command_hides_health(&printer(Some(command), None)));
        }
        assert!(!command_hides_health(&printer(None, Some("lp"))));
    }

    /// CUPS 2.4 gives a printed and an aborted job the same reason, so only
    /// the state tells them apart.
    #[test]
    fn a_jobs_state_is_read_from_ipptool() {
        let answer = |state: &str| {
            format!(
                "    Get job info with get-job-attributes                [PASS]\n\
                 \x20       status-code = successful-ok (successful-ok)\n\
                 \x20       job-printer-uri (uri) = ipp://localhost:631/printers/HP-2\n\
                 \x20       job-id (integer) = 7\n\
                 \x20       job-state (enum) = {state}\n\
                 \x20       job-state-reasons (keyword) = processing-to-stop-point\n"
            )
        };
        for (state, outcome) in [
            ("completed", Outcome::Completed),
            ("aborted", Outcome::Aborted),
            ("canceled", Outcome::Canceled),
            ("processing", Outcome::Active),
            ("9", Outcome::Unknown),
        ] {
            assert_eq!(parse_job_state(&answer(state), "HP-2"), outcome, "{state}");
        }
        assert_eq!(
            parse_job_state(&answer("aborted"), "HP"),
            Outcome::Unknown,
            "another queue's job"
        );
        assert_eq!(
            parse_job_state("status-code = client-error-not-found", "HP"),
            Outcome::Unknown
        );
    }

    #[test]
    fn a_job_moved_to_another_queue_is_found_by_its_number() {
        let text = "Other-12  team001  2048  Tue 16 Dec 2026\nHP-2-3  team002  4096  Tue\n";
        assert!(lists_number(text, "12"));
        assert!(lists_number(text, "3"));
        assert!(!lists_number(text, "2"));
        assert!(!lists_number("", "12"));
    }

    /// Pages may be out once a program that prints by itself has started, and
    /// only then.
    #[cfg(unix)]
    #[test]
    fn a_command_that_fails_may_have_printed_and_a_missing_one_has_not() {
        let send =
            |command| print_pdf(&printer(Some(command), None), "A4", Path::new("/tmp/a.pdf"));
        assert!(matches!(
            send("false {file}"),
            Err(SendError::MaybePrinted(_))
        ));
        assert!(matches!(
            send("no-such-program-here {file}"),
            Err(SendError::NotSent(_))
        ));
        assert!(matches!(send("true {file}"), Ok(None)));
        let timed_out = || RunError::TimedOut("120s".into());
        assert!(matches!(
            SendError::printing(timed_out()),
            SendError::MaybePrinted(_)
        ));
        assert!(matches!(
            SendError::queueing(timed_out()),
            SendError::MaybePrinted(_)
        ));
        let refused = RunError::Failed("lp: no such printer".into());
        assert!(matches!(
            SendError::queueing(refused),
            SendError::NotSent(_)
        ));
    }

    #[test]
    fn a_finished_jobs_reasons_are_read_from_lpstat() {
        let text = "\
HP-3                    root              1024   Sat Dec 26 06:37:36 2026
	Status: 
	Alerts: job-canceled-by-user
	queued for HP
HP-2                    root              1024   Sat Dec 26 06:37:33 2026
	Status: broken cable
	Alerts: aborted-by-system
	queued for HP
HP-1                    root              1024   Sat Dec 26 06:37:33 2026
	Alerts: job-completed-successfully
	queued for HP
HP-0                    root              1024   Sat Dec 26 06:37:33 2026
	Alerts: processing-to-stop-point
	queued for HP
";
        assert_eq!(parse_completed(text, "HP-3"), Outcome::Canceled);
        assert_eq!(parse_completed(text, "HP-2"), Outcome::Aborted);
        assert_eq!(parse_completed(text, "HP-1"), Outcome::Completed);
        assert_eq!(parse_completed(text, "HP-0"), Outcome::Unknown);
        assert_eq!(parse_completed(text, "HP-9"), Outcome::Unknown);
    }

    #[test]
    fn sumatra_args_named_printer() {
        assert_eq!(
            sumatra_args(Some("HP_LaserJet"), "C:/tmp/job.pdf"),
            vec!["-print-to", "HP_LaserJet", "-silent", "C:/tmp/job.pdf"]
        );
    }

    #[test]
    fn sumatra_args_default_printer() {
        assert_eq!(
            sumatra_args(None, "C:/tmp/job.pdf"),
            vec!["-print-to-default", "-silent", "C:/tmp/job.pdf"]
        );
        assert_eq!(
            sumatra_args(Some(""), "j.pdf"),
            vec!["-print-to-default", "-silent", "j.pdf"]
        );
    }

    #[test]
    fn folder_sink_copies_pdf() {
        let dir = std::env::temp_dir().join(format!("print-sink-test-{}", std::process::id()));
        let src = dir.join("src.pdf");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&src, b"%PDF-1.7\n").unwrap();
        let out = dir.join("out");
        write_to_folder(out.to_str().unwrap(), &src).unwrap();
        assert!(out.join("src.pdf").exists());
        std::fs::remove_dir_all(&dir).ok();
    }
}
