//! Shared types and host-free helpers, unit-testable off wasm.

use serde::{Deserialize, Serialize};

use crate::lifecycle::{JobStatus, StaffMove, StationReport};

// Mirror the client's default rendering (9 pt Sarasa Fixed: 108 columns, 62
// lines on A4 and 58 on Letter) so the server's max_pages guard predicts the
// page count the station prints. The shorter Letter page keeps the estimate
// from ever undercounting at the default font.
pub const WRAP_COLS: usize = 108;
pub const LINES_PER_PAGE: usize = 58;

/// Matches the code-run file cap.
pub const MAX_SOURCE_CHARS: usize = 1_000_000;

pub fn estimate_pages(source: &str) -> i32 {
    estimate_pages_with(source, WRAP_COLS, LINES_PER_PAGE)
}

pub fn estimate_pages_with(source: &str, cols: usize, lines_per_page: usize) -> i32 {
    let cols = cols.max(1);
    let lines_per_page = lines_per_page.max(1);
    // Floor at one line so an empty file still counts as a page. Width is
    // counted as the station lays it out: CJK takes two columns, a tab runs
    // to the next stop of four, and a carriage return takes none.
    let visual_lines: usize = source
        .split('\n')
        .map(|line| {
            let width = display_width(line);
            if width == 0 { 1 } else { width.div_ceil(cols) }
        })
        .sum::<usize>()
        .max(1);
    visual_lines.div_ceil(lines_per_page).max(1) as i32
}

/// The columns `line` takes on the printout, as the station's layout counts
/// them (`client/src/render`): tabs expand to stops of four, and a character's
/// width is its Unicode display width.
fn display_width(line: &str) -> usize {
    const TAB: usize = 4;
    let mut col = 0;
    for ch in line.chars() {
        match ch {
            '\t' => col += TAB - col % TAB,
            '\r' => {}
            _ => col += unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0),
        }
    }
    col
}

#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ArbitraryJobRequest {
    /// Problem the code was written against, when printed from a contest
    /// problem page. Combined with the route's contest to label the printout.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub problem_id: Option<i32>,
    pub filename: String,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub language: Option<String>,
    pub source: String,
}

/// One printer of one station: two stations may both have a "main".
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PrinterRef {
    pub station: String,
    pub printer: String,
}

/// The printer staff send a job to; none lets any printer take it.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PinRequest {
    #[serde(default)]
    pub target: Option<PrinterRef>,
}

/// What a print queued.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Queued {
    pub ok: bool,
    pub jobs: usize,
    pub pages: i32,
    pub status: JobStatus,
}

/// The job moved as asked.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Moved {
    pub ok: bool,
}

/// The job is the station's, under a claim of this name.
#[derive(Debug, Clone, Serialize)]
pub struct Claimed {
    pub ok: bool,
    pub claim_id: String,
}

/// The contest's printing at a glance, for the staff's sidebar.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Summary {
    pub enabled: bool,
    /// Jobs queued or awaiting approval.
    pub waiting: i64,
}

/// What a contest's print settings let a contestant do.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ContestSettings {
    pub enabled: bool,
    /// Whether pasted code may be printed too.
    pub allow_arbitrary: bool,
}

/// One thing or a list of them, whole.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Data<T> {
    pub data: T,
}

/// One page of the staff queue, in the shape the host's lists read.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct JobPage {
    pub data: Vec<JobRow>,
    pub pagination: Pagination,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Pagination {
    pub page: i64,
    pub per_page: i64,
    pub total: i64,
    pub total_pages: i64,
}

/// The stations with the jobs waiting and the rooms nobody prints.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Stations {
    pub data: Vec<StationView>,
    /// Jobs queued and not yet taken by a printer.
    pub pending_jobs: i64,
    /// Jobs awaiting approval.
    pub approval_jobs: i64,
    /// Failed jobs nobody has sent again or canceled.
    pub failed_jobs: i64,
    /// Of the pending jobs, those no online station with a working printer
    /// would take, by room; empty when no contest was asked about.
    pub unserved_jobs: Vec<UnservedJobs>,
    /// The contest's rooms with contestants, as the seat plan spells them.
    pub rooms: Vec<String>,
    /// The contest's rooms no station prints for; none when no contest was
    /// asked about.
    pub unserved_rooms: Option<Vec<String>>,
}

/// The waiting jobs of one room that no station would take.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct UnservedJobs {
    /// None for contestants with no room.
    pub room: Option<String>,
    pub jobs: i64,
    /// The oldest of them, at most [`UNSERVED_IDS`], to send elsewhere.
    pub job_ids: Vec<i64>,
}

/// The most jobs one room's line names.
pub const UNSERVED_IDS: i64 = 200;

/// What a station's printer is doing, as the operating system reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum PrinterState {
    /// Idle, ready for a job.
    Ready,
    /// Printing.
    Busy,
    /// Jammed, out of paper, offline, stopped, or stuck on a job: out of
    /// rotation until it reports ready again.
    Error,
    /// A printer the station cannot ask, such as a folder or a command.
    Unknown,
}

/// One printer of a station's check-in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrinterHealth {
    pub name: String,
    pub state: PrinterState,
    /// Why, in the operating system's words (`media-jam`, `offline`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Jobs waiting in the operating system's queue for this printer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os_queue: Option<i32>,
    /// While in error, since when (seconds since the epoch, the database's
    /// clock): the server keeps it from check-in to check-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_since: Option<f64>,
}

/// A station's check-in. The station's name comes from its credential.
#[derive(Debug, Clone, Deserialize)]
pub struct HeartbeatRequest {
    #[serde(default)]
    pub printers: Vec<PrinterHealth>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub queue_seen: Option<i32>,
    /// The jobs the station has claimed and not reported finished.
    #[serde(default)]
    pub holding: Vec<HeldJob>,
}

/// A job a station holds, and the claim it holds it by.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeldJob {
    pub job_id: i64,
    pub claim_id: String,
}

/// What the server answers a check-in.
#[derive(Debug, Clone, Serialize)]
pub struct CheckedIn {
    pub station: String,
    /// The held jobs whose claim is over: canceled, sent again by staff or
    /// taken by another claim. The station takes them off its printers.
    pub void: Vec<i64>,
}

/// The printer the job prints on. The claiming station comes from its
/// credential.
#[derive(Debug, Clone, Deserialize)]
pub struct ClaimRequest {
    pub printer: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StatusRequest {
    /// The claim the report is about, as the claim's answer named it.
    pub claim_id: String,
    pub status: StationReport,
    #[serde(default)]
    pub pages: Option<i32>,
    #[serde(default)]
    pub error: Option<String>,
    /// With `failed`: the job may be, or may yet come, on paper.
    #[serde(default)]
    pub may_be_printed: bool,
}

/// A print job without its source body.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct JobRow {
    pub id: i64,
    pub contest_id: Option<i32>,
    pub user_id: i32,
    pub username: String,
    /// The contestant's name now, as their account has it.
    pub display_name: Option<String>,
    pub problem_label: Option<String>,
    pub submission_id: Option<i32>,
    pub language: String,
    pub filename: String,
    pub pages_est: Option<i32>,
    pub pages: Option<i32>,
    /// The printer staff pinned the job to, with its station.
    #[serde(default)]
    pub target_station: Option<String>,
    pub target_printer: Option<String>,
    pub status: JobStatus,
    pub claimed_by: Option<String>,
    pub claimed_printer: Option<String>,
    pub error: Option<String>,
    /// Whether a copy is, or may be, on paper, so another one is a second.
    #[serde(default)]
    pub may_be_printed: bool,
    /// How many jobs wait before this one for the same printers, counted up
    /// to [`AHEAD_MAX`]; only on the caller's own oldest queued job.
    #[serde(default)]
    pub ahead: Option<i64>,
    /// Where the contestant sits in the job's contest, if staff set it.
    #[serde(default)]
    pub room: Option<String>,
    #[serde(default)]
    pub seat: Option<String>,
    /// The title of the job's contest.
    #[serde(default)]
    pub contest_title: Option<String>,
    pub created_at: Option<f64>,
    pub claimed_at: Option<f64>,
    pub printed_at: Option<f64>,
    /// Whether the job's printer looks stuck, read for the staff queue.
    #[serde(default, skip_serializing)]
    #[cfg_attr(test, ts(skip))]
    pub stalled: bool,
    /// The moves staff may make on the job now, filled for the staff queue.
    #[serde(default)]
    pub actions: Vec<StaffMove>,
}

/// Where counting the jobs ahead of a contestant's stops.
pub const AHEAD_MAX: i64 = 100;

/// A claimable job handed to a station, source included.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StationJob {
    pub id: i64,
    pub contest_id: Option<i32>,
    /// The contestant's login, and their name now, as their account has it.
    pub username: String,
    pub display_name: Option<String>,
    pub problem_label: Option<String>,
    pub language: String,
    pub filename: String,
    pub source: String,
    pub target_printer: Option<String>,
    /// Where the contestant sits, printed large in the header so a runner
    /// takes the pages straight to the desk.
    #[serde(default)]
    pub room: Option<String>,
    #[serde(default)]
    pub seat: Option<String>,
    /// The banner the job's contest sets in its Printing settings, printed
    /// in the header. Filled from the contest's config, not the row.
    #[serde(default)]
    pub banner: Option<String>,
    pub created_at: Option<f64>,
}

/// A station as its last check-in left it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StationRow {
    pub name: String,
    #[serde(default)]
    pub printers: Vec<PrinterHealth>,
    pub version: Option<String>,
    pub queue_seen: Option<i32>,
    pub last_seen: Option<f64>,
    pub online: bool,
}

/// What one printer has done, from the jobs it took.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PrinterWork {
    pub station: String,
    pub printer: String,
    /// Pages of the jobs it printed.
    pub pages_printed: i64,
    pub jobs_done: i64,
    /// Jobs claimed onto it or printing on it now.
    pub jobs_in_printer: i64,
    /// Of those, jobs overdue (`lifecycle::overdue_sql`).
    pub jobs_stuck: i64,
    /// When the oldest of those was claimed.
    pub stuck_since: Option<f64>,
    pub last_printed_at: Option<f64>,
}

/// One printer for the staff queue: its health and its work.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PrinterView {
    pub name: String,
    pub state: PrinterState,
    pub reason: Option<String>,
    pub os_queue: Option<i32>,
    pub pages_printed: i64,
    pub jobs_done: i64,
    pub jobs_in_printer: i64,
    pub last_printed_at: Option<f64>,
    /// In error, on a station gone offline while holding jobs, or holding an
    /// overdue job (`lifecycle::overdue_sql`): staff should look.
    pub stalled: bool,
    /// Since when it has been stalled, while it is.
    pub stalled_since: Option<f64>,
}

/// One station for the staff queue.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct StationView {
    pub name: String,
    pub online: bool,
    pub version: Option<String>,
    pub last_seen: Option<f64>,
    /// The rooms it prints, as configured; empty for every room no other
    /// station names.
    pub rooms: Vec<String>,
    /// Those of its rooms no contestant of the contest sits in, a misspelling
    /// perhaps.
    pub empty_rooms: Vec<String>,
    pub printers: Vec<PrinterView>,
}

/// The staff view of `station` given every printer's work: each printer it
/// reported, plus any it no longer reports that still holds jobs.
pub fn station_view(station: StationRow, rooms: Vec<String>, work: &[PrinterWork]) -> StationView {
    let mine: Vec<&PrinterWork> = work.iter().filter(|w| w.station == station.name).collect();
    let mut printers: Vec<PrinterView> = station
        .printers
        .iter()
        .map(|health| {
            let w = mine
                .iter()
                .find(|w| w.printer == health.name)
                .copied()
                .cloned()
                .unwrap_or_default();
            let lost = !station.online && w.jobs_in_printer > 0;
            // An offline station's last word on a printer says nothing of it
            // now.
            let in_error = station.online && health.state == PrinterState::Error;
            let stalled_since = if in_error {
                health.error_since.or(station.last_seen)
            } else if w.jobs_stuck > 0 {
                w.stuck_since
            } else if lost {
                station.last_seen
            } else {
                None
            };
            PrinterView {
                name: health.name.clone(),
                state: health.state,
                reason: health.reason.clone(),
                os_queue: health.os_queue,
                stalled: in_error || lost || w.jobs_stuck > 0,
                stalled_since,
                pages_printed: w.pages_printed,
                jobs_done: w.jobs_done,
                jobs_in_printer: w.jobs_in_printer,
                last_printed_at: w.last_printed_at,
            }
        })
        .collect();
    for w in mine {
        if !printers.iter().any(|p| p.name == w.printer) {
            printers.push(PrinterView {
                name: w.printer.clone(),
                state: PrinterState::Unknown,
                reason: None,
                os_queue: None,
                stalled: w.jobs_in_printer > 0,
                stalled_since: (w.jobs_in_printer > 0)
                    .then_some(w.stuck_since.or(station.last_seen))
                    .flatten(),
                pages_printed: w.pages_printed,
                jobs_done: w.jobs_done,
                jobs_in_printer: w.jobs_in_printer,
                last_printed_at: w.last_printed_at,
            });
        }
    }
    StationView {
        name: station.name,
        online: station.online,
        version: station.version,
        last_seen: station.last_seen,
        rooms,
        empty_rooms: Vec::new(),
        printers,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_source_is_one_page() {
        assert_eq!(estimate_pages(""), 1);
        assert_eq!(estimate_pages("\n\n\n"), 1);
    }

    #[test]
    fn short_listing_is_one_page() {
        let src = "int main() {\n    return 0;\n}\n";
        assert_eq!(estimate_pages(src), 1);
    }

    #[test]
    fn long_lines_wrap_into_more_visual_lines() {
        let line = "x".repeat(270);
        assert_eq!(estimate_pages_with(&line, 90, 54), 1);
        let many = vec![line.as_str(); 54].join("\n");
        assert_eq!(estimate_pages_with(&many, 90, 54), 3);
    }

    /// A page the station fills (108 columns by 58 lines) is one page, not
    /// the 1.4 pages an estimate on a narrower page would refuse.
    #[test]
    fn a_full_station_page_is_one_page() {
        let page = vec!["x".repeat(108); 58].join("\n");
        assert_eq!(estimate_pages(&page), 1);
        let over = vec!["x".repeat(109); 58].join("\n");
        assert_eq!(estimate_pages(&over), 2);
    }

    /// CJK prints two columns wide, so a line of Chinese comments wraps where
    /// the same number of ASCII characters would not. Counting characters
    /// let a 540-line file pass a 10-page limit and print on 18.
    #[test]
    fn cjk_counts_double_width() {
        let line = format!("// {}", "注释".repeat(30));
        assert_eq!(display_width(&line), 123);
        let src = vec![line.as_str(); 540].join("\n");
        assert_eq!(estimate_pages(&src), 19);
    }

    #[test]
    fn tabs_and_carriage_returns_count_as_the_station_lays_them_out() {
        assert_eq!(display_width("\tx"), 5);
        assert_eq!(display_width("ab\tc"), 5);
        assert_eq!(display_width("int x;\r"), 6);
    }

    #[test]
    fn pagination_rounds_up() {
        let src = vec!["line"; 55].join("\n");
        assert_eq!(estimate_pages_with(&src, 90, 54), 2);
    }

    fn station(online: bool, printers: Vec<PrinterHealth>) -> StationRow {
        StationRow {
            name: "global/hall".into(),
            printers,
            version: None,
            queue_seen: None,
            last_seen: None,
            online,
        }
    }

    fn health(name: &str, state: PrinterState) -> PrinterHealth {
        PrinterHealth {
            name: name.into(),
            state,
            reason: None,
            os_queue: None,
            error_since: (state == PrinterState::Error).then_some(5.0),
        }
    }

    fn work(printer: &str, in_printer: i64, stuck: i64) -> PrinterWork {
        PrinterWork {
            station: "global/hall".into(),
            printer: printer.into(),
            pages_printed: 40,
            jobs_done: 4,
            jobs_in_printer: in_printer,
            jobs_stuck: stuck,
            stuck_since: (stuck > 0).then_some(7.0),
            last_printed_at: Some(1.0),
        }
    }

    #[test]
    fn a_printer_is_stalled_in_error_holding_a_stuck_job_or_on_a_lost_station() {
        let view = station_view(
            station(
                true,
                vec![
                    health("a", PrinterState::Ready),
                    health("b", PrinterState::Error),
                    health("c", PrinterState::Busy),
                ],
            ),
            vec!["Hall A".into()],
            &[work("a", 1, 0), work("c", 1, 1)],
        );
        let stalled: Vec<_> = view
            .printers
            .iter()
            .map(|p| (p.name.as_str(), p.stalled))
            .collect();
        assert_eq!(stalled, [("a", false), ("b", true), ("c", true)]);
        let since: Vec<_> = view.printers.iter().map(|p| p.stalled_since).collect();
        assert_eq!(since, [None, Some(5.0), Some(7.0)]);
        assert_eq!(view.printers[0].pages_printed, 40);
        assert_eq!(view.printers[1].pages_printed, 0);
        assert_eq!(view.rooms, ["Hall A"]);

        let offline = station_view(
            station(false, vec![health("a", PrinterState::Ready)]),
            Vec::new(),
            &[work("a", 2, 0), work("gone", 1, 0)],
        );
        let stalled: Vec<_> = offline
            .printers
            .iter()
            .map(|p| (p.name.as_str(), p.stalled))
            .collect();
        assert_eq!(
            stalled,
            [("a", true), ("gone", true)],
            "a printer no longer reported still shows its jobs"
        );

        let gone = station_view(
            station(false, vec![health("a", PrinterState::Error)]),
            Vec::new(),
            &[],
        );
        assert!(
            !gone.printers[0].stalled,
            "an error a station last reported before it went offline is nobody's task"
        );
    }
}
