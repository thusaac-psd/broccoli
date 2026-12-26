//! ICPC problem packages: the Kattis problem package format, legacy and
//! 2023-07, which DOMjudge imports too. `problem.yaml` (or DOMjudge's
//! `domjudge-problem.ini`) describes the problem, `data/sample/` and
//! `data/secret/` hold the tests as `.in` and `.ans` pairs, and
//! `problem_statement/` (`statement/` in 2023-07) the statements.

use std::collections::BTreeMap;

use broccoli_server_sdk::types::{
    PACKAGE_LINK_SCHEME, PackageAnalyzeInput, PackagePlan, PackageStatement, PackageTest,
};
use serde_yaml::Value;

use crate::common::{
    Subtask, apply_subtasks, attach, basename, dirname, error, fit_labels, float_tolerance_config,
    info, join, latex_argument, link_markdown, natural_cmp, spread_scores, unlink_package_file,
    warning,
};
use crate::latex;
use crate::stack;

/// The fields of `domjudge-problem.ini`, quotes taken off.
fn read_ini(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| {
            let value = value.trim();
            let value = value
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
                .unwrap_or(value);
            (key.trim().to_ascii_lowercase(), value.to_string())
        })
        .collect()
}

/// A YAML value as words: a string split on whitespace, or a list of them.
fn words(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::String(s)) => s.split_whitespace().map(str::to_string).collect(),
        Some(Value::Sequence(items)) => items
            .iter()
            .filter_map(|v| match v {
                Value::String(s) => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// The parsed YAML of `path`, or a note saying why there is none.
fn yaml(input: &PackageAnalyzeInput, path: &str, plan: &mut PackagePlan) -> Option<Value> {
    let text = input.text(path)?;
    match serde_yaml::from_str::<Value>(text) {
        Ok(Value::Null) => None,
        Ok(value) => Some(value),
        Err(e) => {
            plan.notes.push(
                error(
                    "invalidDescriptor",
                    format!("{path} is not valid YAML: {e}"),
                )
                .with("file", path)
                .with("error", e),
            );
            None
        }
    }
}

pub fn analyze(input: &PackageAnalyzeInput) -> PackagePlan {
    let mut plan = PackagePlan::default();
    let problem = yaml(input, "problem.yaml", &mut plan).unwrap_or(Value::Null);
    let ini = input
        .text("domjudge-problem.ini")
        .map(read_ini)
        .unwrap_or_default();

    // The 2023-07 format names a `type`; the legacy one a `validation`.
    let mut kinds = words(problem.get("type"));
    let validation = words(problem.get("validation"));
    if validation.first().map(String::as_str) == Some("custom") {
        kinds.extend(validation.iter().skip(1).cloned());
    }
    let has = |kind: &str| kinds.iter().any(|k| k == kind);
    if has("interactive") || has("multi-pass") {
        plan.notes.push(error(
            "interactiveUnsupported",
            "Interactive and multi-pass ICPC problems talk to a Kattis output validator, which no evaluator here runs",
        ));
    }
    let scoring = has("scoring") || has("score");

    plan.title = title(input, &problem, &ini);
    read_limits(input, &problem, &ini, &mut plan);
    plan.problem_type = Some(stack::BATCH.into());
    read_validator(input, &problem, &validation, &mut plan);
    read_tests(input, scoring, &mut plan);
    read_statements(input, &mut plan);
    plan
}

fn title(input: &PackageAnalyzeInput, problem: &Value, ini: &BTreeMap<String, String>) -> String {
    let named = match problem.get("name") {
        Some(Value::String(name)) => Some(name.clone()),
        Some(Value::Mapping(names)) => names
            .get("en")
            .or_else(|| names.values().next())
            .and_then(Value::as_str)
            .map(str::to_string),
        _ => None,
    };
    named
        .or_else(|| ini.get("name").cloned())
        .or_else(|| {
            statement_files(input)
                .into_iter()
                .find(|(_, path)| path.ends_with(".tex"))
                .and_then(|(_, path)| latex_argument(input.text(&path)?, "problemname"))
        })
        .filter(|t| !t.trim().is_empty())
        .or_else(|| {
            problem
                .get("short_name")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .or_else(|| ini.get("probid").cloned())
        .unwrap_or_else(|| "Problem".into())
}

fn read_limits(
    input: &PackageAnalyzeInput,
    problem: &Value,
    ini: &BTreeMap<String, String>,
    plan: &mut PackagePlan,
) {
    let limits = problem.get("limits");
    let seconds = number(limits.and_then(|l| l.get("time_limit")))
        .or_else(|| input.text(".timelimit").and_then(|t| t.trim().parse().ok()))
        .or_else(|| ini.get("timelimit").and_then(|t| t.parse().ok()));
    match seconds {
        Some(seconds) if seconds > 0.0 => plan.time_limit_ms = Some((seconds * 1000.0).round() as i32),
        _ => plan.notes.push(warning(
            "noTimeLimit",
            "The package sets no time limit (Kattis derives it from the judge solutions' run times); set one in the editor",
        )),
    }
    plan.memory_limit_kb = number(limits.and_then(|l| l.get("memory")))
        .filter(|m| *m > 0.0)
        .map(|mib| (mib * 1024.0).round() as i32);
}

fn read_validator(
    input: &PackageAnalyzeInput,
    problem: &Value,
    validation: &[String],
    plan: &mut PackagePlan,
) {
    let custom = validation.first().map(String::as_str) == Some("custom")
        || input.files.iter().any(|f| {
            f.path.starts_with("output_validators/") || f.path.starts_with("output_validator/")
        });
    if custom {
        plan.checker_format = Some(stack::TESTLIB.into());
        plan.notes.push(error(
            "customValidator",
            "The package's output validator follows the Kattis protocol, which testlib checkers do not; port it to a testlib checker and import the package again",
        ));
        return;
    }
    let mut flags = words(problem.get("validator_flags"));
    flags.extend(words(problem.get("output_validator_args")));
    // Older packages put the flags in the test data's own settings.
    for path in ["data/testdata.yaml", "data/secret/testdata.yaml"] {
        let Some(value) = input
            .text(path)
            .and_then(|t| serde_yaml::from_str::<Value>(t).ok())
        else {
            continue;
        };
        flags.extend(words(value.get("output_validator_flags")));
        flags.extend(words(value.get("output_validator_args")));
    }
    let value_after = |flag: &str| {
        flags
            .iter()
            .position(|f| f == flag)
            .and_then(|i| flags.get(i + 1))
            .and_then(|v| v.parse::<f64>().ok())
    };
    let both = value_after("float_tolerance");
    let abs = value_after("float_absolute_tolerance").or(both);
    let rel = value_after("float_relative_tolerance").or(both);
    if abs.is_some() || rel.is_some() {
        let (abs, rel) = (abs.unwrap_or(0.0), rel.unwrap_or(0.0));
        plan.checker_format = Some(stack::TOKENS_FLOAT.into());
        plan.configs.push(float_tolerance_config(abs, rel));
        plan.notes.push(
            info(
                "floatTolerance",
                format!("Numbers in the output are compared within an absolute error of {abs} and a relative error of {rel}"),
            )
            .with("abs", abs)
            .with("rel", rel),
        );
    } else if flags.iter().any(|f| f == "case_sensitive") {
        plan.checker_format = Some(stack::TOKENS.into());
    } else {
        plan.checker_format = Some(stack::TOKENS_CASE_INSENSITIVE.into());
    }
    if flags.iter().any(|f| f == "space_change_sensitive") {
        plan.notes.push(info(
            "spaceInsensitive",
            "The package's validator counts changes in spacing; outputs here are compared token by token, so spacing is not checked",
        ));
    }
}

/// How a scoring group adds up its tests' scores, from its `testdata.yaml`.
struct Grading {
    min: bool,
    accept_score: f64,
    range_max: Option<f64>,
}

fn grading(input: &PackageAnalyzeInput, dir: &str, plan: &mut PackagePlan) -> Grading {
    // A group inherits the settings of the folders above it.
    let mut grading = Grading {
        min: false,
        accept_score: 1.0,
        range_max: None,
    };
    let mut at = String::new();
    for segment in std::iter::once("").chain(dir.split('/')) {
        at = join(&at, segment);
        let Some(value) = yaml(input, &join(&at, "testdata.yaml"), plan) else {
            continue;
        };
        let flags = words(value.get("grader_flags"));
        let aggregation = value.get("aggregation").and_then(Value::as_str);
        if flags.iter().any(|f| f == "min") || aggregation == Some("min") {
            grading.min = true;
        }
        if flags.iter().any(|f| f == "sum") || aggregation == Some("sum") {
            grading.min = false;
        }
        if let Some(score) = number(value.get("accept_score")) {
            grading.accept_score = score;
        }
        if let Some(max) = words(value.get("range"))
            .get(1)
            .and_then(|m| m.parse().ok())
        {
            grading.range_max = Some(max);
        }
    }
    grading
}

fn read_tests(input: &PackageAnalyzeInput, scoring: bool, plan: &mut PackagePlan) {
    let mut inputs: Vec<&str> = input
        .files
        .iter()
        .map(|f| f.path.as_str())
        .filter(|p| {
            p.ends_with(".in") && (p.starts_with("data/sample/") || p.starts_with("data/secret/"))
        })
        .collect();
    inputs.sort_by(|a, b| {
        b.starts_with("data/sample/")
            .cmp(&a.starts_with("data/sample/"))
            .then_with(|| natural_cmp(a, b))
    });

    let mut missing_answers = 0usize;
    for path in inputs {
        let stem = &path[..path.len() - 3];
        let answer = format!("{stem}.ans");
        if !input.has(&answer) {
            missing_answers += 1;
            continue;
        }
        let sample = path.starts_with("data/sample/");
        let relative = stem
            .strip_prefix(if sample { "data/" } else { "data/secret/" })
            .unwrap_or(stem);
        let group = (!sample)
            .then(|| relative.split_once('/').map(|(group, _)| group.to_string()))
            .flatten();
        plan.tests.push(PackageTest {
            label: relative.to_string(),
            input: path.to_string(),
            output: Some(answer),
            sample,
            score: 0,
            group,
        });
    }
    fit_labels(&mut plan.tests);
    if missing_answers > 0 {
        plan.notes.push(
            error(
                "ansFilesMissing",
                format!("{missing_answers} tests have no .ans file beside their .in file"),
            )
            .with("count", missing_answers),
        );
    }

    let mut groups: Vec<String> = plan.tests.iter().filter_map(|t| t.group.clone()).collect();
    groups.dedup();
    if !scoring || groups.is_empty() {
        spread_scores(&mut plan.tests);
        if !scoring && !plan.tests.is_empty() {
            plan.notes.push(info(
                "passFail",
                "The problem is pass-fail; its tests share 100 points, and an ICPC-style contest counts only a full solve",
            ));
        }
        return;
    }

    let mut subtasks = Vec::new();
    for name in &groups {
        let grading = grading(input, &join("data/secret", name), plan);
        let members: Vec<usize> = (0..plan.tests.len())
            .filter(|i| plan.tests[*i].group.as_deref() == Some(name))
            .collect();
        let per_test = grading.accept_score.round().max(0.0) as i32;
        for i in &members {
            plan.tests[*i].score = per_test;
        }
        let max_score = if grading.min {
            grading.range_max.unwrap_or(grading.accept_score)
        } else {
            f64::from(per_test) * members.len() as f64
        };
        subtasks.push(Subtask {
            name: name.clone(),
            method: if grading.min {
                stack::ALL_OR_NOTHING
            } else {
                stack::SUM
            },
            max_score,
            labels: members
                .iter()
                .map(|i| plan.tests[*i].label.clone())
                .collect(),
            depends_on: Vec::new(),
        });
    }
    if plan.tests.iter().any(|t| !t.sample && t.group.is_none()) {
        plan.notes.push(warning(
            "ungroupedTests",
            "Some secret tests sit outside every test group; they are judged but score nothing",
        ));
    }
    plan.notes.push(
        info(
            "subtasks",
            format!("{} test groups become subtasks", subtasks.len()),
        )
        .with("count", subtasks.len()),
    );
    apply_subtasks(plan, &subtasks);
}

/// The statement files of the package, each with its language: `problem.tex`
/// or `problem.<language>.md` in `problem_statement/` or `statement/`.
fn statement_files(input: &PackageAnalyzeInput) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = input
        .texts
        .keys()
        .filter(|p| p.starts_with("problem_statement/") || p.starts_with("statement/"))
        .filter_map(|path| {
            let name = basename(path);
            let stem = name
                .strip_suffix(".tex")
                .or_else(|| name.strip_suffix(".md"))?;
            let language = match stem.strip_prefix("problem") {
                Some("") => "en".to_string(),
                Some(rest) => rest.strip_prefix('.')?.to_string(),
                None => return None,
            };
            Some((language, path.clone()))
        })
        .collect();
    // One statement a language, Markdown over LaTeX, English first.
    found.sort_by(|a, b| {
        (a.0 != "en", &a.0, !a.1.ends_with(".md")).cmp(&(b.0 != "en", &b.0, !b.1.ends_with(".md")))
    });
    found.dedup_by(|a, b| a.0 == b.0);
    found
}

fn read_statements(input: &PackageAnalyzeInput, plan: &mut PackagePlan) {
    for (language, path) in statement_files(input) {
        let Some(text) = input.text(&path) else {
            continue;
        };
        let dir = dirname(&path).to_string();
        let (title, content) = if path.ends_with(".md") {
            let mut body = text.trim();
            let mut title = None;
            if let Some(rest) = body.strip_prefix("# ") {
                let (heading, after) = rest.split_once('\n').unwrap_or((rest, ""));
                title = Some(heading.trim().to_string());
                body = after.trim();
            }
            (title, link_markdown(plan, input, &dir, body, &language))
        } else {
            let mut images = Vec::new();
            let markdown = latex::to_markdown(text, &mut |file| {
                let path = join(&dir, file);
                images.push(path.clone());
                format!("{PACKAGE_LINK_SCHEME}{path}")
            });
            let mut markdown = markdown;
            for image in images {
                // `\illustration` and `\includegraphics` may leave out the extension.
                let found = [
                    image.clone(),
                    format!("{image}.png"),
                    format!("{image}.jpg"),
                    format!("{image}.pdf"),
                ]
                .into_iter()
                .find(|p| input.has(p));
                match found {
                    Some(found) => {
                        attach(plan, &found, &language);
                        markdown = markdown.replace(
                            &format!("{PACKAGE_LINK_SCHEME}{image})"),
                            &format!("{PACKAGE_LINK_SCHEME}{found})"),
                        );
                    }
                    None => {
                        plan.notes.push(
                            warning(
                                "imageMissing",
                                format!("The statement shows {image}, which is not in the package"),
                            )
                            .with("file", &image),
                        );
                        markdown = unlink_package_file(&markdown, &image);
                    }
                }
            }
            (latex_argument(text, "problemname"), markdown)
        };
        plan.statements.push(PackageStatement {
            language,
            title: title
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| plan.title.clone()),
            content,
        });
    }

    if plan.statements.is_empty() {
        let pdf = input
            .files
            .iter()
            .map(|f| f.path.as_str())
            .filter(|p| {
                (p.starts_with("problem_statement/") || p.starts_with("statement/"))
                    && p.ends_with(".pdf")
            })
            .min_by_key(|p| !basename(p).starts_with("problem.en") && basename(p) != "problem.pdf")
            .map(str::to_string);
        match pdf {
            Some(path) => {
                let language = basename(&path)
                    .strip_prefix("problem.")
                    .and_then(|r| r.strip_suffix(".pdf"))
                    .filter(|l| *l != "pdf" && !l.is_empty())
                    .unwrap_or("en")
                    .to_string();
                let filename = attach(plan, &path, &language);
                plan.statements.push(PackageStatement {
                    language,
                    title: plan.title.clone(),
                    content: format!("[{filename}]({PACKAGE_LINK_SCHEME}{path})"),
                });
                plan.notes.push(info(
                    "pdfStatement",
                    "The statement is the package's PDF, linked from the problem",
                ));
            }
            None => plan.notes.push(warning(
                "noStatement",
                "The package holds no statement; write one in the editor",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::test_input as input;
    use broccoli_server_sdk::types::PackageNoteLevel;

    const LEGACY: &str =
        "name: Hello World\nvalidator_flags: float_tolerance 1e-6\nlimits:\n  memory: 512\n";

    fn package(yaml: &'static str) -> Vec<(&'static str, &'static str)> {
        vec![
            ("problem.yaml", yaml),
            (".timelimit", "2.5\n"),
            ("data/sample/1.in", "1\n"),
            ("data/sample/1.ans", "1\n"),
            ("data/secret/10.in", "10\n"),
            ("data/secret/10.ans", "10\n"),
            ("data/secret/2.in", "2\n"),
            ("data/secret/2.ans", "2\n"),
            (
                "problem_statement/problem.en.tex",
                "\\problemname{Hello}\nSay hi. \\illustration{0.3}{pic}{}\n\\section*{Input}\nNothing.",
            ),
            ("problem_statement/pic.png", "png"),
            (
                "problem_statement/problem.zh.md",
                "# 你好\n\n打招呼。![](pic.png)",
            ),
        ]
    }

    #[test]
    fn a_legacy_package_imports_its_limits_tests_tolerance_and_statements() {
        let plan = analyze(&input(&package(LEGACY)));
        assert!(
            plan.notes
                .iter()
                .all(|n| n.level != PackageNoteLevel::Error),
            "{:?}",
            plan.notes
        );
        assert_eq!(plan.title, "Hello World");
        assert_eq!(plan.time_limit_ms, Some(2500));
        assert_eq!(plan.memory_limit_kb, Some(524_288));
        assert_eq!(plan.checker_format.as_deref(), Some("tokens-float"));
        assert_eq!(
            plan.configs[0].config,
            serde_json::json!({"abs_tol": 1e-6, "rel_tol": 1e-6})
        );
        let tests: Vec<(&str, bool, i32)> = plan
            .tests
            .iter()
            .map(|t| (t.label.as_str(), t.sample, t.score))
            .collect();
        assert_eq!(
            tests,
            [("sample/1", true, 0), ("2", false, 50), ("10", false, 50)]
        );

        assert_eq!(plan.statements.len(), 2);
        assert_eq!(plan.statements[0].language, "en");
        assert_eq!(plan.statements[0].title, "Hello");
        assert_eq!(plan.statements[1].language, "zh");
        assert_eq!(plan.statements[1].title, "你好");
        assert_eq!(
            plan.statements[1].content,
            "打招呼。![](package:problem_statement/pic.png)"
        );
        assert_eq!(plan.attachments.len(), 1, "{:?}", plan.attachments);
    }

    #[test]
    fn the_default_validator_ignores_case_unless_told_otherwise() {
        let plan = analyze(&input(&package("name: A\n")));
        assert_eq!(
            plan.checker_format.as_deref(),
            Some("tokens-case-insensitive")
        );
        let plan = analyze(&input(&package(
            "name: A\nvalidator_flags: case_sensitive\n",
        )));
        assert_eq!(plan.checker_format.as_deref(), Some("tokens"));
    }

    #[test]
    fn testdata_yaml_can_set_the_validator_flags() {
        let mut files = package("name: A\n");
        files.push((
            "data/testdata.yaml",
            "output_validator_flags: float_tolerance 1e-4\n",
        ));
        let plan = analyze(&input(&files));
        assert_eq!(plan.checker_format.as_deref(), Some("tokens-float"));
        let mut files = package("name: A\n");
        files.push((
            "data/secret/testdata.yaml",
            "output_validator_args: case_sensitive\n",
        ));
        let plan = analyze(&input(&files));
        assert_eq!(plan.checker_format.as_deref(), Some("tokens"));
    }

    #[test]
    fn long_test_paths_get_short_distinct_labels() {
        let long = "a".repeat(80);
        let (one, two) = (
            format!("data/secret/{long}/x1"),
            format!("data/secret/{long}/x2"),
        );
        let mut files = package("name: A\n");
        for stem in [&one, &two] {
            files.push((leak(format!("{stem}.in")), "1\n"));
            files.push((leak(format!("{stem}.ans")), "1\n"));
        }
        let plan = analyze(&input(&files));
        let labels: Vec<&str> = plan.tests.iter().map(|t| t.label.as_str()).collect();
        assert!(labels.iter().all(|l| l.chars().count() <= 64), "{labels:?}");
        let mut unique = labels.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), labels.len(), "{labels:?}");
        assert!(labels.iter().any(|l| l.ends_with("x1")), "{labels:?}");
    }

    #[test]
    fn a_missing_image_unlinks_only_itself() {
        let mut files = package("name: A\n");
        files.retain(|(p, _)| !p.starts_with("problem_statement/problem."));
        files.push(("problem_statement/gone2.png", "png"));
        files.push((
            "problem_statement/problem.en.tex",
            "\\problemname{A}\n\\includegraphics{gone} \\includegraphics{gone2}",
        ));
        let plan = analyze(&input(&files));
        let content = &plan.statements[0].content;
        assert!(
            content.contains("(package:problem_statement/gone2.png)"),
            "{content}"
        );
        assert!(
            !content.contains("package:problem_statement/gone)"),
            "{content}"
        );
    }

    fn leak(s: String) -> &'static str {
        Box::leak(s.into_boxed_str())
    }

    #[test]
    fn scoring_groups_become_subtasks() {
        let files = vec![
            (
                "problem.yaml",
                "type: scoring\nname: S\nlimits:\n  time_limit: 1\n",
            ),
            (
                "data/secret/group1/testdata.yaml",
                "grader_flags: min\naccept_score: 30\n",
            ),
            ("data/secret/group1/a.in", ""),
            ("data/secret/group1/a.ans", ""),
            ("data/secret/group1/b.in", ""),
            ("data/secret/group1/b.ans", ""),
            ("data/secret/group1/c.in", ""),
            ("data/secret/group1/c.ans", ""),
            ("data/secret/group2/testdata.yaml", "accept_score: 7\n"),
            ("data/secret/group2/a.in", ""),
            ("data/secret/group2/a.ans", ""),
            ("data/secret/group2/b.in", ""),
            ("data/secret/group2/b.ans", ""),
        ];
        let plan = analyze(&input(&files));
        assert_eq!(plan.time_limit_ms, Some(1000));
        assert_eq!(
            plan.configs[0].config["subtasks"],
            serde_json::json!([
                {"name": "group1", "scoring_method": "all_or_nothing", "max_score": 30.0, "test_cases": ["group1/a", "group1/b", "group1/c"]},
                {"name": "group2", "scoring_method": "sum", "max_score": 14.0, "test_cases": ["group2/a", "group2/b"]}
            ])
        );
        crate::common::tests::assert_subtask_points(&plan);
    }

    #[test]
    fn interactive_problems_and_missing_answers_are_errors() {
        let mut files = package("name: A\nvalidation: custom interactive\n");
        files.retain(|(p, _)| *p != "data/secret/2.ans");
        let plan = analyze(&input(&files));
        let keys: Vec<&str> = plan
            .notes
            .iter()
            .filter(|n| n.level == PackageNoteLevel::Error)
            .map(|n| n.key.as_str())
            .collect();
        assert!(
            keys.contains(&"problem-importers.note.interactiveUnsupported"),
            "{keys:?}"
        );
        assert!(
            keys.contains(&"problem-importers.note.ansFilesMissing"),
            "{keys:?}"
        );
    }

    #[test]
    fn a_kattis_output_validator_is_an_error() {
        let mut files = package("name: A\nvalidation: custom\n");
        files.push(("output_validators/check/check.cpp", "int main() {}\n"));
        let plan = analyze(&input(&files));
        assert!(
            plan.notes
                .iter()
                .any(|n| n.key == "problem-importers.note.customValidator"
                    && n.level == PackageNoteLevel::Error),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn a_domjudge_package_reads_its_ini() {
        let files = vec![
            (
                "domjudge-problem.ini",
                "probid = 'A'\nname = \"Apples\"\ntimelimit = 3\n",
            ),
            ("data/secret/1.in", ""),
            ("data/secret/1.ans", ""),
        ];
        let plan = analyze(&input(&files));
        assert_eq!(plan.title, "Apples");
        assert_eq!(plan.time_limit_ms, Some(3000));
        assert!(
            plan.notes
                .iter()
                .any(|n| n.key == "problem-importers.note.noStatement")
        );
    }
}
