//! Stored or configured data that does not deserialize is an error, never a
//! silent default. A config, a storage record or a column the host wrote
//! that fails to parse means something upstream is broken (a bad write, a
//! schema the code no longer reads); turning it into `Default::default()`
//! judges with the wrong limits, hands a contestant fresh tokens, or drops
//! secrets, and nothing reports it.
//!
//! The guard reads every crate's and plugin's source and fires on a
//! `serde_json::from_*` or `toml::from_*` call whose result goes straight
//! (through `.ok()` and its `Option` combinators) into `.unwrap_or_default()`,
//! `.unwrap_or(..)` or `.unwrap_or_else(..)`. An `unwrap_or_else` that
//! panics is a test's assertion and passes. Test trees (`tests/`) and the test
//! harness crate are not read: a test that parses wrongly fails its own
//! assertions.
//!
//! The right path: propagate with `?`, through a typed helper where one exists
//! (`ConfigResult::parse`, `Storage::get_json`), or match the `Err` arm
//! explicitly and say there what the caller gets instead.

use repo_guards::{
    Finding, assert_no_findings, line_at, matching_close, relative, source_files,
    without_line_comments,
};

const FIX: &str = "propagate the parse error with `?` (in a plugin, through \
    `ConfigResult::parse` or `host.storage.get_json`), or `match` the `Err` arm \
    and say there what the caller gets instead";

const DESERIALIZERS: &[&str] = &["serde_json::from_", "toml::from_"];

/// The lines of `code` where a deserialization falls back to a default.
fn silent_fallbacks(code: &str) -> Vec<usize> {
    let code = without_line_comments(code);
    let mut lines = Vec::new();
    for prefix in DESERIALIZERS {
        let mut from = 0;
        while let Some(found) = code[from..].find(prefix) {
            let start = from + found;
            from = start + prefix.len();
            if let Some(after) = call_end(&code, from)
                && defaults_after(&code[after..])
            {
                lines.push(line_at(&code, start));
            }
        }
    }
    lines.sort_unstable();
    lines
}

/// The offset past the argument list of the call whose name continues at
/// `at`: `value(..)`, `str::<T>(..)`.
fn call_end(code: &str, mut at: usize) -> Option<usize> {
    let bytes = code.as_bytes();
    while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
        at += 1;
    }
    if code[at..].starts_with("::<") {
        at = matching_close(code, at + 2)?;
    }
    (bytes.get(at) == Some(&b'(')).then(|| matching_close(code, at))?
}

/// Whether the chain that continues `rest` ends in a default: `.ok()`, the
/// `Option` combinators after it and closing parentheses of the closure the
/// call sits in are skipped, then an `unwrap_or*` that does not panic fires.
fn defaults_after(rest: &str) -> bool {
    let mut rest = rest;
    let mut optional = false;
    loop {
        rest = rest.trim_start();
        if let Some(tail) = rest.strip_prefix(".ok()") {
            optional = true;
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix(')') {
            rest = tail;
        } else if optional
            && let Some(name) = [".and_then(", ".map(", ".filter("]
                .iter()
                .find(|c| rest.starts_with(**c))
        {
            let open = name.len() - 1;
            let Some(close) = matching_close(rest, open) else {
                return false;
            };
            rest = &rest[close..];
        } else {
            break;
        }
    }
    if rest.starts_with(".unwrap_or_default()") || rest.starts_with(".unwrap_or(") {
        return true;
    }
    if let Some(tail) = rest.strip_prefix(".unwrap_or_else") {
        let body = matching_close(tail, 0).map_or(tail, |close| &tail[..close]);
        return !body.contains("panic!");
    }
    false
}

/// Production source: every crate's `src` and every plugin's, without test
/// trees and the test harness crate.
fn production_sources() -> Vec<std::path::PathBuf> {
    source_files(&["packages", "plugins"], &["rs"])
        .into_iter()
        .filter(|p| {
            let rel = relative(p);
            !rel.starts_with("packages/test-support/")
                && !rel.starts_with("packages/repo-guards/")
                && !rel.split('/').any(|part| part == "tests")
        })
        .collect()
}

#[test]
fn stored_data_that_does_not_deserialize_is_an_error_not_a_default() {
    let mut findings = Vec::new();
    for path in production_sources() {
        let code = std::fs::read_to_string(&path).unwrap();
        for line in silent_fallbacks(&code) {
            findings.push(Finding {
                path: relative(&path),
                line,
                what: "a value that does not deserialize becomes a default".into(),
            });
        }
    }
    assert_no_findings(&findings, FIX);
}

#[test]
fn the_guard_fires_on_each_form_of_the_fallback() {
    let planted = [
        "let c: Cfg = serde_json::from_value(v).unwrap_or_default();",
        "let c: Cfg = serde_json::from_str(&s).unwrap_or(Cfg::EMPTY);",
        "let c = serde_json::from_slice::<Cfg>(&b).unwrap_or_else(|_| Cfg::default());",
        "let o = r.as_ref()\n    .and_then(|v| serde_json::from_value(v.clone()).ok())\n    .unwrap_or_default();",
        "let n = serde_json::from_str::<Hb>(&p)\n    .ok()\n    .and_then(|p| p.slots)\n    .unwrap_or(1);",
        "let m: Manifest = toml::from_str(&t).unwrap_or_default();",
    ];
    for code in planted {
        assert_eq!(silent_fallbacks(code).len(), 1, "missed: {code}");
    }
    assert_eq!(silent_fallbacks(planted[3]), vec![2]);
}

#[test]
fn the_guard_passes_propagation_panics_options_and_comments() {
    let fine = [
        "let c: Cfg = serde_json::from_value(v)?;",
        "let c: Cfg = serde_json::from_value(v).map_err(Error::from)?;",
        "let m: M = toml::from_str(&t).unwrap_or_else(|e| panic!(\"{e}\"));",
        "pub fn parse(s: &str) -> Option<Self> { serde_json::from_str(s).ok() }",
        "let body = serde_json::from_str(&b).ok();",
        "// serde_json::from_value(v).unwrap_or_default() would hide it",
        "let c = match serde_json::from_value(v) { Ok(c) => c, Err(e) => return Err(e.into()) };",
    ];
    for code in fine {
        assert!(silent_fallbacks(code).is_empty(), "flagged: {code}");
    }
}
