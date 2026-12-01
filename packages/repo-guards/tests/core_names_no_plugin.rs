//! The core names no shipped plugin.
//!
//! The host knows nothing about individual plugins: no Rust source or
//! manifest under `packages/` (the server, worker, plugin runtime, shared
//! crates, SDKs, CLIs, the test harness and the stress test) names a plugin
//! that ships under `plugins/`, in code, tests or comments. A plugin's own
//! tests live beside it, in `plugins/<plugin>/e2e`, and the core's tests use
//! the generic fixture plugins under `packages/server/tests/fixtures*`.
//!
//! The web core is held to the same rule for the code it ships: no
//! TypeScript source of the web app or the web SDK (unit tests, generated
//! files and the browser checks aside, which use a shipped plugin's ids as
//! data) names a shipped plugin. A plugin's view reaches the core only
//! through what every plugin gets: slots, the SDK's hooks (a scoreboard's
//! export table, a submit gate) and its manifest.
//!
//! The names come from the plugins themselves: each directory under
//! `plugins/` with a `plugin.toml` contributes its directory name and its
//! manifest's `name`, in both their `-` and `_` spellings, so a new plugin is
//! guarded without editing this test. A name matches as a whole token, in
//! any letter case. A name that is also an ordinary word ([`WORD_NAMES`])
//! matches only where it stands as an identifier: quoted, or a path segment.
//! The web core's counterpart is `packages/web/src/core-names-no-plugin.test.ts`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Plugin names that are also ordinary English words, so prose may use them.
const WORD_NAMES: [&str; 2] = ["cooldown", "print"];

/// Files that name a plugin, each with the reason it must.
const ALLOWED: [(&str, &str); 2] = [
    (
        "packages/server/src/migration/m0005_no_plugin_column_defaults.rs",
        "a shipped migration drops the column defaults an earlier schema named, \
         and a shipped migration is never edited",
    ),
    (
        "packages/repo-guards/tests/core_names_no_plugin.rs",
        "this guard lists the plugin names that are ordinary words",
    ),
];

fn repo_root() -> PathBuf {
    repo_guards::repo_root()
        .canonicalize()
        .expect("the repository root")
}

/// Every shipped plugin's names, lowercased, in both spellings.
fn plugin_names(root: &Path) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for entry in fs::read_dir(root.join("plugins")).expect("read plugins/") {
        let dir = entry.expect("plugins/ entry").path();
        let manifest = dir.join("plugin.toml");
        let Ok(text) = fs::read_to_string(&manifest) else {
            continue;
        };
        let parsed: toml::Table =
            toml::from_str(&text).unwrap_or_else(|e| panic!("parse {}: {e}", manifest.display()));
        let mut own = vec![dir.file_name().unwrap().to_string_lossy().into_owned()];
        if let Some(name) = parsed.get("name").and_then(|name| name.as_str()) {
            own.push(name.to_string());
        }
        for name in own {
            let name = name.to_lowercase();
            names.insert(name.replace('-', "_"));
            names.insert(name);
        }
    }
    assert!(names.len() > 4, "found the shipped plugins: {names:?}");
    names
}

/// The directories of the web core's shipped TypeScript.
const WEB_CORE_DIRS: [&str; 4] = [
    "packages/web/src",
    "packages/web/plugins",
    "packages/web/scripts",
    "packages/web-sdk/src",
];

/// Whether `name` is a shipped TypeScript source: not a unit test, not
/// generated.
fn is_web_source(name: &str) -> bool {
    (name.ends_with(".ts") || name.ends_with(".tsx"))
        && !name.ends_with(".test.ts")
        && !name.ends_with(".gen.ts")
}

/// The web core's shipped TypeScript under `dir`.
fn web_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display())) {
        let path = entry.expect("dir entry").path();
        let name = path.file_name().unwrap().to_string_lossy();
        if path.is_dir() {
            if !matches!(name.as_ref(), "node_modules" | "dist" | "build") {
                web_sources(&path, out);
            }
        } else if is_web_source(&name) {
            out.push(path);
        }
    }
}

/// The Rust sources and Cargo manifests under `dir`, build output skipped.
fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display())) {
        let path = entry.expect("dir entry").path();
        let name = path.file_name().unwrap().to_string_lossy();
        if path.is_dir() {
            if !matches!(name.as_ref(), "target" | "node_modules" | "dist") {
                sources(&path, out);
            }
        } else if name.ends_with(".rs") || name == "Cargo.toml" {
            out.push(path);
        }
    }
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Whether `line` (lowercased) names `name` as [`plugin_names`] describes.
fn line_names(line: &str, name: &str) -> bool {
    let word = WORD_NAMES.contains(&name);
    line.match_indices(name).any(|(at, _)| {
        let before = line[..at].chars().next_back();
        let after = line[at + name.len()..].chars().next();
        if word {
            let quote_or_slash = |c: Option<char>| matches!(c, Some('"' | '\'' | '/'));
            quote_or_slash(before) && quote_or_slash(after)
        } else {
            !before.is_some_and(is_token_char) && !after.is_some_and(is_token_char)
        }
    })
}

/// Every `path:line: text` of a core source under `packages/` (Rust, and
/// the web core's shipped TypeScript) that names a shipped plugin, the
/// allowed files aside.
fn naming_lines(root: &Path) -> Vec<String> {
    let names = plugin_names(root);
    let mut files = Vec::new();
    sources(&root.join("packages"), &mut files);
    for dir in WEB_CORE_DIRS {
        web_sources(&root.join(dir), &mut files);
    }
    files.sort();
    let mut found = Vec::new();
    for file in files {
        let relative = file
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if ALLOWED.iter().any(|(allowed, _)| *allowed == relative) {
            continue;
        }
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        for (number, line) in text.lines().enumerate() {
            let lower = line.to_lowercase();
            if let Some(name) = names.iter().find(|name| line_names(&lower, name)) {
                found.push(format!(
                    "{relative}:{}: names `{name}`: {}",
                    number + 1,
                    line.trim()
                ));
            }
        }
    }
    found
}

#[test]
fn no_core_source_names_a_shipped_plugin() {
    let found = naming_lines(&repo_root());
    assert!(
        found.is_empty(),
        "the core names shipped plugins; give the test a neutral name or move it \
         into the plugin's own tests (plugins/<plugin>/e2e):\n{}",
        found.join("\n")
    );
}

#[test]
fn every_allowed_file_still_needs_its_exception() {
    let root = repo_root();
    let names = plugin_names(&root);
    for (path, reason) in ALLOWED {
        let text = fs::read_to_string(root.join(path))
            .unwrap_or_else(|e| panic!("{path} ({reason}): {e}"));
        let lower = text.to_lowercase();
        assert!(
            names
                .iter()
                .any(|name| lower.lines().any(|line| line_names(line, name))),
            "{path} names no shipped plugin any more; drop it from ALLOWED"
        );
    }
}

#[test]
fn the_web_core_is_scanned_for_its_shipped_sources_only() {
    assert!(is_web_source("ScoreboardExport.tsx"));
    assert!(is_web_source("csv.ts"));
    assert!(!is_web_source("csv.test.ts"));
    assert!(!is_web_source("packs.gen.ts"));
    assert!(!is_web_source("results-export.spec.js"));
    let root = repo_root();
    let mut files = Vec::new();
    for dir in WEB_CORE_DIRS {
        web_sources(&root.join(dir), &mut files);
    }
    assert!(
        files
            .iter()
            .any(|f| f.ends_with("packages/web/src/root.tsx")),
        "the web app's sources are scanned"
    );
}

#[test]
fn a_name_matches_as_a_whole_token_and_a_word_name_only_as_an_identifier() {
    assert!(line_names("contest_type: \"alpha-judge\"", "alpha-judge"));
    assert!(line_names("see plugins/alpha-judge/src", "alpha-judge"));
    assert!(!line_names("alpha-judge-extra", "alpha-judge"));
    assert!(!line_names("my_alpha-judge", "alpha-judge"));
    let word = WORD_NAMES[0];
    assert!(!line_names(&format!("a {word} of a minute"), word));
    assert!(line_names(&format!("plugin_id: \"{word}\""), word));
    assert!(line_names(&format!("/api/v1/p/{word}/route"), word));
}
