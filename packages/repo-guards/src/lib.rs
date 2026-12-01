//! Guards that read the repository itself, run by `cargo test`: scans of the
//! source of every crate, plugin and script, and the crate graph. Each guard
//! is one file under `tests/`, with planted violations that show it fires;
//! this library holds the scanning they share. `AGENTS.md` lists every guard
//! with the one-line fix for when it fires.

use std::fmt;
use std::path::{Path, PathBuf};

/// The repository root: this crate lives at `packages/repo-guards`.
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("packages/repo-guards sits two levels below the root")
        .to_path_buf()
}

/// Directories no guard reads: build output, installed packages, vendored
/// code and generated files.
const SKIPPED_DIRS: &[&str] = &[
    "target",
    "node_modules",
    "dist",
    "coverage",
    ".git",
    ".react-router",
    "third_party",
];

/// Every file under `roots` (relative to the repository root) whose
/// extension is one of `extensions`, or whose name is one of them, sorted.
pub fn source_files(roots: &[&str], extensions: &[&str]) -> Vec<PathBuf> {
    let root = repo_root();
    let mut out = Vec::new();
    for dir in roots {
        walk(&root.join(dir), extensions, &mut out);
    }
    out.sort();
    out
}

fn walk(path: &Path, extensions: &[&str], out: &mut Vec<PathBuf>) {
    if path.is_file() {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if extensions.contains(&ext) || extensions.contains(&name) {
            out.push(path.to_path_buf());
        }
        return;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let child = entry.path();
        let name = entry.file_name();
        if child.is_dir() && SKIPPED_DIRS.contains(&name.to_str().unwrap_or("")) {
            continue;
        }
        walk(&child, extensions, out);
    }
}

/// `path` relative to the repository root, with `/` separators.
pub fn relative(path: &Path) -> String {
    let root = repo_root();
    path.strip_prefix(&root)
        .unwrap_or(path)
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// One place a guard fires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub path: String,
    pub line: usize,
    pub what: String,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.path, self.line, self.what)
    }
}

/// Fails with every finding and the guard's fix when there are any.
pub fn assert_no_findings(findings: &[Finding], fix: &str) {
    if findings.is_empty() {
        return;
    }
    let list = findings
        .iter()
        .map(|f| format!("  {f}"))
        .collect::<Vec<_>>()
        .join("\n");
    panic!("{} finding(s):\n{list}\n\nFix: {fix}", findings.len());
}

/// The 1-based line `offset` falls on.
pub fn line_at(text: &str, offset: usize) -> usize {
    text[..offset].bytes().filter(|&b| b == b'\n').count() + 1
}

/// How a language writes comments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentStyle {
    /// `//` and `/* */`: Rust, TypeScript, JavaScript.
    Slash,
    /// `#`: shell, TOML, YAML, justfile.
    Hash,
}

impl CommentStyle {
    pub fn of(path: &Path) -> Option<Self> {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
            "rs" | "ts" | "tsx" | "js" | "mjs" | "cjs" => Some(Self::Slash),
            "sh" | "toml" | "yml" | "yaml" => Some(Self::Hash),
            _ if name == "justfile" || name.starts_with("Dockerfile") => Some(Self::Hash),
            _ => None,
        }
    }
}

/// The comment on one line, if any: the text after the comment opener, or
/// the whole line inside a block comment. Lines inside a block comment are
/// recognised by their leading `*`, the way every block comment here is
/// written.
pub fn comment_of(line: &str, style: CommentStyle) -> Option<&str> {
    let trimmed = line.trim_start();
    match style {
        CommentStyle::Slash => {
            if trimmed.starts_with('*') || trimmed.starts_with("/*") || trimmed.starts_with("//") {
                return Some(trimmed);
            }
            let bytes = line.as_bytes();
            (1..bytes.len()).find_map(|i| {
                let starts = bytes[i - 1] == b'/' && matches!(bytes[i], b'/' | b'*');
                // A `//` after a `:` is a URL, not a comment.
                let before = if i >= 2 { bytes[i - 2] } else { b' ' };
                (starts && matches!(before, b' ' | b'\t' | b';' | b',' | b')' | b'{' | b'}'))
                    .then(|| &line[i - 1..])
            })
        }
        CommentStyle::Hash => {
            if trimmed.starts_with('#') {
                // A shebang is not a comment.
                return (!trimmed.starts_with("#!")).then_some(trimmed);
            }
            line.find(" #").map(|i| &line[i + 1..])
        }
    }
}

/// `code` with every `//` comment blanked to spaces, so a scan for code
/// never matches a comment that quotes it. Offsets and lines are kept.
pub fn without_line_comments(code: &str) -> String {
    code.split_inclusive('\n')
        .map(|line| match comment_of(line, CommentStyle::Slash) {
            Some(comment) => {
                let start = line.len() - comment.len();
                let kept = &line[..start];
                let blank: String = line[start..]
                    .chars()
                    .map(|c| if c == '\n' { '\n' } else { ' ' })
                    .collect();
                format!("{kept}{blank}")
            }
            None => line.to_string(),
        })
        .collect()
}

/// The offset just past the bracket that closes the one at `open`, which
/// must be `(`, `[`, `{` or `<`. Brackets inside string literals count too;
/// the scans that use this read code where that does not matter.
pub fn matching_close(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let (o, c) = match bytes.get(open)? {
        b'(' => (b'(', b')'),
        b'[' => (b'[', b']'),
        b'{' => (b'{', b'}'),
        b'<' => (b'<', b'>'),
        _ => return None,
    };
    let mut depth = 0usize;
    for (i, &b) in bytes.iter().enumerate().skip(open) {
        if b == o {
            depth += 1;
        } else if b == c {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_are_found_after_code_but_not_in_urls() {
        let s = CommentStyle::Slash;
        assert_eq!(comment_of("let x = 1; // why", s), Some("// why"));
        assert_eq!(comment_of("   /// doc", s), Some("/// doc"));
        assert_eq!(
            comment_of("  * inside a block", s),
            Some("* inside a block")
        );
        assert_eq!(comment_of(r#"let u = "http://x";"#, s), None);
        let h = CommentStyle::Hash;
        assert_eq!(comment_of("#!/usr/bin/env bash", h), None);
        assert_eq!(comment_of("  # note", h), Some("# note"));
        assert_eq!(comment_of("run x # note", h), Some("# note"));
        assert_eq!(comment_of("echo ${#arr[@]}", h), None);
    }

    #[test]
    fn line_comments_blank_without_moving_offsets() {
        let code = "a(); // b()\nc();\n";
        let blanked = without_line_comments(code);
        assert_eq!(blanked.len(), code.len());
        assert!(!blanked.contains("b()"));
        assert!(blanked.contains("c();"));
    }

    #[test]
    fn brackets_match_across_nesting() {
        let t = "f(a(b), [c])";
        assert_eq!(matching_close(t, 1), Some(t.len()));
        assert_eq!(matching_close("x::<Vec<u8>>(", 3), Some(12));
    }
}
