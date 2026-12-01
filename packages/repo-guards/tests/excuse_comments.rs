//! No comment excuses the code under it. A comment that says the code is a
//! workaround, a hack, temporary, "for now", a TODO, or a copy kept "in sync"
//! with another copy tells the next reader the code is wrong and leaves it
//! wrong; an agent that reads one copies the excuse along with the code.
//! Explanatory comments that state a rule and its reason stay welcome: the
//! guard reads only for the excuse genre.
//!
//! Fix the code, or open a GitHub issue for the work and delete the comment.
//! A copy that a boundary forces (WASM guest and host, cargo's per-tree test
//! binaries) is pinned by a drift test instead of a promise: its comment says
//! `pinned by <test>`, which the guard accepts, and it gets an entry in
//! `docs/plans/dedup-backlog.md`.

use repo_guards::{CommentStyle, Finding, assert_no_findings, comments, relative, source_files};

const FIX: &str = "fix the code or open a GitHub issue and delete the comment; \
    a copy a boundary forces names its drift test (`pinned by <test>`) and gets \
    a docs/plans/dedup-backlog.md entry";

/// Markers that are written in capitals when they are excuses.
const CAPITAL_MARKERS: &[&str] = &["TODO", "FIXME", "XXX", "HACK"];

/// Phrases that only ever excuse, matched without regard to case, as whole
/// words. Words that are also domain language ("hack" is a Codeforces
/// phase, "mirror" a download source) are left out.
const PHRASES: &[&str] = &[
    "workaround",
    "for now",
    "stopgap",
    "band-aid",
    "temporary fix",
    "temporary workaround",
    "temporary solution",
];

/// A promise to keep two copies equal: one of these words, then `in sync`
/// within a few words, anywhere in one comment block.
const KEEP_WORDS: &[&str] = &["keep", "keeps", "kept", "keeping"];
const IN_SYNC: &str = "in sync";

/// The comment that accepts a copy: it names the test that pins it.
const PINNED: &str = "pinned by";

fn is_word_at(text: &str, start: usize, len: usize) -> bool {
    let bytes = text.as_bytes();
    let before = start.checked_sub(1).map(|i| bytes[i]);
    let after = bytes.get(start + len).copied();
    let edge = |b: Option<u8>| b.is_none_or(|b| !b.is_ascii_alphanumeric() && b != b'_');
    // `\XXXX` is an escape sequence, not a marker.
    edge(before) && edge(after) && before != Some(b'\\')
}

fn find_word(text: &str, word: &str) -> bool {
    let mut from = 0;
    while let Some(i) = text[from..].find(word) {
        if is_word_at(text, from + i, word.len()) {
            return true;
        }
        from += i + word.len();
    }
    false
}

/// The excuse a comment makes, if it makes one.
fn excuse_in(comment: &str) -> Option<&'static str> {
    if let Some(marker) = CAPITAL_MARKERS.iter().find(|m| find_word(comment, m)) {
        return Some(marker);
    }
    let lower = comment.to_lowercase();
    PHRASES.iter().copied().find(|p| find_word(&lower, p))
}

/// The line of a block that promises to keep a copy `in sync`: a keep word
/// at most five words before it, across the block's lines.
fn keeps_in_sync(block: &[(usize, &str)]) -> Option<usize> {
    let mut words: Vec<(usize, String)> = Vec::new();
    for (line, comment) in block {
        for word in comment.split(|c: char| !c.is_alphanumeric()) {
            if !word.is_empty() {
                words.push((*line, word.to_lowercase()));
            }
        }
    }
    let sync: Vec<&str> = IN_SYNC.split(' ').collect();
    (0..words.len().saturating_sub(1)).find_map(|i| {
        let at_sync = words[i].1 == sync[0] && words[i + 1].1 == sync[1];
        let kept = words[i.saturating_sub(5)..i]
            .iter()
            .any(|(_, w)| KEEP_WORDS.contains(&w.as_str()));
        (at_sync && kept).then_some(words[i].0)
    })
}

/// Every excuse in `text`, by line, written in `style`. A comment block
/// (consecutive comment lines) that says `pinned by` makes none.
fn excuses(text: &str, style: CommentStyle) -> Vec<(usize, &'static str)> {
    let mut found = Vec::new();
    let mut block: Vec<(usize, &str)> = Vec::new();
    let mut flush = |block: &mut Vec<(usize, &str)>| {
        let pinned = block.iter().any(|(_, c)| c.to_lowercase().contains(PINNED));
        if !pinned {
            for (line, comment) in block.iter() {
                if let Some(excuse) = excuse_in(comment) {
                    found.push((*line, excuse));
                }
            }
            if let Some(line) = keeps_in_sync(block) {
                found.push((line, "keep ... in sync"));
            }
        }
        block.clear();
    };
    for (i, comment) in comments(text, style).into_iter().enumerate() {
        match comment {
            Some(comment) => block.push((i + 1, comment)),
            None => flush(&mut block),
        }
    }
    flush(&mut block);
    found
}

/// Generated files, translations and the guards' own sources (which name
/// the phrases) are not read.
fn skipped(rel: &str) -> bool {
    rel.starts_with("packages/repo-guards/")
        || rel == "packages/web-sdk/src/api/schema.ts"
        || rel.ends_with(".gen.ts")
        || rel == "pnpm-lock.yaml"
}

#[test]
fn no_comment_excuses_the_code_under_it() {
    let files = source_files(
        &[
            "packages",
            "plugins",
            "scripts",
            "release",
            "eslint-rules",
            ".github",
            "justfile",
            "Cargo.toml",
            "docker-compose.yaml",
            "docker-compose.e2e.yml",
            "eslint.config.js",
            "Dockerfile.server",
            "Dockerfile.worker",
        ],
        &[
            "rs",
            "ts",
            "tsx",
            "js",
            "mjs",
            "cjs",
            "sh",
            "toml",
            "yml",
            "yaml",
            "justfile",
            "Dockerfile.server",
            "Dockerfile.worker",
        ],
    );
    let mut findings = Vec::new();
    for path in files {
        let rel = relative(&path);
        if skipped(&rel) {
            continue;
        }
        let Some(style) = CommentStyle::of(&path) else {
            continue;
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for (line, excuse) in excuses(&text, style) {
            findings.push(Finding {
                path: rel.clone(),
                line,
                what: format!("the comment excuses the code ({excuse:?})"),
            });
        }
    }
    assert_no_findings(&findings, FIX);
}

#[test]
fn the_guard_fires_on_each_excuse() {
    let planted = [
        "let x = 1; // TODO: handle the error",
        "// FIXME this leaks",
        "/// HACK until the host learns to batch.",
        "// Workaround for the plugin returning null.",
        "/*\n * Temporary fix: skip the second pass.\n */",
        "// Use the default for now.",
        "// Keep this in sync with plugins/alpha/src/score.rs.",
        "// Keep this table\n// in sync with plugins/alpha/src/score.rs.",
        "/* A workaround\n   until the host batches. */",
    ];
    for code in planted {
        assert_eq!(
            excuses(code, CommentStyle::Slash).len(),
            1,
            "missed: {code}"
        );
    }
    assert_eq!(
        excuses("set -e # a workaround for bash 3", CommentStyle::Hash).len(),
        1
    );
}

#[test]
fn the_guard_passes_explanations_code_and_pinned_copies() {
    let fine = [
        "// The plugin hides the verdict until results are released.",
        "let todo_list = vec![]; // the contestant's own list",
        r#"let s = "TODO"; let t = "for now";"#,
        "/// Decodes `\\XXXX` escapes into the real identifier.",
        "// Writes to a temporary file, so memory stays bounded.",
        "// The hackathon contest type.",
        "// A hack (a challenge of another contestant's solution) ends the phase.",
        "// The mirror of the package registry the bundle carries.",
        "// The clocks are in sync with the database's.",
        "*slot = value; let s = \"for now\";",
        "// A copy of `Verdict::rank` across the WASM boundary,\n// pinned by `rank_matches_host`: keep it in sync.",
    ];
    for code in fine {
        assert!(
            excuses(code, CommentStyle::Slash).is_empty(),
            "flagged: {code}"
        );
    }
}
