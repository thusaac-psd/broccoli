//! What each printer is doing, asked of the operating system: whether it is
//! ready, printing or in trouble (jammed, out of paper, offline, stopped), and
//! which jobs still wait in its queue. CUPS answers through `lpstat` on macOS
//! and Linux, Windows through `Get-Printer`. A folder or command printer
//! cannot be asked and reads as unknown, so it is always used.

use serde::Serialize;

use crate::config::PrinterCfg;
use crate::os;

/// A printer's state as the server's heartbeat takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Ready,
    Busy,
    Error,
    Unknown,
}

/// One reading of a printer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    pub state: State,
    /// Why, in the operating system's words, when it is in trouble.
    pub reason: Option<String>,
    /// The ids of the jobs waiting in its queue, when the system names them
    /// (CUPS), so the station can tell which of its jobs have printed.
    pub queued_ids: Option<Vec<String>>,
    /// How many jobs wait in its queue, when the system counts them.
    pub queued: Option<usize>,
    /// Whether CUPS is opening the connection to the printer. It says so at
    /// the start of every job to a network printer, and keeps saying it while
    /// the printer does not answer, so only its lasting is trouble.
    pub connecting: bool,
}

impl Probe {
    pub fn unknown() -> Self {
        Self {
            state: State::Unknown,
            reason: None,
            queued_ids: None,
            queued: None,
            connecting: false,
        }
    }
}

/// A printer as the heartbeat reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PrinterHealth {
    pub name: String,
    pub state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os_queue: Option<usize>,
}

/// Whether the station can ask the system about `printer`: an OS queue, not
/// a folder sink or a command of its own.
fn asks_the_system(printer: &PrinterCfg) -> bool {
    let folder = [printer.command.as_deref(), printer.os_id.as_deref()]
        .into_iter()
        .flatten()
        .any(|v| v.starts_with("folder:"));
    !folder && printer.command.is_none()
}

/// Reads `printer` now. Any failure to ask reads as unknown, never as
/// trouble, so a missing tool never takes a printer out of rotation.
pub fn probe(printer: &PrinterCfg) -> Probe {
    if !asks_the_system(printer) {
        return Probe::unknown();
    }
    if cfg!(windows) {
        probe_windows(printer)
    } else {
        probe_cups(printer)
    }
}

fn lpstat(args: &[&str]) -> Option<String> {
    os::run(os::cups("lpstat").args(args), os::ASK_LIMIT).ok()
}

fn cups_name(printer: &PrinterCfg) -> Option<String> {
    match printer
        .os_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(name) => Some(name.to_string()),
        None => lpstat(&["-d"]).and_then(|text| parse_cups_default(&text)),
    }
}

fn probe_cups(printer: &PrinterCfg) -> Probe {
    let Some(name) = cups_name(printer) else {
        return Probe::unknown();
    };
    let Some(status) = lpstat(&["-l", "-p", &name]) else {
        return Probe::unknown();
    };
    let (state, reason) = parse_cups_status(&status);
    let queued_ids = lpstat(&["-o", &name]).map(|text| parse_cups_queue(&text));
    Probe {
        state,
        reason,
        queued: queued_ids.as_ref().map(Vec::len),
        queued_ids,
        connecting: connecting_to_device(&status),
    }
}

fn probe_windows(printer: &PrinterCfg) -> Probe {
    let name = printer
        .os_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    // The status goes out as its name, not the enum's number.
    let script = match name {
        Some(name) => format!(
            "Get-Printer -Name '{}' | ForEach-Object {{ \"$($_.PrinterStatus)`t$($_.JobCount)\" }}",
            name.replace('\'', "''")
        ),
        None => "Get-CimInstance Win32_Printer -Filter 'Default=TRUE' | ForEach-Object { \
                 (Get-Printer -Name $_.Name) } | ForEach-Object { \"$($_.PrinterStatus)`t$($_.JobCount)\" }"
            .to_string(),
    };
    match os::run(&mut os::powershell(&script), os::POWERSHELL_LIMIT) {
        Ok(text) => parse_windows_status(&text),
        Err(_) => Probe::unknown(),
    }
}

/// The default destination `lpstat -d` names.
pub fn parse_cups_default(text: &str) -> Option<String> {
    text.lines()
        .find_map(|line| line.split_once("destination:"))
        .map(|(_, name)| name.trim().to_string())
        .filter(|name| !name.is_empty())
}

/// CUPS reasons that stop a printer. Others (`media-low`, `toner-low`) are
/// warnings and leave it in rotation.
const CUPS_TROUBLE: &[&str] = &[
    "media-jam",
    "media-empty",
    "media-needed",
    "door-open",
    "cover-open",
    "offline",
    "paused",
    "stopped",
    "toner-empty",
    "marker-supply-empty",
    "input-tray-missing",
    "output-area-full",
    "shutdown",
];

/// CUPS reasons that stop a printer at any severity: the network backends raise
/// a jam or an open cover as a warning. An empty tray is one too on a printer
/// that still prints from another tray, so `media-empty-warning` stops nothing;
/// a printer it does stop shows as one whose job makes no progress.
const CUPS_STOPPED: &[&str] = &["media-jam", "cover-open", "door-open"];

/// What a printer raises: the words after `Alerts:`.
fn cups_alerts(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .filter_map(|line| line.trim().strip_prefix("Alerts:"))
        .flat_map(str::split_whitespace)
        .filter(|a| *a != "none")
}

/// Whether `lpstat -l -p <printer>` says CUPS is opening the connection.
pub fn connecting_to_device(text: &str) -> bool {
    cups_alerts(text).any(|a| a.starts_with("connecting-to-device"))
}

/// The state `lpstat -l -p <printer>` describes: disabled is trouble, so is an
/// alert that stops the printer (one of [`CUPS_STOPPED`], any `-error` alert,
/// or one of [`CUPS_TROUBLE`] that is no warning or report); otherwise printing is busy and idle is ready.
pub fn parse_cups_status(text: &str) -> (State, Option<String>) {
    let first = text.lines().next().unwrap_or("");
    let trouble: Vec<&str> = cups_alerts(text)
        .filter(|a| {
            let is = |keys: &[&str]| keys.iter().any(|key| a.starts_with(key));
            let minor = a.ends_with("-warning") || a.ends_with("-report");
            is(CUPS_STOPPED) || (!minor && (a.ends_with("-error") || is(CUPS_TROUBLE)))
        })
        .collect();
    if first.contains(" disabled") {
        let why = text
            .lines()
            .nth(1)
            .map(str::trim)
            .filter(|l| {
                !l.is_empty() && !l.starts_with("Alerts:") && !l.starts_with("Description:")
            })
            .map(String::from);
        let reason = if trouble.is_empty() {
            why.or_else(|| Some("disabled".to_string()))
        } else {
            Some(trouble.join(" "))
        };
        return (State::Error, reason);
    }
    if !trouble.is_empty() {
        return (State::Error, Some(trouble.join(" ")));
    }
    if first.contains("now printing") {
        (State::Busy, None)
    } else if first.contains(" is idle") {
        (State::Ready, None)
    } else {
        (State::Unknown, None)
    }
}

/// The job ids `lpstat -o <printer>` lists, one a line, the id first.
pub fn parse_cups_queue(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.split_whitespace().next())
        .map(String::from)
        .collect()
}

/// Windows statuses that stop a printer.
const WINDOWS_TROUBLE: &[&str] = &[
    "Error",
    "PaperJam",
    "PaperOut",
    "PaperProblem",
    "Offline",
    "OutputBinFull",
    "NotAvailable",
    "NoToner",
    "UserIntervention",
    "OutOfMemory",
    "DoorOpen",
    "Paused",
];

/// Windows statuses of a printer at work.
const WINDOWS_BUSY: &[&str] = &[
    "Busy",
    "Printing",
    "Processing",
    "IOActive",
    "WarmingUp",
    "Waiting",
    "Initialization",
];

/// The `<status>\t<job count>` line the Windows probe writes. A status
/// may name several flags at once, separated by commas.
pub fn parse_windows_status(text: &str) -> Probe {
    let Some(line) = text.lines().map(str::trim).find(|l| !l.is_empty()) else {
        return Probe::unknown();
    };
    let (status, count) = line.split_once('\t').unwrap_or((line, ""));
    let flags: Vec<&str> = status
        .split(',')
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .collect();
    let trouble: Vec<&str> = flags
        .iter()
        .copied()
        .filter(|f| WINDOWS_TROUBLE.contains(f))
        .collect();
    let state = if !trouble.is_empty() {
        State::Error
    } else if flags.iter().any(|f| WINDOWS_BUSY.contains(f)) {
        State::Busy
    } else if flags.is_empty() || flags.iter().any(|f| *f == "Normal" || *f == "0") {
        State::Ready
    } else {
        State::Unknown
    };
    Probe {
        state,
        reason: (!trouble.is_empty()).then(|| trouble.join(" ")),
        queued_ids: None,
        queued: count.trim().parse().ok(),
        connecting: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cups_reads_idle_printing_and_the_default() {
        let idle = "printer HP is idle.  enabled since Tue 16 Dec 2026 10:00:00\n\tAlerts: none\n";
        assert_eq!(parse_cups_status(idle), (State::Ready, None));
        let busy =
            "printer HP now printing HP-12.  enabled since Tue\n\tAlerts: toner-low-warning\n";
        assert_eq!(
            parse_cups_status(busy),
            (State::Busy, None),
            "a warning is no trouble"
        );
        assert_eq!(
            parse_cups_default("system default destination: HP_LaserJet\n").as_deref(),
            Some("HP_LaserJet")
        );
        assert_eq!(parse_cups_default("no system default destination\n"), None);
    }

    #[test]
    fn cups_reads_a_jam_an_offline_printer_and_a_stopped_queue_as_trouble() {
        let jam = "printer HP now printing HP-12.  enabled since Tue\n\tAlerts: media-jam-error\n";
        assert_eq!(
            parse_cups_status(jam),
            (State::Error, Some("media-jam-error".into()))
        );
        let offline = "printer HP is idle.  enabled since Tue\n\tAlerts: offline-report\n";
        assert_eq!(
            parse_cups_status(offline).0,
            State::Ready,
            "a report is no trouble"
        );
        let empty = "printer HP is idle.  enabled since Tue\n\tAlerts: media-empty\n";
        assert_eq!(
            parse_cups_status(empty),
            (State::Error, Some("media-empty".into()))
        );
        let stopped = "printer HP disabled since Tue 16 Dec -\n\tUnable to send data to printer.\n\tAlerts: none\n";
        assert_eq!(
            parse_cups_status(stopped),
            (State::Error, Some("Unable to send data to printer.".into()))
        );
    }

    /// The network backends raise what they read over SNMP as warnings.
    #[test]
    fn a_warning_of_what_stops_a_printer_is_trouble_and_of_what_runs_low_is_not() {
        let state = |alert: &str| {
            parse_cups_status(&format!(
                "printer HP is idle.  enabled since Tue\n\tAlerts: {alert}\n"
            ))
        };
        for alert in [
            "media-jam-warning",
            "cover-open-warning",
            "door-open-report",
        ] {
            assert_eq!(state(alert), (State::Error, Some(alert.into())));
        }
        for alert in [
            "media-low-warning",
            "media-empty-warning",
            "toner-low-report",
            "media-low",
        ] {
            assert_eq!(state(alert), (State::Ready, None), "{alert}");
        }
    }

    /// CUPS raises it at the start of every job to a network printer.
    #[test]
    fn connecting_to_a_network_printer_is_not_yet_trouble() {
        let text =
            "printer HP now printing HP-12.  enabled since Tue\n\tAlerts: connecting-to-device\n";
        assert_eq!(parse_cups_status(text), (State::Busy, None));
        assert!(connecting_to_device(text));
        assert!(!connecting_to_device(
            "printer HP is idle.\n\tAlerts: none\n"
        ));
    }

    #[test]
    fn cups_lists_queued_job_ids() {
        let text =
            "HP-12   team001   2048   Tue 16 Dec 2026\nHP-13   team002   4096   Tue 16 Dec 2026\n";
        assert_eq!(parse_cups_queue(text), ["HP-12", "HP-13"]);
        assert!(parse_cups_queue("").is_empty());
    }

    #[test]
    fn windows_reads_status_names_and_the_job_count() {
        let ok = parse_windows_status("Normal\t0\r\n");
        assert_eq!((ok.state, ok.queued), (State::Ready, Some(0)));
        let busy = parse_windows_status("Printing\t2");
        assert_eq!((busy.state, busy.queued), (State::Busy, Some(2)));
        let jam = parse_windows_status("PaperJam, Error\t3");
        assert_eq!(jam.state, State::Error);
        assert_eq!(jam.reason.as_deref(), Some("PaperJam Error"));
        assert_eq!(parse_windows_status("").state, State::Unknown);
    }

    #[test]
    fn a_folder_or_command_printer_is_never_asked() {
        let printer = |command: Option<&str>, os_id: Option<&str>| PrinterCfg {
            name: "p".into(),
            os_id: os_id.map(String::from),
            command: command.map(String::from),
        };
        assert!(!asks_the_system(&printer(Some("folder:/tmp"), None)));
        assert!(!asks_the_system(&printer(None, Some("folder:/tmp"))));
        assert!(!asks_the_system(&printer(
            Some("lp -d {printer} {file}"),
            None
        )));
        assert!(asks_the_system(&printer(None, Some("HP"))));
        assert!(asks_the_system(&printer(None, None)));
    }
}
