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
    `ConfigResult::parse` or `host.storage.get_json`), or `match` it with an `Err` \
    arm that logs the error or builds a value naming the failure, never a bare default";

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
            let Some(after) = call_end(&code, from) else {
                continue;
            };
            let scrutinee = code[..start].trim_end().ends_with("match");
            let silent = if scrutinee {
                silent_err_arm(&code[after..])
            } else {
                defaults_after(&code[after..])
            };
            if silent {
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

/// Combinators that carry a parse's result along without handling its
/// error: on a `Result` (`.map`, `.map_err`, `.and_then`) or, after `.ok()`,
/// on an `Option`.
const CARRIERS: &[&str] = &[".map(", ".map_err(", ".and_then(", ".filter(", ".ok()"];

/// Skips the carriers and the closing parentheses of the closure the call
/// sits in at the start of `rest`.
fn skip_carriers(mut rest: &str) -> &str {
    loop {
        rest = rest.trim_start();
        if let Some(tail) = rest.strip_prefix(')') {
            rest = tail;
            continue;
        }
        let Some(name) = CARRIERS.iter().find(|c| rest.starts_with(**c)) else {
            return rest;
        };
        let Some(close) = matching_close(rest, name.find('(').unwrap()) else {
            return rest;
        };
        rest = &rest[close..];
    }
}

/// Whether the chain that continues `rest` ends in a default: after the
/// carriers, an `unwrap_or*` that does not panic.
fn defaults_after(rest: &str) -> bool {
    let rest = skip_carriers(rest);
    if rest.starts_with(".unwrap_or_default()") || rest.starts_with(".unwrap_or(") {
        return true;
    }
    if let Some(tail) = rest.strip_prefix(".unwrap_or_else") {
        let body = matching_close(tail, 0).map_or(tail, |close| &tail[..close]);
        return !body.contains("panic!");
    }
    false
}

/// What an `Err` arm does when it handles the error: says so, hands it on,
/// or stops.
const HANDLES: &[&str] = &[
    "return",
    "?",
    "Err(",
    "warn!",
    "error!",
    "info!",
    "debug!",
    "trace!",
    "log.",
    "eprintln!",
    "panic!",
    "unreachable!",
    "bail!",
];

/// What an `Err` arm that chooses a default evaluates to: a `Default`, or an
/// empty or zero literal.
const DEFAULTS: &[&str] = &[
    "0",
    "None",
    "false",
    "true",
    "()",
    "\"\"",
    "vec![]",
    "Vec::new()",
    "String::new()",
    "HashMap::new()",
    "BTreeMap::new()",
    "HashSet::new()",
    "BTreeSet::new()",
    "Value::Null",
    "json!(null)",
];

/// Whether an `Err` arm's body chooses a default: a `default()` call, or one
/// of [`DEFAULTS`] as its value.
fn is_default(body: &str) -> bool {
    let value = body
        .trim()
        .trim_start_matches('{')
        .trim_end_matches('}')
        .trim()
        .trim_end_matches([',', ';'])
        .trim();
    value.contains("default()")
        || DEFAULTS
            .iter()
            .any(|d| value.ends_with(d) && value.len() <= d.len() + 20)
}

/// Whether the `match` over a parse that continues `rest` (its carriers,
/// then its arms) has an `Err` arm that chooses a default and neither logs,
/// returns nor hands the error on. An arm that builds a value of its own (a
/// named error, a description) says what the caller gets.
fn silent_err_arm(rest: &str) -> bool {
    let rest = skip_carriers(rest);
    if !rest.starts_with('{') {
        return false;
    }
    let Some(close) = matching_close(rest, 0) else {
        return false;
    };
    let arms = &rest[1..close - 1];
    let Some(err) = arms.find("Err(") else {
        return false;
    };
    let Some(arrow) = arms[err..].find("=>") else {
        return false;
    };
    let body = arms[err + arrow + 2..].trim_start();
    let body = if body.starts_with('{') {
        matching_close(body, 0).map_or(body, |end| &body[..end])
    } else {
        body.split(',').next().unwrap_or(body)
    };
    is_default(body) && !HANDLES.iter().any(|h| body.contains(h))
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
        "let n = serde_json::from_str::<W>(&raw).map(|j| j.total()).unwrap_or(0);",
        "*slot = serde_json::from_value(v).unwrap_or_default();",
        "let c = match serde_json::from_value(v) { Ok(c) => c, Err(_) => Cfg::default() };",
        "let c = match serde_json::from_value(v) {\n    Ok(c) => c,\n    Err(_) => {\n        Cfg::default()\n    }\n};",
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
        "let c = match serde_json::from_value(v) { Ok(c) => c, Err(e) => { tracing::warn!(error = %e, \"x\"); Cfg::default() } };",
        "let c = serde_json::from_value(v).map_err(|e| Error::Parse(e))?;",
        "let e = match serde_json::from_str::<Body>(&t) { Ok(b) => b.code, Err(_) => Code::UNSTRUCTURED.to_string() };",
        "let c = match toml::from_str(&t) { Ok(c) => c, Err(e) => { eprintln!(\"{e}\"); Cfg::default() } };",
    ];
    for code in fine {
        assert!(silent_fallbacks(code).is_empty(), "flagged: {code}");
    }
}
