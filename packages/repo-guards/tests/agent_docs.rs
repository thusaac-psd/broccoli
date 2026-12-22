//! The files coding agents read stay short and true. An `AGENTS.md` loads
//! whole into every session that works beside it, so it has a line budget; a
//! path or recipe it names that does not exist sends an agent looking for
//! nothing. Claude Code reads the `CLAUDE.md` beside an `AGENTS.md`, so each
//! one is a bare import of it and no rule lives in only one of the two.

use std::path::Path;

use repo_guards::{Finding, assert_no_findings, relative, repo_root, source_files};

/// The most lines an `AGENTS.md` may have.
const AGENTS_LINES: usize = 200;
/// The most lines a `SKILL.md` may have.
const SKILL_LINES: usize = 500;
const IMPORT: &str = "@AGENTS.md";

/// Directories at the root whose paths the docs name in full.
const ROOTS: &[&str] = &[
    ".agents/",
    ".claude/",
    ".github/",
    "config/",
    "docs/",
    "examples/",
    "packages/",
    "plugins/",
    "release/",
    "scripts/",
    "third_party/",
    "website/",
];

/// The text of each inline code span in `line`.
fn code_spans(line: &str) -> impl Iterator<Item = &str> {
    line.split('`').skip(1).step_by(2)
}

/// The repository path a code span names, unless it is a pattern, a
/// placeholder or a command.
fn repo_path(span: &str) -> Option<&str> {
    let plain = !span.contains(|c: char| c.is_whitespace() || "<>*{}$|…:".contains(c));
    (plain && ROOTS.iter().any(|root| span.starts_with(root))).then_some(span)
}

/// The relative targets of the Markdown links in `line`, outside code spans.
fn links(line: &str) -> Vec<String> {
    let prose: String = line.split('`').step_by(2).collect();
    prose
        .split("](")
        .skip(1)
        .filter_map(|rest| rest.split(')').next())
        .filter(|target| !target.contains("://") && !target.starts_with(['#', '/']))
        .filter_map(|target| target.split('#').next())
        .map(str::to_string)
        .collect()
}

/// The recipe a `just` command runs, when `text` is one.
fn recipe(text: &str) -> Option<&str> {
    let name = text
        .trim_start()
        .strip_prefix("just ")?
        .split_whitespace()
        .next()?;
    (!name.starts_with(['-', '<'])).then_some(name)
}

/// The recipes `justfile` defines.
fn recipes(justfile: &str) -> Vec<&str> {
    justfile
        .lines()
        .filter(|l| l.starts_with(|c: char| c.is_ascii_lowercase()) && !l.contains(":="))
        .filter_map(|l| l.split([' ', ':']).next())
        .collect()
}

/// What is wrong with the references in one file, by line.
fn broken_references(
    text: &str,
    recipes: &[&str],
    exists: impl Fn(&str) -> bool,
    linked: impl Fn(&str) -> bool,
) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut in_code = false;
    for (i, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        let commands: Vec<&str> = if in_code {
            vec![line]
        } else {
            code_spans(line).collect()
        };
        for name in commands.into_iter().filter_map(recipe) {
            if !recipes.contains(&name) {
                out.push((i + 1, format!("the justfile has no recipe `{name}`")));
            }
        }
        if in_code {
            continue;
        }
        for path in code_spans(line).filter_map(repo_path) {
            if !exists(path) {
                out.push((i + 1, format!("`{path}` does not exist")));
            }
        }
        for target in links(line) {
            if !linked(&target) {
                out.push((i + 1, format!("the link to `{target}` leads nowhere")));
            }
        }
    }
    out
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

fn agent_files() -> Vec<std::path::PathBuf> {
    let mut files = source_files(&["."], &["AGENTS.md"]);
    files.extend(source_files(&[".agents"], &["md"]));
    files
}

#[test]
fn agent_files_fit_their_line_budget() {
    let mut findings = Vec::new();
    for path in agent_files() {
        let budget = match path.file_name().and_then(|n| n.to_str()) {
            Some("AGENTS.md") => AGENTS_LINES,
            _ => SKILL_LINES,
        };
        let lines = read(&path).lines().count();
        if lines > budget {
            findings.push(Finding {
                path: relative(&path),
                line: budget + 1,
                what: format!("{lines} lines, over the budget of {budget}"),
            });
        }
    }
    assert_no_findings(
        &findings,
        "move what covers one directory into an `AGENTS.md` there (with its \
         `CLAUDE.md`), and a procedure into a skill",
    );
}

#[test]
fn every_agents_file_has_a_claude_file_that_imports_it() {
    let mut findings = Vec::new();
    for (name, twin) in [("AGENTS.md", "CLAUDE.md"), ("CLAUDE.md", "AGENTS.md")] {
        for path in source_files(&["."], &[name]) {
            let other = path.with_file_name(twin);
            if !other.is_file() {
                findings.push(Finding {
                    path: relative(&path),
                    line: 1,
                    what: format!("no `{twin}` beside it"),
                });
            }
            if name == "CLAUDE.md" && read(&path).trim() != IMPORT {
                findings.push(Finding {
                    path: relative(&path),
                    line: 1,
                    what: "holds more than the import".into(),
                });
            }
        }
    }
    assert_no_findings(
        &findings,
        "write rules in `AGENTS.md`, and make the `CLAUDE.md` beside it the one \
         line `@AGENTS.md`",
    );
}

#[test]
fn agent_files_name_only_what_exists() {
    let root = repo_root();
    let justfile = read(&root.join("justfile"));
    let recipes = recipes(&justfile);
    let mut findings = Vec::new();
    for path in agent_files() {
        let dir = path.parent().unwrap();
        let broken = broken_references(
            &read(&path),
            &recipes,
            |p| root.join(p).exists(),
            |target| dir.join(target).exists(),
        );
        findings.extend(broken.into_iter().map(|(line, what)| Finding {
            path: relative(&path),
            line,
            what,
        }));
    }
    assert_no_findings(
        &findings,
        "name what replaced it, or delete the line if nothing did",
    );
}

#[test]
fn the_guard_fires_on_missing_paths_links_and_recipes() {
    let check = |text: &str| {
        broken_references(text, &["test"], |p| p == "docs/a.md", |t| t == "b.md")
            .into_iter()
            .map(|(line, _)| line)
            .collect::<Vec<_>>()
    };
    assert_eq!(check("ok `docs/a.md`\nsee `docs/gone.md`"), vec![2]);
    assert_eq!(check("[b](b.md#part) [c](c.md)"), vec![1]);
    assert_eq!(check("`just test x`, `just gone`"), vec![1]);
    assert_eq!(
        check("```bash\njust gone # docs\n```\n`just test`"),
        vec![2]
    );
    assert!(check("`plugins/<plugin>/e2e` `release/*/test` `cd website && x`").is_empty());
    assert!(check("[x](https://example.com) `![](...)` `packages/mq::Queue`").is_empty());
    assert_eq!(
        recipes("a := 1\ntest crate: build\n    run\n# c\n"),
        vec!["test"]
    );
}
