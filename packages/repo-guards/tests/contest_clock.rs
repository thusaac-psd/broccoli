//! Plugins place time on the contest's clock. An organizer can pause a
//! running contest, and its clock stands still while it is paused: elapsed
//! times leave the pause out and the end moves later by it. A plugin that
//! subtracts the contest's start from an instant itself, or compares against
//! its scheduled end, counts the pause as contest time and closes at the
//! scheduled end, while the host keeps the contest open.
//!
//! The guard reads every plugin's Rust and SQL source and fires on an instant
//! minus a `start_time` (a duration `end_time - start_time` is the contest's
//! length and passes), and on an `end_time` compared with `<`, `>`, `<=` or
//! `>=`. Comments are not read.
//!
//! The right path: `broccoli_server_sdk::contest::elapsed_ms_sql` for an
//! elapsed time in SQL, `end_ms_sql` for the end, and `contest::clock` for
//! the clock in Rust.

use repo_guards::{Finding, assert_no_findings, relative, source_files, without_line_comments};

const FIX: &str = "place the time on the contest's clock: \
    `broccoli_server_sdk::contest::elapsed_ms_sql` for an elapsed time, \
    `end_ms_sql` for the end, `contest::clock` in Rust";

/// The word before `at` in `line`, skipping spaces back over one `-`, if the
/// text right before `at` (spaces aside) is a minus sign.
fn subtracted_from(line: &str, at: usize) -> Option<&str> {
    let before = line[..at].trim_end();
    let before = before.strip_suffix('-')?;
    if before.ends_with('-') || before.ends_with('<') {
        return None;
    }
    let before = before.trim_end().trim_end_matches(')');
    let start = before
        .rfind(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.' || c == '('))
        .map_or(0, |i| i + 1);
    Some(&before[start..])
}

fn is_comparison_after(rest: &str) -> bool {
    let rest = rest.trim_start();
    (rest.starts_with('<') || rest.starts_with('>'))
        && !rest.starts_with("<<")
        && !rest.starts_with(">>")
}

fn is_comparison_before(before: &str) -> bool {
    let before = before.trim_end();
    (before.ends_with('<')
        || before.ends_with('>')
        || before.ends_with("<=")
        || before.ends_with(">="))
        && !before.ends_with("->")
        && !before.ends_with("=>")
}

/// Every `(line, what)` in `code` that reads the contest's raw times.
fn raw_times(code: &str) -> Vec<(usize, &'static str)> {
    let code = without_line_comments(code);
    let mut found = Vec::new();
    for (index, line) in code.lines().enumerate() {
        let mut from = 0;
        while let Some(i) = line[from..].find("start_time") {
            let at = from + i;
            from = at + "start_time".len();
            let token_start = line[..at]
                .rfind(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.'))
                .map_or(0, |i| i + 1);
            if let Some(word) = subtracted_from(line, token_start)
                && !word.ends_with("end_time")
            {
                found.push((index + 1, "an instant minus the contest's start_time"));
            }
        }
        let mut from = 0;
        while let Some(i) = line[from..].find("end_time") {
            let at = from + i;
            from = at + "end_time".len();
            let token_start = line[..at]
                .rfind(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.'))
                .map_or(0, |i| i + 1);
            if is_comparison_after(&line[from..]) || is_comparison_before(&line[..token_start]) {
                found.push((
                    index + 1,
                    "a comparison with the contest's scheduled end_time",
                ));
            }
        }
    }
    found
}

#[test]
fn plugins_read_the_contest_clock_not_its_raw_times() {
    let mut findings = Vec::new();
    for path in source_files(&["plugins"], &["rs", "sql"]) {
        let rel = relative(&path);
        if rel.contains("/e2e/") || rel.contains("/frontend/") {
            continue;
        }
        let code = std::fs::read_to_string(&path).unwrap();
        for (line, what) in raw_times(&code) {
            findings.push(Finding {
                path: rel.clone(),
                line,
                what: what.to_string(),
            });
        }
    }
    assert_no_findings(&findings, FIX);
}

#[test]
fn the_guard_fires_on_raw_elapsed_times_and_end_comparisons() {
    let planted = [
        "(EXTRACT(EPOCH FROM (s.created_at - c.start_time)) * 1000)::bigint",
        "EXTRACT(EPOCH FROM (NOW() - start_time))",
        "AND s.created_at <= c.end_time",
        "AND (c.end_time IS NULL OR c.end_time > clock_timestamp())",
        "WHERE end_time >= NOW()",
    ];
    for code in planted {
        assert!(!raw_times(code).is_empty(), "the guard misses `{code}`");
    }
}

#[test]
fn the_guard_passes_the_contest_length_the_clock_and_comments() {
    let fine = [
        "EXTRACT(EPOCH FROM (c.end_time - c.start_time)) * 1000 AS duration_ms",
        "SELECT EXTRACT(EPOCH FROM c.start_time) * 1000 AS start_ms",
        "{end} > FLOOR(EXTRACT(EPOCH FROM clock_timestamp()) * 1000)",
        "let end_time = row.end_time;",
        "// s.created_at - c.start_time is what the clock replaces",
        "row.end_time.map(|e| e as i64)",
    ];
    for code in fine {
        assert!(raw_times(code).is_empty(), "the guard fires on `{code}`");
    }
}
