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
pub struct ArbitraryJobRequest {
    /// Problem the code was written against, when printed from a contest
    /// problem page. Combined with the route's contest to label the printout.
    #[serde(default)]
    pub problem_id: Option<i32>,
    pub filename: String,
    #[serde(default)]
    pub language: Option<String>,
    pub source: String,
}

/// A station's check-in. The station's name comes from its credential.
#[derive(Debug, Clone, Deserialize)]
pub struct HeartbeatRequest {
    #[serde(default)]
    pub printers: Vec<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub queue_seen: Option<i32>,
}

/// The printer the job prints on. The claiming station comes from its
/// credential.
#[derive(Debug, Clone, Deserialize)]
pub struct ClaimRequest {
    pub printer: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StatusRequest {
    pub status: StationReport,
    #[serde(default)]
    pub pages: Option<i32>,
    #[serde(default)]
    pub error: Option<String>,
}

/// A print job without its source body.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobRow {
    pub id: i64,
    pub contest_id: Option<i32>,
    pub user_id: i32,
    pub username: String,
    pub display_name: Option<String>,
    pub problem_label: Option<String>,
    pub submission_id: Option<i32>,
    pub language: String,
    pub filename: String,
    pub pages_est: Option<i32>,
    pub pages: Option<i32>,
    pub target_printer: Option<String>,
    pub status: JobStatus,
    pub claimed_by: Option<String>,
    pub claimed_printer: Option<String>,
    pub error: Option<String>,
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
    /// Whether the claim is older than the lease, read for the staff queue.
    #[serde(default, skip_serializing)]
    pub lease_expired: bool,
    /// The moves staff may make on the job now, filled for the staff queue.
    #[serde(default)]
    pub actions: Vec<StaffMove>,
}

/// A claimable job handed to a station, source included.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StationJob {
    pub id: i64,
    pub contest_id: Option<i32>,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StationRow {
    pub name: String,
    #[serde(default)]
    pub printers: serde_json::Value,
    pub version: Option<String>,
    pub queue_seen: Option<i32>,
    pub last_seen: Option<f64>,
    pub online: bool,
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
}
