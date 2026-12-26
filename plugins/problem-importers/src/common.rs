//! What every format builds a plan with.

use std::cmp::Ordering;
use std::collections::HashSet;

use broccoli_server_sdk::types::{
    PackageConfig, PackageFile, PackageNote, PackageNoteLevel, PackagePlan, PackageTest,
};
use serde_json::json;

use crate::stack;

/// This plugin's id, the prefix of its translation keys.
pub const PLUGIN: &str = "problem-importers";

/// A note under `problem-importers.note.<code>`.
pub fn note(level: PackageNoteLevel, code: &str, message: impl Into<String>) -> PackageNote {
    PackageNote::new(level, format!("{PLUGIN}.note.{code}"), message)
}

pub fn info(code: &str, message: impl Into<String>) -> PackageNote {
    note(PackageNoteLevel::Info, code, message)
}

pub fn warning(code: &str, message: impl Into<String>) -> PackageNote {
    note(PackageNoteLevel::Warning, code, message)
}

pub fn error(code: &str, message: impl Into<String>) -> PackageNote {
    note(PackageNoteLevel::Error, code, message)
}

/// Compares names as people read numbered files: `2` before `10`.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a.first(), b.first()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let run = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).count();
                let (na, nb) = (run(a), run(b));
                let (da, db) = (&a[..na], &b[..nb]);
                let trim = |d: &[u8]| {
                    let zeros = d.iter().take_while(|c| **c == b'0').count();
                    d[zeros..].to_vec()
                };
                let (ta, tb) = (trim(da), trim(db));
                let order = ta
                    .len()
                    .cmp(&tb.len())
                    .then_with(|| ta.cmp(&tb))
                    .then(na.cmp(&nb));
                if order != Ordering::Equal {
                    return order;
                }
                a = &a[na..];
                b = &b[nb..];
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(y);
                }
                a = &a[1..];
                b = &b[1..];
            }
        }
    }
}

/// `content` with its links to the package file `path` turned into the
/// file's bare name, for a file the package lacks. Only whole links go:
/// `package:a.png` leaves `package:a.png2.png` alone.
pub fn unlink_package_file(content: &str, path: &str) -> String {
    content.replace(
        &format!("{}{path})", broccoli_server_sdk::types::PACKAGE_LINK_SCHEME),
        &format!("{})", basename(path)),
    )
}

/// The most characters a test label may have.
pub const MAX_LABEL_CHARS: usize = 64;

/// Shortens every label over [`MAX_LABEL_CHARS`] to its end (where test
/// names differ most), keeping all labels distinct.
pub fn fit_labels(tests: &mut [PackageTest]) {
    let mut taken: HashSet<String> = tests
        .iter()
        .filter(|t| t.label.chars().count() <= MAX_LABEL_CHARS)
        .map(|t| t.label.clone())
        .collect();
    for test in tests.iter_mut() {
        let chars: Vec<char> = test.label.chars().collect();
        if chars.len() <= MAX_LABEL_CHARS {
            continue;
        }
        let shortened = (1..)
            .map(|n: usize| {
                let lead = if n == 1 {
                    "…".to_string()
                } else {
                    format!("{n}…")
                };
                let keep = MAX_LABEL_CHARS - lead.chars().count();
                let tail: String = chars[chars.len() - keep..].iter().collect();
                format!("{lead}{tail}")
            })
            .find(|label| !taken.contains(label))
            .unwrap_or_default();
        taken.insert(shortened.clone());
        test.label = shortened;
    }
}

/// The last segment of `path`.
pub fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `path` without its last segment (empty at the top level).
pub fn dirname(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// `path` joined under `dir` (`dir` may be empty).
pub fn join(dir: &str, path: &str) -> String {
    if dir.is_empty() {
        path.to_string()
    } else {
        format!("{dir}/{path}")
    }
}

/// Spreads 100 points over the tests that are not samples, as a test-case
/// upload does when it is given no scores: equal shares, the remainder to
/// the first, one point each past 100 tests.
pub fn spread_scores(tests: &mut [PackageTest]) {
    let scored: Vec<usize> = (0..tests.len()).filter(|i| !tests[*i].sample).collect();
    let count = scored.len();
    if count == 0 {
        return;
    }
    for (rank, index) in scored.into_iter().enumerate() {
        tests[index].score = if count > 100 {
            1
        } else {
            (100 / count + usize::from(rank < 100 % count)) as i32
        };
    }
}

/// `exact` points as whole ones, which is what a test is worth here: each
/// rounded down, then the points left to the round of their sum given one
/// each to the largest remainders, so the total is kept. A test worth
/// anything keeps at least a point, since one worth none counts for nothing.
pub fn whole_points(exact: &[f64]) -> Vec<i32> {
    let exact: Vec<f64> = exact
        .iter()
        .map(|e| if e.is_finite() { e.max(0.0) } else { 0.0 })
        .collect();
    let mut points: Vec<i32> = exact.iter().map(|e| e.floor() as i32).collect();
    let given: f64 = exact.iter().map(|e| e.floor()).sum();
    let left = (exact.iter().sum::<f64>().round() - given).max(0.0) as usize;
    let mut order: Vec<usize> = (0..exact.len()).collect();
    order.sort_by(|a, b| exact[*b].fract().total_cmp(&exact[*a].fract()));
    for index in order.into_iter().take(left) {
        points[index] = points[index].saturating_add(1);
    }
    for (points, exact) in points.iter_mut().zip(&exact) {
        if *exact > 0.0 {
            *points = (*points).max(1);
        }
    }
    points
}

/// The whole points given to tests, and what they were rounded from.
#[derive(Default)]
pub struct Rounding {
    from: f64,
    to: i64,
    fractional: bool,
}

impl Rounding {
    /// Gives the tests at `members` the `exact` points, in whole ones.
    pub fn award(&mut self, plan: &mut PackagePlan, members: &[usize], exact: &[f64]) {
        for (index, points) in members.iter().zip(whole_points(exact)) {
            plan.tests[*index].score = points;
            self.to += i64::from(points);
        }
        self.from += exact.iter().sum::<f64>();
        self.fractional |= exact.iter().any(|e| (e - e.round()).abs() > 1e-6);
    }

    /// Says so when points were rounded. Inside a subtask (`in_subtasks`)
    /// they only weigh its tests against each other, so its own points stay
    /// exact.
    pub fn note(self, plan: &mut PackagePlan, in_subtasks: bool) {
        if !self.fractional {
            return;
        }
        let from = (self.from * 100.0).round() / 100.0;
        plan.notes
            .push(if in_subtasks || (from - self.to as f64).abs() < 1e-6 {
                info(
                    "scoresRounded",
                    "Tests are worth whole points here, so fractional ones were rounded, keeping the total",
                )
            } else {
                warning(
                    "totalRounded",
                    format!(
                        "Tests are worth whole points here, so the package's {from} points became {}",
                        self.to
                    ),
                )
                .with("from", from)
                .with("to", self.to)
            });
    }
}

/// A subtask of the problem.
#[derive(Debug, Clone, PartialEq)]
pub struct Subtask {
    pub name: String,
    pub method: &'static str,
    pub max_score: f64,
    pub labels: Vec<String>,
    /// The names of the subtasks that must pass every test before this one
    /// scores.
    pub depends_on: Vec<String>,
}

/// The most characters a subtask's name may have.
const MAX_SUBTASK_NAME_CHARS: usize = 50;

/// `name` cut to what a subtask's may be, unlike every one in `taken`.
fn fit_subtask_name(name: &str, taken: &[String]) -> String {
    let cut = |chars: usize| name.chars().take(chars).collect::<String>();
    let fitted = cut(MAX_SUBTASK_NAME_CHARS);
    if !taken.contains(&fitted) {
        return fitted;
    }
    (2..)
        .map(|n: usize| {
            let end = format!("~{n}");
            format!("{}{end}", cut(MAX_SUBTASK_NAME_CHARS - end.len()))
        })
        .find(|name| !taken.contains(name))
        .expect("an unbounded range finds a free name")
}

/// Adds the IOI plugin's subtasks setting for `subtasks` to the plan, and
/// spreads each subtask's points over its tests where the method ignores
/// their weights (all but `sum`), so the tests of every subtask carry what
/// it is worth: the preview's group points and each test's recorded points
/// then agree with the score judging gives.
///
/// A subtask without tests can never score and none can wait for it, so it
/// is left out, with what depends on it freed of it.
pub fn apply_subtasks(plan: &mut PackagePlan, subtasks: &[Subtask]) {
    let (kept, empty): (Vec<&Subtask>, Vec<&Subtask>) =
        subtasks.iter().partition(|s| !s.labels.is_empty());
    if !empty.is_empty() {
        let names = empty
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        plan.notes.push(
            warning(
                "emptySubtasks",
                format!("Subtasks without tests are left out: {names}"),
            )
            .with("names", names),
        );
    }
    if kept.is_empty() {
        return;
    }
    for subtask in kept.iter().filter(|s| s.method != stack::SUM) {
        let members: Vec<usize> = (0..plan.tests.len())
            .filter(|i| subtask.labels.contains(&plan.tests[*i].label))
            .collect();
        let count = members.len() as i64;
        if count == 0 {
            continue;
        }
        let total = subtask.max_score.round().max(0.0) as i64;
        for (rank, index) in members.into_iter().enumerate() {
            let share = total / count + i64::from((rank as i64) < total % count);
            plan.tests[index].score = i32::try_from(share).unwrap_or(i32::MAX);
        }
    }
    let mut names: Vec<String> = Vec::with_capacity(kept.len());
    for subtask in &kept {
        names.push(fit_subtask_name(&subtask.name, &names));
    }
    let fitted = |name: &String| {
        if empty.iter().any(|s| s.name == *name) {
            return None;
        }
        // A name no subtask has stays, for the plugin to refuse.
        let at = kept.iter().position(|s| s.name == *name);
        Some(at.map_or_else(|| name.clone(), |at| names[at].clone()))
    };
    plan.notes.push(
        info(
            "subtasks",
            format!("{} test groups become subtasks", kept.len()),
        )
        .with("count", kept.len()),
    );
    plan.configs.push(PackageConfig {
        plugin: stack::SUBTASKS_PLUGIN.into(),
        namespace: stack::SUBTASKS_NAMESPACE.into(),
        config: json!({
            "subtasks": kept
                .iter()
                .zip(&names)
                .map(|(s, name)| {
                    let mut subtask = json!({
                        "name": name,
                        "scoring_method": s.method,
                        "max_score": s.max_score,
                        "test_cases": s.labels,
                    });
                    let depends_on: Vec<String> = s.depends_on.iter().filter_map(fitted).collect();
                    if !depends_on.is_empty() {
                        subtask["depends_on"] = json!(depends_on);
                    }
                    subtask
                })
                .collect::<Vec<_>>()
        }),
    });
}

/// The standard checkers' float tolerances of a problem.
pub fn float_tolerance_config(abs_tol: f64, rel_tol: f64) -> PackageConfig {
    PackageConfig {
        plugin: stack::CHECKER_PLUGIN.into(),
        namespace: stack::CHECKER_NAMESPACE.into(),
        config: json!({ "abs_tol": abs_tol, "rel_tol": rel_tol }),
    }
}

/// How the solutions of a communication problem talk to its manager.
pub struct Communication {
    /// Solution processes run at once, each on its own pair of channels.
    pub processes: u32,
    /// Each solution receives its channels' paths as arguments, rather than
    /// as its standard input and output.
    pub fifo_args: bool,
    /// The manager is a testlib interactor (`registerInteraction`) rather
    /// than a CMS manager.
    pub testlib: bool,
}

/// The communication evaluator's settings of a problem whose manager
/// compiles from `sources`, the primary first, as package paths and the
/// names they take. A CMS manager gets the test's input on its standard
/// input and each solution's channels as its arguments, and prints the score
/// (0 to 1) as its first line; a testlib interactor talks to its one solution
/// on its standard input and output and says its verdict by exit code.
pub fn communication_config(
    sources: &[PackageFile],
    language: &str,
    how: Communication,
) -> PackageConfig {
    PackageConfig {
        plugin: stack::COMMUNICATION_PLUGIN.into(),
        namespace: stack::COMMUNICATION_NAMESPACE.into(),
        config: json!({
            "num_processes": how.processes,
            "communication_mode": if how.fifo_args { "fifo_args" } else { "redirect" },
            "manager_protocol": if how.testlib { "testlib" } else { "cms" },
            "manager_language": language,
            "manager_sources": sources
                .iter()
                .map(|f| json!({
                    "filename": f.filename,
                    "hash": { broccoli_server_sdk::types::PACKAGE_BLOB: f.path },
                }))
                .collect::<Vec<_>>(),
        }),
    }
}

/// The Broccoli language a source file is in, by its extension.
pub fn language_of(filename: &str) -> Option<&'static str> {
    let extension = filename.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match extension.as_str() {
        "c" => "c",
        "cpp" | "cc" | "cxx" | "c++" | "h" | "hpp" | "hh" | "hxx" => "cpp",
        "java" => "java",
        "py" => "python3",
        _ => return None,
    })
}

/// A file name no attachment of `plan` has taken yet: `filename` itself,
/// else it with `prefix-` in front, else a number too.
pub fn free_attachment_name(plan: &PackagePlan, prefix: &str, filename: &str) -> String {
    let taken = |name: &str| plan.attachments.iter().any(|a| a.filename == name);
    if !taken(filename) {
        return filename.to_string();
    }
    let prefixed = format!("{prefix}-{filename}");
    if !taken(&prefixed) {
        return prefixed;
    }
    (2..)
        .map(|n| format!("{prefix}-{n}-{filename}"))
        .find(|name| !taken(name))
        .expect("an unbounded range finds a free name")
}

/// The attachment of `plan` stored from `path`, added as `filename` (or a
/// free variant of it) when none is: the name it is stored under.
pub fn attach(plan: &mut PackagePlan, path: &str, prefix: &str) -> String {
    if let Some(existing) = plan.attachments.iter().find(|a| a.path == path) {
        return existing.filename.clone();
    }
    let filename = free_attachment_name(plan, prefix, &sanitize_filename(basename(path)));
    plan.attachments.push(PackageFile {
        path: path.to_string(),
        filename: filename.clone(),
    });
    filename
}

/// `name` as a flat file name the host takes: no leading dots or dashes,
/// spaces as dashes.
pub fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_whitespace() || c == '/' || c == '\\' {
                '-'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim_start_matches(['.', '-']);
    if cleaned.is_empty() {
        "file".to_string()
    } else {
        cleaned.to_string()
    }
}

/// The statement section headings of a language (BCP 47).
pub struct Headings {
    pub input: &'static str,
    pub output: &'static str,
    pub interaction: &'static str,
    pub scoring: &'static str,
    pub notes: &'static str,
    pub attachments: &'static str,
}

pub fn headings(language: &str) -> Headings {
    match language.split('-').next().unwrap_or(language) {
        "zh" => Headings {
            input: "输入格式",
            output: "输出格式",
            interaction: "交互方式",
            scoring: "评分方式",
            notes: "说明",
            attachments: "附件",
        },
        "ru" => Headings {
            input: "Входные данные",
            output: "Выходные данные",
            interaction: "Протокол взаимодействия",
            scoring: "Система оценки",
            notes: "Примечание",
            attachments: "Приложения",
        },
        _ => Headings {
            input: "Input",
            output: "Output",
            interaction: "Interaction",
            scoring: "Scoring",
            notes: "Note",
            attachments: "Attachments",
        },
    }
}

/// A statement's sections joined under their headings, each section given.
pub fn statement_markdown(
    language: &str,
    legend: Option<&str>,
    input: Option<&str>,
    output: Option<&str>,
    interaction: Option<&str>,
    scoring: Option<&str>,
    notes: Option<&str>,
) -> String {
    let h = headings(language);
    let mut parts = Vec::new();
    let present = |s: Option<&str>| {
        s.map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    if let Some(legend) = present(legend) {
        parts.push(legend);
    }
    for (heading, body) in [
        (h.input, input),
        (h.output, output),
        (h.interaction, interaction),
        (h.scoring, scoring),
        (h.notes, notes),
    ] {
        if let Some(body) = present(body) {
            parts.push(format!("## {heading}\n\n{body}"));
        }
    }
    parts.join("\n\n")
}

/// The argument of the first `\command{...}` in a LaTeX `source`, braces
/// inside it balanced.
pub fn latex_argument(source: &str, command: &str) -> Option<String> {
    let start = source.find(&format!("\\{command}{{"))? + command.len() + 2;
    let mut depth = 1usize;
    for (offset, c) in source[start..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(source[start..start + offset].trim().to_string());
                }
            }
            _ => {}
        }
    }
    None
}

/// The note on an image a statement shows and the package lacks.
pub fn image_missing(path: &str) -> PackageNote {
    warning(
        "imageMissing",
        format!("The statement shows {path}, which is not in the package"),
    )
    .with("file", path)
}

/// A Markdown statement in `dir` of a package with its relative links and
/// images pointing into the package: each target the package holds becomes
/// a `package:` link and an attachment of `plan`, and each image it lacks is
/// noted.
pub fn link_markdown(
    plan: &mut PackagePlan,
    files: &broccoli_server_sdk::types::PackageAnalyzeInput,
    dir: &str,
    markdown: &str,
    prefix: &str,
) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut rest = markdown;
    while let Some(at) = rest.find("](") {
        out.push_str(&rest[..at + 2]);
        rest = &rest[at + 2..];
        let end = rest.find([')', ' ']).unwrap_or(rest.len());
        let target = &rest[..end];
        let path = join(dir, target.trim_start_matches("./"));
        let relative = !target.is_empty()
            && !target.contains(':')
            && !target.starts_with('/')
            && !target.starts_with('#');
        let label = &out[..out.len() - 2];
        let image = label
            .rfind('[')
            .is_some_and(|open| label[..open].ends_with('!'));
        if relative && image && !files.has(&path) {
            plan.notes.push(image_missing(&path));
        }
        if relative && files.has(&path) {
            attach(plan, &path, prefix);
            out.push_str(broccoli_server_sdk::types::PACKAGE_LINK_SCHEME);
            out.push_str(&path);
        } else {
            out.push_str(target);
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// A package of `files` (path and text) as the host sends it.
#[cfg(test)]
pub fn test_input(files: &[(&str, &str)]) -> broccoli_server_sdk::types::PackageAnalyzeInput {
    let mut entries: Vec<broccoli_server_sdk::types::PackageEntry> = files
        .iter()
        .map(|(path, text)| broccoli_server_sdk::types::PackageEntry {
            path: path.to_string(),
            size: text.len() as u64,
        })
        .collect();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    broccoli_server_sdk::types::PackageAnalyzeInput {
        format: "test".into(),
        files: entries,
        texts: files
            .iter()
            .map(|(p, t)| (p.to_string(), t.to_string()))
            .collect(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    /// Checks that each subtask's tests carry its points between them, the
    /// rule [`apply_subtasks`] keeps: the preview's group points and each
    /// test's recorded points are what the subtask is worth.
    pub(crate) fn assert_subtask_points(plan: &PackagePlan) {
        let config = plan
            .configs
            .iter()
            .find(|c| c.namespace == stack::SUBTASKS_NAMESPACE)
            .expect("a subtasks config");
        for subtask in config.config["subtasks"].as_array().expect("subtasks") {
            let labels: Vec<&str> = subtask["test_cases"]
                .as_array()
                .expect("test cases")
                .iter()
                .filter_map(|l| l.as_str())
                .collect();
            let points: i64 = plan
                .tests
                .iter()
                .filter(|t| labels.contains(&t.label.as_str()))
                .map(|t| i64::from(t.score))
                .sum();
            assert_eq!(
                points as f64,
                subtask["max_score"].as_f64().expect("max score").round(),
                "{subtask}"
            );
        }
    }

    use super::*;

    #[test]
    fn a_latex_argument_keeps_its_inner_braces() {
        assert_eq!(
            latex_argument("x \\problemname{A {b} c} y", "problemname").as_deref(),
            Some("A {b} c")
        );
        assert_eq!(latex_argument("\\problemname{open", "problemname"), None);
    }

    #[test]
    fn markdown_links_into_the_package_become_attachments() {
        let files = broccoli_server_sdk::types::PackageAnalyzeInput {
            format: "x".into(),
            files: vec![broccoli_server_sdk::types::PackageEntry {
                path: "statement/pic.png".into(),
                size: 1,
            }],
            texts: Default::default(),
        };
        let mut plan = PackagePlan::default();
        let text = link_markdown(
            &mut plan,
            &files,
            "statement",
            "![a](pic.png) [b](https://x.org) ![c](gone.png)",
            "en",
        );
        assert_eq!(
            text,
            "![a](package:statement/pic.png) [b](https://x.org) ![c](gone.png)"
        );
        assert_eq!(plan.attachments.len(), 1);
        let missing: Vec<&str> = plan
            .notes
            .iter()
            .map(|n| n.params["file"].as_str())
            .collect();
        assert_eq!(missing, ["statement/gone.png"]);
    }

    #[test]
    fn fractional_points_round_to_whole_ones_that_keep_the_total() {
        let points = whole_points(&[2.5; 40]);
        assert_eq!(points.iter().sum::<i32>(), 100);
        assert!(points.iter().all(|p| (2..=3).contains(p)));
        assert_eq!(whole_points(&[0.2, 1.7, 1.1]), [1, 2, 1], "each counts");
        assert_eq!(whole_points(&[f64::NAN, -1.0, 4.0]), [0, 0, 4]);
    }

    #[test]
    fn a_rounded_total_that_changed_is_a_warning() {
        for (exact, key) in [
            (vec![2.5; 3], Some("totalRounded")),
            (vec![2.5; 2], Some("scoresRounded")),
            (vec![2.0; 2], None),
        ] {
            let mut plan = PackagePlan {
                tests: exact.iter().map(|_| test(false)).collect(),
                ..Default::default()
            };
            let mut rounding = Rounding::default();
            let members: Vec<usize> = (0..exact.len()).collect();
            rounding.award(&mut plan, &members, &exact);
            rounding.note(&mut plan, false);
            let found = plan.notes.first().map(|n| n.key.as_str());
            assert_eq!(
                found,
                key.map(|k| format!("problem-importers.note.{k}"))
                    .as_deref()
            );
        }
    }

    #[test]
    fn subtasks_keep_distinct_names_and_none_is_empty() {
        let subtask = |name: String, labels: &[&str], depends_on: Vec<String>| Subtask {
            name,
            method: stack::ALL_OR_NOTHING,
            max_score: 10.0,
            labels: labels.iter().map(|l| l.to_string()).collect(),
            depends_on,
        };
        let long = "g".repeat(60);
        let mut plan = PackagePlan::default();
        apply_subtasks(
            &mut plan,
            &[
                subtask(format!("{long}1"), &["1"], vec![]),
                subtask(
                    format!("{long}2"),
                    &["2"],
                    vec![format!("{long}1"), "empty".into()],
                ),
                subtask("empty".into(), &[], vec![]),
                subtask("last".into(), &["3"], vec![format!("{long}2")]),
            ],
        );
        let subtasks = plan.configs[0].config["subtasks"].as_array().unwrap();
        let names: Vec<&str> = subtasks
            .iter()
            .map(|s| s["name"].as_str().unwrap())
            .collect();
        let (one, two) = ("g".repeat(50), format!("{}~2", "g".repeat(48)));
        assert_eq!(names, [one.as_str(), two.as_str(), "last"]);
        assert_eq!(subtasks[1]["depends_on"], json!([one]));
        assert_eq!(subtasks[2]["depends_on"], json!([two]));
        assert!(
            plan.notes
                .iter()
                .any(|n| n.key.ends_with(".emptySubtasks") && n.params["names"] == "empty")
        );

        let mut plan = PackagePlan::default();
        apply_subtasks(&mut plan, &[subtask("a".into(), &[], vec![])]);
        assert!(plan.configs.is_empty());
    }

    #[test]
    fn numbered_names_sort_as_people_read_them() {
        let mut names = vec!["10", "2", "1", "01a", "1a", "b", "a10", "a9"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(names, ["1", "1a", "01a", "2", "10", "a9", "a10", "b"]);
    }

    fn test(sample: bool) -> PackageTest {
        PackageTest {
            label: String::new(),
            input: String::new(),
            output: None,
            sample,
            score: 0,
            group: None,
        }
    }

    #[test]
    fn spread_scores_give_the_tests_100_points_and_samples_none() {
        let mut tests = vec![test(true), test(false), test(false), test(false)];
        spread_scores(&mut tests);
        let scores: Vec<i32> = tests.iter().map(|t| t.score).collect();
        assert_eq!(scores, [0, 34, 33, 33]);
        let mut many: Vec<PackageTest> = (0..150).map(|_| test(false)).collect();
        spread_scores(&mut many);
        assert!(many.iter().all(|t| t.score == 1));
    }

    #[test]
    fn an_attachment_name_is_never_taken_twice() {
        let mut plan = PackagePlan::default();
        assert_eq!(
            attach(&mut plan, "statements/english/pic.png", "en"),
            "pic.png"
        );
        assert_eq!(
            attach(&mut plan, "statements/russian/pic.png", "ru"),
            "ru-pic.png"
        );
        assert_eq!(
            attach(&mut plan, "statements/english/pic.png", "en"),
            "pic.png"
        );
        assert_eq!(attach(&mut plan, "x/.hidden name", "x"), "hidden-name");
        assert_eq!(plan.attachments.len(), 3);
    }

    #[test]
    fn a_statement_joins_the_sections_it_has() {
        let text = statement_markdown(
            "zh-CN",
            Some("Legend"),
            Some("In"),
            None,
            None,
            None,
            Some(" "),
        );
        assert_eq!(text, "Legend\n\n## 输入格式\n\nIn");
    }

    #[test]
    fn source_languages_follow_their_extensions() {
        assert_eq!(language_of("grader.CPP"), Some("cpp"));
        assert_eq!(language_of("lib.h"), Some("cpp"));
        assert_eq!(language_of("stub.c"), Some("c"));
        assert_eq!(language_of("Main.java"), Some("java"));
        assert_eq!(language_of("README"), None);
    }
}
