//! What the `task` namespace's validate function says beyond its schema:
//! subtasks that the scoring in [`crate::subtasks`] would silently score
//! wrong for the problem's current test data, and a problem judging would
//! refuse whatever the subtasks say.

use std::collections::HashSet;

use broccoli_server_sdk::types::{ConfigValidateOutput, ConfigViolation, TestCaseRow};

use crate::config::{SubtaskDef, SubtaskScoringMethod};
use crate::subtasks::{
    Counting, Member, MemberIndex, Unjudgeable, effective_subtasks, unjudgeable,
};

/// The validate answer for `subtasks` over `test_cases`.
///
/// Its errors, which refuse the config, are what is wrong with the subtasks
/// whatever the test data:
///
/// - two subtasks with the same name, which contestants cannot tell apart;
/// - a subtask with no members, which can never score;
/// - a member written twice in one subtask, which a `sum` subtask counts
///   twice;
/// - a prerequisite (`depends_on`) no subtask has, written twice, or on a
///   cycle of prerequisites, which no submission could ever pass.
///
/// Its issues, which leave the config stored and list it on the problem's
/// config issues until the test data changes, are every reason the
/// subtasks cannot score `test_cases` as they stand:
///
/// - a member that names no test case, or names several (a label two test
///   cases share, or a label that is another test case's id), since scoring
///   would count it as 0 or as whichever case it happens to find;
/// - two members that name the same test case, which a `sum` subtask counts
///   twice;
/// - a `sum` subtask whose members all weigh 0, which can never score;
/// - a sample that carries points no subtask counts, which scores nothing;
/// - a problem judging would refuse outright ([`unjudgeable`]), in the words
///   the refused submission records: one with no test cases yet, or none of
///   whose subtasks can score. The host checks the defaults (no subtasks) of
///   every problem in an IOI contest, so it shows before anyone submits.
///
/// Staff can then fix the test data and the subtasks in either order.
pub fn check_task(subtasks: &[SubtaskDef], test_cases: &[TestCaseRow]) -> ConfigValidateOutput {
    let mut output = ConfigValidateOutput::default();
    check_subtasks(subtasks, test_cases, &mut output);
    check_prerequisites(subtasks, &mut output);
    check_uncounted_points(subtasks, test_cases, &mut output);
    if let Some(reason) = unjudgeable(subtasks, test_cases) {
        let key = match reason {
            Unjudgeable::NoTestCases => "ioi.config.task.problemHasNoTestCases",
            Unjudgeable::NothingToScore => "ioi.config.task.nothingToScore",
        };
        output
            .issues
            .push(ConfigViolation::new("subtasks", reason.message()).key(key));
    }
    output
}

/// A test case that carries points no subtask counts ([`Counting`]): it
/// scores nothing, so its points are ignored. A sample is still judged for
/// its feedback; any other such case is not judged at all.
fn check_uncounted_points(
    subtasks: &[SubtaskDef],
    test_cases: &[TestCaseRow],
    output: &mut ConfigValidateOutput,
) {
    let counting = Counting::new(&effective_subtasks(subtasks, test_cases), test_cases);
    for tc in test_cases {
        if tc.score > 0.0 && !counting.counts(tc.id) {
            let name = tc.label.clone().unwrap_or_else(|| tc.id.to_string());
            output.issues.push(
                ConfigViolation::new(
                    "subtasks",
                    format!(
                        "test case '{name}' carries {} points, but no subtask names it, so it scores nothing",
                        tc.score
                    ),
                )
                .key("ioi.config.task.scoreIgnored")
                .param("testCase", name.as_str())
                .param("score", tc.score),
            );
        }
    }
}

/// The prerequisite errors [`check_task`] lists. A cycle is reported once,
/// at the link from the first subtask on it, with the cycle written out.
fn check_prerequisites(subtasks: &[SubtaskDef], output: &mut ConfigValidateOutput) {
    let index_of = |name: &str| subtasks.iter().position(|s| s.name == name);
    // The prerequisites of each subtask that name one, each once.
    let mut links: Vec<Vec<(usize, usize)>> = vec![Vec::new(); subtasks.len()];
    for (i, subtask) in subtasks.iter().enumerate() {
        let mut written = HashSet::new();
        for (j, name) in subtask.depends_on.iter().enumerate() {
            let path = format!("subtasks[{i}].depends_on[{j}]");
            if !written.insert(name.as_str()) {
                output.errors.push(
                    ConfigViolation::new(path, format!("dependency '{name}' is listed twice"))
                        .key("ioi.config.task.duplicatePrerequisite")
                        .param("name", name.as_str()),
                );
                continue;
            }
            match index_of(name) {
                Some(p) => links[i].push((j, p)),
                None => output.errors.push(
                    ConfigViolation::new(path, format!("no subtask named '{name}'"))
                        .key("ioi.config.task.unknownPrerequisite")
                        .param("name", name.as_str()),
                ),
            }
        }
    }

    let mut on_reported_cycle = vec![false; subtasks.len()];
    for i in 0..subtasks.len() {
        if on_reported_cycle[i] {
            continue;
        }
        for &(j, p) in &links[i] {
            let Some(back) = path_between(&links, p, i) else {
                continue;
            };
            let mut cycle = vec![i];
            cycle.extend(back);
            for &k in &cycle {
                on_reported_cycle[k] = true;
            }
            let walk = cycle
                .iter()
                .map(|&k| subtasks[k].name.as_str())
                .collect::<Vec<_>>()
                .join(" -> ");
            output.errors.push(
                ConfigViolation::new(
                    format!("subtasks[{i}].depends_on[{j}]"),
                    format!("circular dependency: {walk}"),
                )
                .key("ioi.config.task.prerequisiteCycle")
                .param("cycle", walk.as_str()),
            );
            break;
        }
    }
}

/// The subtasks from `from` to `to` along prerequisite `links`, both ends
/// included, when `to` can be reached.
fn path_between(links: &[Vec<(usize, usize)>], from: usize, to: usize) -> Option<Vec<usize>> {
    let mut came_from: Vec<Option<usize>> = vec![None; links.len()];
    let mut seen = vec![false; links.len()];
    let mut queue = std::collections::VecDeque::from([from]);
    seen[from] = true;
    while let Some(k) = queue.pop_front() {
        if k == to {
            let mut path = vec![k];
            let mut at = k;
            while let Some(prev) = came_from[at] {
                path.push(prev);
                at = prev;
            }
            path.reverse();
            return Some(path);
        }
        for &(_, next) in &links[k] {
            if !seen[next] {
                seen[next] = true;
                came_from[next] = Some(k);
                queue.push_back(next);
            }
        }
    }
    None
}

fn check_subtasks(
    subtasks: &[SubtaskDef],
    test_cases: &[TestCaseRow],
    output: &mut ConfigValidateOutput,
) {
    let index = MemberIndex::new(test_cases);
    let mut names = HashSet::new();
    for (i, subtask) in subtasks.iter().enumerate() {
        if !names.insert(subtask.name.as_str()) {
            output.errors.push(
                ConfigViolation::new(
                    format!("subtasks[{i}].name"),
                    format!("another subtask is already named '{}'", subtask.name),
                )
                .key("ioi.config.task.nameTaken")
                .param("name", subtask.name.as_str()),
            );
        }
        if subtask.test_cases.is_empty() {
            output.errors.push(
                ConfigViolation::new(
                    format!("subtasks[{i}].test_cases"),
                    "a subtask needs at least one test case",
                )
                .key("ioi.config.task.noTestCases"),
            );
            continue;
        }

        let mut written = HashSet::new();
        let mut members = HashSet::new();
        let mut total_weight = 0.0;
        let mut all_resolved = true;
        for (j, key) in subtask.test_cases.iter().enumerate() {
            let path = format!("subtasks[{i}].test_cases[{j}]");
            let twice = || {
                ConfigViolation::new(
                    path.clone(),
                    format!("test case '{key}' is already in this subtask"),
                )
                .key("ioi.config.task.duplicateTestCase")
                .param("testCase", key.as_str())
            };
            if !written.insert(key.as_str()) {
                output.errors.push(twice());
                continue;
            }
            match index.resolve(key) {
                Member::Unknown => {
                    all_resolved = false;
                    output.issues.push(
                        ConfigViolation::new(
                            path,
                            format!("this problem has no test case '{key}'"),
                        )
                        .key("ioi.config.task.unknownTestCase")
                        .param("testCase", key.as_str()),
                    );
                }
                Member::One(tc) => {
                    if members.insert(tc.id) {
                        total_weight += tc.score.max(0.0);
                    } else {
                        output.issues.push(twice());
                    }
                }
                Member::Ambiguous(count) => {
                    all_resolved = false;
                    output.issues.push(
                        ConfigViolation::new(
                            path,
                            format!("'{key}' names {count} test cases; refer to one by its id"),
                        )
                        .key("ioi.config.task.ambiguousTestCase")
                        .param("testCase", key.as_str())
                        .param("count", count),
                    );
                }
            }
        }
        if subtask.scoring_method == SubtaskScoringMethod::Sum
            && all_resolved
            && total_weight <= 0.0
        {
            output.issues.push(
                ConfigViolation::new(
                    format!("subtasks[{i}].test_cases"),
                    "every test case of this sum subtask has score 0, so it can never score",
                )
                .key("ioi.config.task.zeroWeight"),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use broccoli_server_sdk::types::TestCaseBodyRef;

    use super::*;

    fn tc(id: i32, score: f64, label: Option<&str>) -> TestCaseRow {
        TestCaseRow {
            id,
            score,
            is_sample: false,
            position: id,
            description: None,
            label: label.map(String::from),
            input: TestCaseBodyRef::Missing,
            expected_output: TestCaseBodyRef::Missing,
            is_custom: false,
        }
    }

    fn subtask(name: &str, method: SubtaskScoringMethod, members: &[&str]) -> SubtaskDef {
        SubtaskDef {
            name: name.into(),
            scoring_method: method,
            max_score: 100.0,
            test_cases: members.iter().map(|m| m.to_string()).collect(),
            depends_on: Vec::new(),
        }
    }

    fn paths(violations: &[ConfigViolation]) -> Vec<&str> {
        violations.iter().map(|v| v.path.as_str()).collect()
    }

    /// The paths of the errors and of the issues `check_task` reports.
    fn found(subtasks: &[SubtaskDef], cases: &[TestCaseRow]) -> (Vec<String>, Vec<String>) {
        let output = check_task(subtasks, cases);
        let paths = |v: &[ConfigViolation]| v.iter().map(|v| v.path.clone()).collect();
        (paths(&output.errors), paths(&output.issues))
    }

    fn problem() -> Vec<TestCaseRow> {
        vec![
            tc(11, 10.0, Some("a")),
            tc(12, 10.0, Some("b")),
            tc(13, 0.0, None),
        ]
    }

    #[test]
    fn subtasks_over_existing_test_cases_by_label_or_id_are_accepted() {
        let subtasks = [
            subtask("S1", SubtaskScoringMethod::GroupMin, &["a", "12"]),
            subtask("S2", SubtaskScoringMethod::Sum, &["b", "13"]),
        ];
        assert_eq!(found(&subtasks, &problem()), (vec![], vec![]));
    }

    /// Whether a member names a test case depends on the test data, so a
    /// member that names none is an issue the data or the subtask resolves,
    /// never a refusal.
    #[test]
    fn a_member_that_names_no_test_case_is_an_issue() {
        let subtasks = [subtask("S", SubtaskScoringMethod::Sum, &["a", "nope", "b"])];
        let output = check_task(&subtasks, &problem());
        assert_eq!(output.errors, []);
        assert_eq!(paths(&output.issues), ["subtasks[0].test_cases[1]"]);
        assert!(output.issues[0].message.contains("'nope'"), "{output:?}");
    }

    #[test]
    fn a_label_two_test_cases_share_is_an_ambiguous_issue() {
        let cases = vec![tc(11, 10.0, Some("a")), tc(12, 10.0, Some("a"))];
        let subtasks = [subtask("S", SubtaskScoringMethod::GroupMin, &["a", "12"])];
        // The shared label names neither case, so case 11's points count
        // toward no subtask.
        assert_eq!(
            found(&subtasks, &cases),
            (
                vec![],
                vec![
                    "subtasks[0].test_cases[0]".to_string(),
                    "subtasks".to_string()
                ]
            )
        );
    }

    /// A member written twice is wrong whatever the test data; two members
    /// that name one test case are so only by the data.
    #[test]
    fn one_test_case_twice_in_a_subtask_is_refused_only_when_written_twice() {
        let written_twice = [subtask("S", SubtaskScoringMethod::Sum, &["a", "a", "b"])];
        assert_eq!(
            found(&written_twice, &problem()),
            (vec!["subtasks[0].test_cases[1]".to_string()], vec![])
        );
        let named_twice = [subtask("S", SubtaskScoringMethod::Sum, &["a", "11", "b"])];
        assert_eq!(
            found(&named_twice, &problem()),
            (vec![], vec!["subtasks[0].test_cases[1]".to_string()])
        );
    }

    #[test]
    fn subtasks_that_can_never_score_are_refused_or_reported_by_what_decides_it() {
        let subtasks = [
            subtask("Empty", SubtaskScoringMethod::GroupMin, &[]),
            subtask("Weightless", SubtaskScoringMethod::Sum, &["13"]),
            subtask("Pass/fail", SubtaskScoringMethod::GroupMin, &["13"]),
            subtask("Rest", SubtaskScoringMethod::GroupMin, &["a", "b"]),
        ];
        assert_eq!(
            found(&subtasks, &problem()),
            (
                vec!["subtasks[0].test_cases".to_string()],
                vec!["subtasks[1].test_cases".to_string()]
            ),
            "an empty subtask is wrong by itself, a weightless one by its test cases' scores"
        );
    }

    #[test]
    fn two_subtasks_with_one_name_are_refused() {
        let subtasks = [
            subtask("S", SubtaskScoringMethod::GroupMin, &["a"]),
            subtask("S", SubtaskScoringMethod::GroupMin, &["b"]),
        ];
        assert_eq!(
            found(&subtasks, &problem()),
            (vec!["subtasks[1].name".to_string()], vec![])
        );
    }

    fn after(mut subtask: SubtaskDef, prerequisites: &[&str]) -> SubtaskDef {
        subtask.depends_on = prerequisites.iter().map(|p| p.to_string()).collect();
        subtask
    }

    #[test]
    fn a_subtask_after_another_existing_subtask_is_accepted() {
        let subtasks = [
            subtask("S1", SubtaskScoringMethod::GroupMin, &["a"]),
            after(
                subtask("S2", SubtaskScoringMethod::GroupMin, &["b"]),
                &["S1"],
            ),
        ];
        assert_eq!(found(&subtasks, &problem()), (vec![], vec![]));
    }

    #[test]
    fn a_prerequisite_no_subtask_has_is_refused() {
        let subtasks = [after(
            subtask("S1", SubtaskScoringMethod::GroupMin, &["a"]),
            &["S9"],
        )];
        let output = check_task(&subtasks, &problem());
        assert_eq!(paths(&output.errors), ["subtasks[0].depends_on[0]"]);
        assert_eq!(
            output.errors[0].key.as_deref(),
            Some("ioi.config.task.unknownPrerequisite")
        );
        assert!(output.errors[0].message.contains("'S9'"), "{output:?}");
    }

    #[test]
    fn a_subtask_after_itself_is_refused() {
        let subtasks = [after(
            subtask("S1", SubtaskScoringMethod::GroupMin, &["a"]),
            &["S1"],
        )];
        let output = check_task(&subtasks, &problem());
        assert_eq!(paths(&output.errors), ["subtasks[0].depends_on[0]"]);
        assert_eq!(
            output.errors[0].key.as_deref(),
            Some("ioi.config.task.prerequisiteCycle")
        );
    }

    /// A cycle is refused once, at the first subtask on it, and its
    /// message walks the cycle so staff see which link to cut.
    #[test]
    fn prerequisites_that_form_a_cycle_are_refused_once() {
        let subtasks = [
            subtask("S0", SubtaskScoringMethod::GroupMin, &["a"]),
            after(
                subtask("S1", SubtaskScoringMethod::GroupMin, &["a"]),
                &["S0", "S3"],
            ),
            after(
                subtask("S2", SubtaskScoringMethod::GroupMin, &["b"]),
                &["S1"],
            ),
            after(
                subtask("S3", SubtaskScoringMethod::GroupMin, &["b"]),
                &["S2"],
            ),
        ];
        let output = check_task(&subtasks, &problem());
        assert_eq!(paths(&output.errors), ["subtasks[1].depends_on[1]"]);
        assert_eq!(
            output.errors[0].key.as_deref(),
            Some("ioi.config.task.prerequisiteCycle")
        );
        assert!(
            output.errors[0].message.contains("S1 -> S3 -> S2 -> S1"),
            "{output:?}"
        );
    }

    #[test]
    fn a_prerequisite_written_twice_is_refused() {
        let subtasks = [
            subtask("S1", SubtaskScoringMethod::GroupMin, &["a"]),
            after(
                subtask("S2", SubtaskScoringMethod::GroupMin, &["b"]),
                &["S1", "S1"],
            ),
        ];
        let output = check_task(&subtasks, &problem());
        assert_eq!(paths(&output.errors), ["subtasks[1].depends_on[1]"]);
        assert_eq!(
            output.errors[0].key.as_deref(),
            Some("ioi.config.task.duplicatePrerequisite")
        );
    }

    /// A sample scores nothing unless a subtask names it, so points it
    /// carries are ignored: staff learn so, and the config stands.
    #[test]
    fn a_case_that_carries_points_no_subtask_counts_is_an_issue() {
        let mut sample = tc(1, 50.0, Some("sample_01"));
        sample.is_sample = true;
        let cases = vec![
            sample.clone(),
            tc(2, 100.0, Some("a")),
            tc(3, 30.0, Some("b")),
        ];
        let keyed = |subtasks: &[SubtaskDef]| {
            let output = check_task(subtasks, &cases);
            assert_eq!(output.errors, []);
            output
                .issues
                .into_iter()
                .map(|v| (v.path, v.key, v.message))
                .collect::<Vec<_>>()
        };

        // The default subtask counts every weighted case but the sample.
        let issues = keyed(&[]);
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert_eq!(issues[0].0, "subtasks");
        assert_eq!(issues[0].1.as_deref(), Some("ioi.config.task.scoreIgnored"));
        assert!(issues[0].2.contains("'sample_01'"), "{issues:?}");

        // A configured subtask that leaves a weighted case out ignores its
        // points too, sample or not.
        let only_a = [subtask("A", SubtaskScoringMethod::Sum, &["a"])];
        let names: Vec<_> = keyed(&only_a)
            .into_iter()
            .filter(|(_, key, _)| key.as_deref() == Some("ioi.config.task.scoreIgnored"))
            .map(|(_, _, message)| message)
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(names[0].contains("'sample_01'") && names[1].contains("'b'"));

        // A subtask that names every weighted case counts them all.
        let named = [subtask(
            "S",
            SubtaskScoringMethod::Sum,
            &["sample_01", "a", "b"],
        )];
        assert_eq!(found(&named, &cases), (vec![], vec![]));
        // A case worth nothing ignores nothing.
        let mut free = sample;
        free.score = 0.0;
        assert_eq!(
            found(&[], &[free, tc(2, 100.0, Some("a"))]),
            (vec![], vec![])
        );
    }

    /// A problem judging would refuse is an issue, never a refusal, by the
    /// same rule judging reads (`subtasks::unjudgeable`): its test data is
    /// not ready yet, and nothing in the subtasks is wrong.
    #[test]
    fn a_problem_with_nothing_to_judge_is_an_issue_not_a_refusal() {
        let keys = |subtasks: &[SubtaskDef], cases: &[TestCaseRow]| -> Vec<String> {
            let output = check_task(subtasks, cases);
            assert_eq!(output.errors, [], "nothing in the subtasks is wrong");
            output.issues.into_iter().filter_map(|v| v.key).collect()
        };
        assert_eq!(
            keys(&[], &[]),
            vec!["ioi.config.task.problemHasNoTestCases"]
        );
        assert_eq!(
            keys(&[], &[tc(1, 0.0, None)]),
            vec!["ioi.config.task.nothingToScore"]
        );
        assert!(keys(&[], &[tc(1, 10.0, None)]).is_empty());
        let mut sample = tc(1, 0.0, None);
        sample.is_sample = true;
        assert_eq!(
            keys(&[], &[sample]),
            vec!["ioi.config.task.nothingToScore"],
            "a sample is judged but scores nothing"
        );
    }
}
