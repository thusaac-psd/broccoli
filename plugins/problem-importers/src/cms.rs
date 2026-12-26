//! CMS tasks in the Italian format: `task.yaml` describes the task,
//! `input/inputN.txt` and `output/outputN.txt` hold the tests (numbered from
//! 0), `gen/GEN` may mark subtasks, `check/` holds a checker or a manager,
//! `sol/` the graders and stubs compiled with solutions, and `statement/`
//! (`testo/`) the statement.

use broccoli_server_sdk::types::{
    PACKAGE_LINK_SCHEME, PackageAdditionalFile, PackageAnalyzeInput, PackageFile, PackagePlan,
    PackageStatement, PackageTest,
};
use serde_yaml::Value;

use crate::common::{
    Communication, Rounding, Subtask, apply_subtasks, attach, basename, communication_config,
    dirname, error, info, language_of, link_markdown, spread_scores, warning,
};
use crate::stack;

fn number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// A group of consecutive tests worth `score`.
struct Group {
    score: f64,
    count: usize,
}

pub fn analyze(input: &PackageAnalyzeInput) -> PackagePlan {
    let mut plan = PackagePlan::default();
    let Some(text) = input.text("task.yaml") else {
        plan.notes
            .push(error("unreadable", "task.yaml could not be read").with("file", "task.yaml"));
        return plan;
    };
    let task: Value = match serde_yaml::from_str(text) {
        Ok(task) => task,
        Err(e) => {
            plan.notes.push(
                error(
                    "invalidDescriptor",
                    format!("task.yaml is not valid YAML: {e}"),
                )
                .with("file", "task.yaml")
                .with("error", e),
            );
            return plan;
        }
    };
    let field = |key: &str| task.get(key).and_then(Value::as_str).map(str::to_string);
    plan.title = field("title")
        .or_else(|| field("name"))
        .unwrap_or_else(|| "Task".into());
    plan.time_limit_ms = number(task.get("time_limit"))
        .filter(|t| *t > 0.0)
        .map(|s| (s * 1000.0).round() as i32);
    plan.memory_limit_kb = number(task.get("memory_limit"))
        .filter(|m| *m > 0.0)
        .map(|mib| (mib * 1024.0).round() as i32);

    if task.get("output_only").and_then(Value::as_bool) == Some(true) {
        plan.notes.push(error(
            "outputOnlyUnsupported",
            "The task is output-only: contestants submit outputs, not programs, which no problem type here judges",
        ));
    }
    let file_io = [field("infile"), field("outfile")]
        .into_iter()
        .flatten()
        .find(|f| !f.is_empty());
    if let Some(name) = file_io {
        plan.notes.push(
            warning(
                "fileIo",
                format!("Solutions read and write the files {name} on CMS; here they use standard input and output"),
            )
            .with("file", name),
        );
    }

    read_tests(input, &task, &mut plan);
    read_judging(input, &task, &mut plan);
    read_statement(input, &mut plan);
    plan
}

/// The groups of `gen/GEN`: each `# ST: score` line starts one, and each
/// other line that is not a comment is a test of the group last started, as
/// is each `#COPY:` line (a test copied rather than generated). A score that
/// is not a number counts as 0 and is reported by its line.
fn gen_groups(text: &str, bad_scores: &mut Vec<String>) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let is_test = match line.strip_prefix('#') {
            Some(comment) => {
                let comment = comment.trim();
                if let Some(score) = comment
                    .strip_prefix("ST:")
                    .or_else(|| comment.strip_prefix("ST :"))
                {
                    let score = score.trim();
                    let parsed = score
                        .parse::<f64>()
                        .ok()
                        .filter(|s| s.is_finite() && *s >= 0.0);
                    if parsed.is_none() {
                        bad_scores.push(score.to_string());
                    }
                    groups.push(Group {
                        score: parsed.unwrap_or(0.0),
                        count: 0,
                    });
                }
                comment.starts_with("COPY:")
            }
            None => true,
        };
        if is_test && let Some(group) = groups.last_mut() {
            group.count = group.count.saturating_add(1);
        }
    }
    groups
}

fn read_tests(input: &PackageAnalyzeInput, task: &Value, plan: &mut PackagePlan) {
    let count = number(task.get("n_input"))
        .map(|n| n as usize)
        .unwrap_or_else(|| {
            (0..)
                .take_while(|i| input.has(&format!("input/input{i}.txt")))
                .count()
        });
    // Past the package's own file count every test is missing: count them
    // without looking each one up.
    let looked = count.min(input.files.len());
    let mut missing = count - looked;
    for i in 0..looked {
        let (test_input, output) = (
            format!("input/input{i}.txt"),
            format!("output/output{i}.txt"),
        );
        if !input.has(&test_input) || !input.has(&output) {
            missing += 1;
            continue;
        }
        plan.tests.push(PackageTest {
            label: format!("{i:03}"),
            input: test_input,
            output: Some(output),
            sample: false,
            score: 0,
            group: None,
        });
    }
    if missing > 0 {
        plan.notes.push(
            error(
                "testsMissing",
                format!("{missing} tests task.yaml counts have no input or output file"),
            )
            .with("count", missing),
        );
    }

    let score_type = task.get("score_type").and_then(Value::as_str);
    let parameters = task.get("score_type_parameters");
    let mut groups = None;
    match (score_type, parameters) {
        (Some("GroupThreshold"), _) => plan.notes.push(error(
            "groupThresholdUnsupported",
            "The task scores groups with GroupThreshold, which no subtask scoring method here matches",
        )),
        (Some(kind @ ("GroupMin" | "GroupMul")), Some(Value::Sequence(items))) => {
            let mut parsed = Vec::new();
            for item in items {
                let pair = item.as_sequence();
                let score = pair.and_then(|p| number(p.first()));
                let size = pair.and_then(|p| p.get(1)).and_then(Value::as_u64);
                match (score, size) {
                    (Some(score), Some(size)) => parsed.push(Group {
                        score,
                        count: usize::try_from(size).unwrap_or(usize::MAX),
                    }),
                    _ => {
                        plan.notes.push(error(
                            "groupPatternUnsupported",
                            "A group of score_type_parameters picks its tests by a pattern; give each group its number of tests instead",
                        ));
                        return;
                    }
                }
            }
            groups = Some((parsed, if kind == "GroupMin" { stack::GROUP_MIN } else { stack::GROUP_MUL }));
        }
        (Some("Sum"), Some(per_test)) if number(Some(per_test)).is_some() => {
            let per_test = number(Some(per_test)).unwrap_or(0.0);
            let members: Vec<usize> = (0..plan.tests.len()).collect();
            let mut rounding = Rounding::default();
            rounding.award(plan, &members, &vec![per_test; members.len()]);
            rounding.note(plan, false);
            return;
        }
        _ => {}
    }
    if groups.is_none()
        && let Some(text) = input.text("gen/GEN")
    {
        let mut bad_scores = Vec::new();
        let listed = gen_groups(text, &mut bad_scores);
        for score in bad_scores {
            plan.notes.push(
                warning(
                    "subtaskScore",
                    format!("gen/GEN gives a subtask the score \"{score}\", which is not a number; it counts as 0"),
                )
                .with("score", score),
            );
        }
        if !listed.is_empty() {
            groups = Some((listed, stack::GROUP_MIN));
        }
    }
    let Some((groups, method)) = groups else {
        spread_scores(&mut plan.tests);
        return;
    };

    let total = groups
        .iter()
        .fold(0usize, |sum, g| sum.saturating_add(g.count));
    if total != plan.tests.len() {
        plan.notes.push(
            warning(
                "groupSizes",
                format!("The groups count {total} tests but the package holds {}; check each subtask's tests", plan.tests.len()),
            )
            .with("groups", total)
            .with("tests", plan.tests.len()),
        );
    }
    let mut subtasks = Vec::new();
    let mut next = 0usize;
    for (index, group) in groups.iter().enumerate() {
        let end = next.saturating_add(group.count).min(plan.tests.len());
        let name = format!("Subtask {}", index + 1);
        for test in &mut plan.tests[next..end] {
            test.group = Some(name.clone());
            test.sample = group.score == 0.0;
        }
        if group.score > 0.0 {
            subtasks.push(Subtask {
                name,
                method,
                max_score: group.score,
                labels: plan.tests[next..end]
                    .iter()
                    .map(|t| t.label.clone())
                    .collect(),
                depends_on: Vec::new(),
            });
        }
        next = end;
    }
    if plan.tests.iter().any(|t| t.sample) {
        plan.notes.push(info(
            "samples",
            "Tests in groups worth no points become samples",
        ));
    }
    apply_subtasks(plan, &subtasks);
}

fn read_judging(input: &PackageAnalyzeInput, task: &Value, plan: &mut PackagePlan) {
    let in_dir = |dir: &'static str| {
        input
            .files
            .iter()
            .map(|f| f.path.as_str())
            .filter(move |p| dirname(p) == dir)
    };
    let manager = in_dir("check").find(|p| {
        let name = basename(p);
        name.starts_with("manager.") && language_of(name).is_some()
    });
    // CMS runs `check/manager` as a program, whatever it was built from.
    if manager.is_none()
        && let Some(program) = in_dir("check").find(|p| {
            let name = basename(p);
            name == "manager" || name.starts_with("manager.")
        })
    {
        plan.notes.push(
            error(
                "managerSource",
                format!("The task runs its solutions against the manager {program}, but the package holds no C, C++, Java or Python source of it; add the source as check/manager.cpp and import the package again"),
            )
            .with("file", program),
        );
    }

    // Graders and stubs compiled with solutions, with their headers.
    let solution_file = |p: &&str| {
        let name = basename(p);
        let stem = name.split('.').next().unwrap_or("");
        let header = name.ends_with(".h") || name.ends_with(".hpp");
        (stem == "grader" || stem == "stub" || header) && language_of(name).is_some()
    };
    let files: Vec<&str> = in_dir("sol").filter(solution_file).collect();
    // A `.h` header serves C graders as well as C++ ones.
    let c_grader = files.iter().any(|p| language_of(p) == Some("c"));
    for path in files {
        let language = language_of(path).unwrap_or("cpp");
        let mut languages = vec![language];
        if c_grader && path.ends_with(".h") {
            languages.push("c");
        }
        for language in languages {
            plan.additional_files.push(PackageAdditionalFile {
                path: path.to_string(),
                language: language.into(),
                filename: basename(path).to_string(),
            });
        }
    }

    if let Some(manager) = manager {
        plan.problem_type = Some(stack::COMMUNICATION.into());
        let mut sources = vec![PackageFile {
            path: manager.to_string(),
            filename: basename(manager).to_string(),
        }];
        sources.extend(
            in_dir("check")
                .filter(|p| p.ends_with(".h") || p.ends_with(".hpp"))
                .map(|p| PackageFile {
                    path: p.to_string(),
                    filename: basename(p).to_string(),
                }),
        );
        let processes = number(task.get("num_processes"))
            .filter(|n| *n >= 1.0)
            .map_or(1, |n| n as u32);
        let fifo_args = task.get("user_io").and_then(Value::as_str) == Some("fifo_io");
        plan.configs.push(communication_config(
            &sources,
            language_of(manager).unwrap_or("cpp"),
            Communication {
                processes,
                fifo_args,
                testlib: false,
            },
        ));
        plan.notes.push(info(
            "manager",
            "The manager runs against each solution as CMS runs it",
        ));
        return;
    }

    plan.problem_type = Some(stack::BATCH.into());
    let checker = in_dir("check").chain(in_dir("cor")).find(|p| {
        let stem = basename(p).split('.').next().unwrap_or("");
        stem == "checker" || stem == "correttore"
    });
    match checker {
        Some(path) => {
            plan.checker_format = Some(stack::TESTLIB.into());
            plan.notes.push(
                error(
                    "cmsChecker",
                    format!("The checker {path} follows the CMS protocol, which testlib checkers do not; port it to a testlib checker and import the package again"),
                )
                .with("file", path),
            );
        }
        None => {
            plan.checker_format = Some(stack::TOKENS.into());
            plan.notes.push(info(
                "defaultChecker",
                "The package names no checker; outputs are compared token by token",
            ));
        }
    }
}

fn read_statement(input: &PackageAnalyzeInput, plan: &mut PackagePlan) {
    for (dir, language) in [("statement", "en"), ("testo", "it")] {
        let markdown = input
            .texts
            .iter()
            .find(|(p, _)| dirname(p) == dir && p.ends_with(".md"))
            .map(|(p, t)| (p.clone(), t.clone()));
        if let Some((_, text)) = markdown {
            let content = link_markdown(plan, input, dir, text.trim(), language);
            plan.statements.push(PackageStatement {
                language: language.into(),
                title: plan.title.clone(),
                content,
            });
            continue;
        }
        let pdf = input
            .files
            .iter()
            .map(|f| f.path.as_str())
            .find(|p| dirname(p) == dir && p.ends_with(".pdf"))
            .map(str::to_string);
        if let Some(path) = pdf {
            let filename = attach(plan, &path, language);
            plan.statements.push(PackageStatement {
                language: language.into(),
                title: plan.title.clone(),
                content: format!("[{filename}]({PACKAGE_LINK_SCHEME}{path})"),
            });
            plan.notes.push(info(
                "pdfStatement",
                "The statement is the package's PDF, linked from the problem",
            ));
        }
    }
    if plan.statements.is_empty() {
        plan.notes.push(warning(
            "noStatement",
            "The package holds no statement; write one in the editor",
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::test_input as input;
    use broccoli_server_sdk::types::PackageNoteLevel;

    fn package(yaml: &'static str) -> Vec<(&'static str, &'static str)> {
        let mut files = vec![("task.yaml", yaml), ("statement/statement.pdf", "%PDF")];
        for (i, o) in [
            ("input/input0.txt", "output/output0.txt"),
            ("input/input1.txt", "output/output1.txt"),
            ("input/input2.txt", "output/output2.txt"),
        ] {
            files.push((i, "1\n"));
            files.push((o, "1\n"));
        }
        files
    }

    #[test]
    fn a_task_imports_its_limits_groups_and_pdf() {
        let yaml = "name: sum\ntitle: Summing\ntime_limit: 1.5\nmemory_limit: 256\nn_input: 3\nscore_type: GroupMin\nscore_type_parameters: [[0, 1], [40, 1], [60, 1]]\n";
        let plan = analyze(&input(&package(yaml)));
        assert!(
            plan.notes
                .iter()
                .all(|n| n.level != PackageNoteLevel::Error),
            "{:?}",
            plan.notes
        );
        assert_eq!(plan.title, "Summing");
        assert_eq!(plan.time_limit_ms, Some(1500));
        assert_eq!(plan.memory_limit_kb, Some(262_144));
        assert_eq!(plan.checker_format.as_deref(), Some("tokens"));
        let samples: Vec<bool> = plan.tests.iter().map(|t| t.sample).collect();
        assert_eq!(samples, [true, false, false]);
        assert_eq!(
            plan.configs[0].config["subtasks"],
            serde_json::json!([
                {"name": "Subtask 2", "scoring_method": "group_min", "max_score": 40.0, "test_cases": ["001"]},
                {"name": "Subtask 3", "scoring_method": "group_min", "max_score": 60.0, "test_cases": ["002"]}
            ])
        );
        crate::common::tests::assert_subtask_points(&plan);
        assert_eq!(
            plan.statements[0].content,
            "[statement.pdf](package:statement/statement.pdf)"
        );
    }

    #[test]
    fn gen_copy_lines_are_tests_and_a_bad_score_is_flagged() {
        let mut files = package("name: t\nn_input: 3\n");
        files.push((
            "gen/GEN",
            "# ST: 0\n#COPY: sample.in\n# ST: lots\n2\n#COPY: big.in\n",
        ));
        let plan = analyze(&input(&files));
        assert!(
            plan.notes.iter().any(|n| n.key.ends_with(".subtaskScore")),
            "{:?}",
            plan.notes
        );
        assert!(
            plan.notes.iter().all(|n| !n.key.ends_with(".groupSizes")),
            "{:?}",
            plan.notes
        );
        assert!(plan.tests[0].sample);
        assert_eq!(plan.tests[2].group.as_deref(), Some("Subtask 2"));
    }

    #[test]
    fn huge_counts_do_not_hang_or_overflow() {
        let yaml = "name: t\nn_input: 1e15\nscore_type: GroupMin\nscore_type_parameters: [[50, 18446744073709551615], [50, 18446744073709551615]]\n";
        let plan = analyze(&input(&package(yaml)));
        assert_eq!(plan.tests.len(), 3);
        let missing = plan
            .notes
            .iter()
            .find(|n| n.key.ends_with(".testsMissing"))
            .unwrap();
        assert_eq!(missing.params["count"], "999999999999997");
        assert!(plan.notes.iter().any(|n| n.key.ends_with(".groupSizes")));
    }

    #[test]
    fn gen_marks_subtasks_when_the_yaml_does_not() {
        let mut files = package("name: t\nn_input: 3\n");
        files.push(("gen/GEN", "# ST: 0\n1\n# ST: 100\n# a comment\n2\n3\n"));
        let plan = analyze(&input(&files));
        assert_eq!(
            plan.configs[0].config["subtasks"][0]["test_cases"],
            serde_json::json!(["001", "002"])
        );
    }

    #[test]
    fn a_manager_makes_a_communication_task_and_graders_are_compiled_with_solutions() {
        let mut files = package(
            "name: t\nscore_type: Sum\nscore_type_parameters: 10\nnum_processes: 2\nuser_io: fifo_io\n",
        );
        files.extend([
            ("check/manager.cpp", ""),
            ("sol/stub.cpp", ""),
            ("sol/t.h", ""),
            ("sol/solution.cpp", ""),
        ]);
        let plan = analyze(&input(&files));
        assert_eq!(plan.problem_type.as_deref(), Some("communication"));
        assert_eq!(plan.configs[0].config["num_processes"], 2);
        assert_eq!(plan.configs[0].config["communication_mode"], "fifo_args");
        let extra: Vec<&str> = plan
            .additional_files
            .iter()
            .map(|f| f.filename.as_str())
            .collect();
        assert_eq!(extra, ["stub.cpp", "t.h"]);
        assert!(
            plan.tests.iter().all(|t| t.score == 10),
            "three tests counted by their files"
        );
    }

    #[test]
    fn a_manager_without_its_source_is_an_error() {
        let mut files = package("name: t\n");
        files.push(("check/manager", "ELF"));
        let plan = analyze(&input(&files));
        let note = plan
            .notes
            .iter()
            .find(|n| n.key.ends_with(".managerSource"))
            .unwrap_or_else(|| panic!("{:?}", plan.notes));
        assert_eq!(note.level, PackageNoteLevel::Error);
    }

    #[test]
    fn fractional_points_per_test_keep_the_total() {
        let plan = analyze(&input(&package(
            "name: t\nn_input: 3\nscore_type: Sum\nscore_type_parameters: 33.3333333\n",
        )));
        let scores: Vec<i32> = plan.tests.iter().map(|t| t.score).collect();
        assert_eq!(scores, [34, 33, 33]);
    }

    #[test]
    fn groups_past_the_tests_are_left_out() {
        let plan = analyze(&input(&package(
            "name: t\nn_input: 3\nscore_type: GroupMin\nscore_type_parameters: [[40, 2], [30, 5], [30, 2]]\n",
        )));
        let subtasks = plan.configs[0].config["subtasks"].as_array().unwrap();
        assert_eq!(subtasks.len(), 2, "{subtasks:?}");
        let left_out = plan
            .notes
            .iter()
            .find(|n| n.key.ends_with(".emptySubtasks"))
            .unwrap();
        assert_eq!(left_out.params["names"], "Subtask 3");
    }

    #[test]
    fn a_c_grader_gets_its_header_too() {
        let mut files = package("name: t\n");
        files.extend([
            ("sol/grader.c", ""),
            ("sol/grader.cpp", ""),
            ("sol/t.h", ""),
        ]);
        let plan = analyze(&input(&files));
        let mut extra: Vec<(&str, &str)> = plan
            .additional_files
            .iter()
            .map(|f| (f.language.as_str(), f.filename.as_str()))
            .collect();
        extra.sort_unstable();
        assert_eq!(
            extra,
            [
                ("c", "grader.c"),
                ("c", "t.h"),
                ("cpp", "grader.cpp"),
                ("cpp", "t.h")
            ]
        );
    }

    #[test]
    fn a_cms_checker_is_an_error() {
        let mut files = package("name: t\n");
        files.push(("check/checker.cpp", "int main() {}\n"));
        let plan = analyze(&input(&files));
        assert!(
            plan.notes
                .iter()
                .any(|n| n.key == "problem-importers.note.cmsChecker"
                    && n.level == PackageNoteLevel::Error),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn output_only_and_group_threshold_tasks_are_errors() {
        let plan = analyze(&input(&package(
            "name: t\noutput_only: true\nscore_type: GroupThreshold\n",
        )));
        let errors = plan
            .notes
            .iter()
            .filter(|n| n.level == PackageNoteLevel::Error)
            .count();
        assert_eq!(errors, 2, "{:?}", plan.notes);
    }
}
