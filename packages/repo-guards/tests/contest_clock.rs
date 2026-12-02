//! Plugins place time on the contest's clock. An organizer can pause a
//! running contest, and its clock stands still while it is paused: elapsed
//! times leave the pause out and the end moves later by it. A plugin that
//! subtracts the contest's start from an instant itself, or compares against
//! its scheduled end, counts the pause as contest time and closes at the
//! scheduled end, while the host keeps the contest open.
//!
//! The guard reads every plugin's Rust and SQL source with comments blanked
//! and line breaks joined, so a statement split over lines reads as one. It
//! fires on:
//! - an instant minus a `start_time` (a duration `end_time - start_time` is
//!   the contest's length and passes);
//! - an `end_time` compared with `<`, `>`, `<=` or `>=`, or as the bound of a
//!   `BETWEEN`;
//! - `age(..)` or `tstzrange(..)` over a `start_time` or an `end_time`;
//! - any other read of a bare `start_time` or `end_time`, outside the
//!   contest's length. That catches a raw start selected into Rust and turned
//!   into contest time there. A read that is not contest time carries a
//!   `// raw-contest-time: <reason>` comment on its line or the line above.
//!
//! The right path: `broccoli_server_sdk::contest::elapsed_ms_sql` for an
//! elapsed time in SQL, `end_ms_sql` for the end, `instant_ms_sql` plus
//! `contest::clock` to place instants in Rust.

use repo_guards::{
    Finding, assert_no_findings, line_at, matching_close, relative, source_files,
    without_line_comments,
};

const FIX: &str = "place the time on the contest's clock: \
    `broccoli_server_sdk::contest::elapsed_ms_sql` for an elapsed time, \
    `end_ms_sql` for the end, `instant_ms_sql` and `contest::clock` in Rust";

/// The comment that exempts a read of a raw time that is not contest time,
/// with its reason after it, on the read's line or the line above it.
const EXEMPT: &str = "raw-contest-time:";

/// How many [`EXEMPT`] comments the plugins carry. A new one changes this
/// number, so it shows up in review as a change to this guard.
const EXEMPT_SITES: usize = 2;

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The code with comments blanked and every line break (and a string's `\`
/// continuation) turned into a space, so offsets still map to lines.
fn flatten(code: &str) -> String {
    let code = without_line_comments(code);
    let mut out = code.into_bytes();
    for i in 0..out.len() {
        if out[i] == b'\n' || out[i] == b'\r' {
            out[i] = b' ';
            if i > 0 && out[i - 1] == b'\\' {
                out[i - 1] = b' ';
            }
        }
    }
    String::from_utf8(out).expect("only ASCII bytes were replaced")
}

/// Every offset of `word` as a whole identifier (an alias's `.` before it
/// counts as a boundary).
fn word_offsets<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    let bytes = text.as_bytes();
    text.match_indices(word)
        .map(|(at, _)| at)
        .filter(move |&at| {
            let before = at.checked_sub(1).map(|i| bytes[i]);
            let after = bytes.get(at + word.len()).copied();
            !before.is_some_and(is_ident) && !after.is_some_and(is_ident)
        })
}

/// The start of the token ending at `at` (an identifier with its alias).
fn token_start(text: &str, at: usize) -> usize {
    text[..at]
        .rfind(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.'))
        .map_or(0, |i| i + 1)
}

/// The word before `at`, spaces skipped back over one `-`, if the text right
/// before `at` (spaces aside) is a minus sign.
fn subtracted_from(text: &str, at: usize) -> Option<&str> {
    let before = text[..at].trim_end();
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

/// Whether the `end_time` token ending at `end` is minus a `start_time`: the
/// contest's length.
fn starts_a_length(text: &str, end: usize) -> bool {
    let rest = text[end..].trim_start();
    let Some(rest) = rest.strip_prefix('-') else {
        return false;
    };
    let rest = rest.trim_start();
    let token = rest
        .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.'))
        .map_or(rest, |i| &rest[..i]);
    token == "start_time" || token.ends_with(".start_time")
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

/// Whether `token_at` sits inside the parentheses of a call to `func`
/// (case-insensitive) that opens before it.
fn inside_call(text: &str, token_at: usize, func: &str) -> bool {
    let lower = text[..token_at].to_ascii_lowercase();
    let Some(open) = lower.rfind(&format!("{func}(")) else {
        return false;
    };
    if open > 0 && is_ident(lower.as_bytes()[open - 1]) {
        return false;
    }
    let open = open + func.len();
    matching_close(text, open).is_none_or(|close| close > token_at)
}

/// Whether the token at `token_at` is a bound of a `BETWEEN`: the statement
/// text before it has a `BETWEEN` with no other clause keyword after it.
fn is_between_bound(text: &str, token_at: usize) -> bool {
    let before = text[..token_at].to_ascii_uppercase();
    let Some(at) = before.rfind(" BETWEEN ") else {
        return false;
    };
    let tail = &before[at + " BETWEEN ".len()..];
    let words: Vec<&str> = tail.split_whitespace().collect();
    // `x BETWEEN a AND end_time`, or `x BETWEEN end_time ...`.
    words.is_empty() || (words.len() == 2 && words[1] == "AND")
}

/// Whether the line of `at`, or the line above it, carries an [`EXEMPT`]
/// comment with a reason.
fn is_exempt(code: &str, at: usize) -> bool {
    let line = line_at(code, at);
    code.lines()
        .skip(line.saturating_sub(2))
        .take(if line > 1 { 2 } else { 1 })
        .any(|l| {
            l.split_once("//")
                .and_then(|(_, comment)| comment.split_once(EXEMPT))
                .is_some_and(|(_, reason)| !reason.trim().is_empty())
        })
}

/// Every `(offset, what)` in `code`, flattened as `text`, that reads the
/// contest's raw times.
fn raw_time_offsets(code: &str, text: &str) -> Vec<(usize, &'static str)> {
    let mut found = Vec::new();
    for at in word_offsets(text, "start_time") {
        let start = token_start(text, at);
        let mut flagged = false;
        if let Some(word) = subtracted_from(text, start) {
            if !word.ends_with("end_time") {
                found.push((at, "an instant minus the contest's start_time"));
            }
            flagged = true;
        }
        if inside_call(text, start, "age") || inside_call(text, start, "tstzrange") {
            found.push((at, "an interval built from the contest's start_time"));
            flagged = true;
        }
        if !flagged && !is_exempt(code, at) {
            found.push((at, "a read of the contest's raw start_time"));
        }
    }
    for at in word_offsets(text, "end_time") {
        let start = token_start(text, at);
        let end = at + "end_time".len();
        if is_comparison_after(&text[end..]) || is_comparison_before(&text[..start]) {
            found.push((at, "a comparison with the contest's scheduled end_time"));
        } else if is_between_bound(text, start) {
            found.push((at, "a BETWEEN bounded by the contest's scheduled end_time"));
        } else if inside_call(text, start, "age") || inside_call(text, start, "tstzrange") {
            found.push((at, "an interval built from the contest's end_time"));
        } else if !starts_a_length(text, end) && !is_exempt(code, at) {
            found.push((at, "a read of the contest's scheduled end_time"));
        }
    }
    found.sort_unstable();
    found
}

/// Every `(line, what)` in `code` that reads the contest's raw times.
fn raw_times(code: &str) -> Vec<(usize, &'static str)> {
    let text = flatten(code);
    raw_time_offsets(code, &text)
        .into_iter()
        .map(|(at, what)| (line_at(code, at), what))
        .collect()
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
fn the_plugins_carry_exactly_the_reviewed_exemptions() {
    let mut sites = Vec::new();
    for path in source_files(&["plugins"], &["rs", "sql"]) {
        let rel = relative(&path);
        if rel.contains("/e2e/") || rel.contains("/frontend/") {
            continue;
        }
        let code = std::fs::read_to_string(&path).unwrap();
        for (index, line) in code.lines().enumerate() {
            if line
                .split_once("//")
                .is_some_and(|(_, comment)| comment.contains(EXEMPT))
            {
                sites.push(format!("{rel}:{}", index + 1));
            }
        }
    }
    assert_eq!(
        sites.len(),
        EXEMPT_SITES,
        "the plugins carry {} `{EXEMPT}` comments, the guard expects {EXEMPT_SITES}: {sites:#?}\n\
         Fix: read each new one's reason, and change EXEMPT_SITES only if the read is not contest time",
        sites.len()
    );
}

#[test]
fn the_guard_fires_on_raw_elapsed_times_and_end_comparisons() {
    let planted = [
        "(EXTRACT(EPOCH FROM (s.created_at - c.start_time)) * 1000)::bigint",
        "EXTRACT(EPOCH FROM (NOW() - start_time))",
        "AND s.created_at <= c.end_time",
        "AND (c.end_time IS NULL OR c.end_time > clock_timestamp())",
        "WHERE end_time >= NOW()",
        // Split over lines, in SQL and in a Rust string.
        "s.created_at\n  - c.start_time",
        "s.created_at -\n c.start_time",
        "\"WHERE s.created_at <= \\\n c.end_time\"",
        "AND s.created_at\n <= c.end_time",
        // Intervals and ranges.
        "age(s.created_at, c.start_time)",
        "AGE(NOW(), c.start_time)",
        "s.created_at BETWEEN c.start_time AND c.end_time",
        "tstzrange(c.start_time, c.end_time) @> s.created_at",
        // A raw time selected for arithmetic elsewhere.
        "SELECT c.start_time AS st FROM contest c",
        "SELECT EXTRACT(EPOCH FROM c.start_time) * 1000 AS start_ms",
        "SELECT c.end_time FROM contest c",
        "let end = row.end_time;",
    ];
    for code in planted {
        assert!(!raw_times(code).is_empty(), "the guard misses `{code}`");
    }
}

#[test]
fn the_guard_passes_the_contest_length_the_clock_and_comments() {
    let fine = [
        "EXTRACT(EPOCH FROM (c.end_time - c.start_time)) * 1000 AS duration_ms",
        "EXTRACT(EPOCH FROM (c.end_time\n  - c.start_time)) * 1000 AS duration_ms",
        "{end} > FLOOR(EXTRACT(EPOCH FROM clock_timestamp()) * 1000)",
        "// s.created_at - c.start_time is what the clock replaces",
        "fn waits_for_its_start_time_and_never_starts() {}",
        "fn attach_start_times() {}",
        "let start_times = 3;",
    ];
    for code in fine {
        assert!(raw_times(code).is_empty(), "the guard fires on `{code}`");
    }
}

#[test]
fn an_exempt_read_passes_only_with_a_reason() {
    let read = "\"SELECT EXTRACT(EPOCH FROM c.start_time) * 1000 AS start_ms\"";
    let above = format!("// raw-contest-time: a fixed key a pause must not move\n{read}");
    let beside = format!("{read} // raw-contest-time: a fixed key");
    let no_reason = format!("// raw-contest-time:\n{read}");
    let too_far = format!("// raw-contest-time: a fixed key\n\n{read}");
    assert!(raw_times(&above).is_empty());
    assert!(raw_times(&beside).is_empty());
    assert!(!raw_times(&no_reason).is_empty());
    assert!(!raw_times(&too_far).is_empty());
    // A subtraction is never exempt.
    let minus = "// raw-contest-time: no\ns.created_at - c.start_time";
    assert!(!raw_times(minus).is_empty());
}

#[test]
fn a_finding_names_the_line_it_starts_on() {
    let code = "let a = 1;\nlet sql = \"SELECT s.created_at \\\n  - c.start_time\";\n";
    assert_eq!(
        raw_times(code),
        vec![(3, "an instant minus the contest's start_time")]
    );
}
