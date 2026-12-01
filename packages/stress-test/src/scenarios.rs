//! The workload a run judges: a scenario, read from data.
//!
//! A scenario is a directory holding a `scenario.toml` and the solution files
//! it names (see `scenarios/ab/scenario.toml` for the format). Each case is a
//! problem with one test case and a solution with the verdict it must get:
//! the correctness phase judges every case once and checks that verdict, and
//! the load phase submits the cases in proportion to their `load_weight`.
//! `--scenario <dir>` runs a scenario from disk; without it the run judges
//! the built-in A+B scenario, embedded in the binary.
//!
//! The contest and problem types are never chosen here by name: they are the
//! run's overrides, the scenario's own, or what the server's registries
//! offer (see `crate::bootstrap`).

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;

use serde::Deserialize;

use crate::dto::{SubmissionStatus, Verdict};

/// One case: a problem, its test case and a solution with its verdict.
///
/// A scenario is loaded once per run and lives for the whole process, so its
/// text is `'static`.
#[derive(Debug, Clone)]
pub struct Scenario {
    pub id: &'static str,
    pub language: &'static str,
    /// The submitted files: each name and its content.
    pub files: &'static [(&'static str, &'static str)],
    pub time_limit_ms: i32,
    pub memory_limit_kb: i32,
    pub checker_format: &'static str,
    pub test_input: &'static str,
    pub test_expected_output: &'static str,
    pub expected_status: SubmissionStatus,
    pub expected_verdict: Option<Verdict>,
    /// The case's share of the load mix; `0` keeps it out.
    pub load_weight: u32,
}

/// A loaded scenario: its cases and the types it is written for, if any.
#[derive(Debug, Clone, Copy)]
pub struct ScenarioSet {
    pub contest_type: Option<&'static str>,
    pub problem_type: Option<&'static str>,
    pub cases: &'static [Scenario],
    /// Each contest type's scoreboard route, for the mixed profile's
    /// scoreboard reads (`{contest_id}` marks the contest).
    pub scoreboards: &'static [(&'static str, &'static str)],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScenarioFile {
    contest_type: Option<String>,
    problem_type: Option<String>,
    #[serde(default)]
    defaults: CaseFields,
    #[serde(rename = "case")]
    cases: Vec<CaseFile>,
    #[serde(default)]
    scoreboards: BTreeMap<String, String>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(deny_unknown_fields)]
struct CaseFields {
    time_limit_ms: Option<i32>,
    memory_limit_kb: Option<i32>,
    checker_format: Option<String>,
    input: Option<String>,
    expected_output: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseFile {
    id: String,
    language: String,
    files: Vec<FileRef>,
    expected_status: SubmissionStatus,
    expected_verdict: Option<Verdict>,
    #[serde(default)]
    load_weight: u32,
    #[serde(flatten)]
    fields: CaseFields,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileRef {
    /// The name the file is submitted under.
    name: String,
    /// Its path, relative to the scenario directory.
    path: String,
}

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

impl ScenarioSet {
    /// Parses `scenario.toml` text, reading each file it names through
    /// `read` (a path relative to the scenario directory).
    pub fn parse(
        text: &str,
        mut read: impl FnMut(&str) -> anyhow::Result<String>,
    ) -> anyhow::Result<Self> {
        let file: ScenarioFile = toml::from_str(text)?;
        anyhow::ensure!(!file.cases.is_empty(), "the scenario has no case");
        let mut seen = HashSet::new();
        let mut cases = Vec::with_capacity(file.cases.len());
        for case in file.cases {
            anyhow::ensure!(
                seen.insert(case.id.clone()),
                "duplicate case id `{}`",
                case.id
            );
            let field = |own: Option<String>, default: &Option<String>, name: &str| {
                own.or_else(|| default.clone())
                    .ok_or_else(|| anyhow::anyhow!("case `{}` sets no {name}", case.id))
            };
            let number = |own: Option<i32>, default: Option<i32>, name: &str| {
                own.or(default)
                    .ok_or_else(|| anyhow::anyhow!("case `{}` sets no {name}", case.id))
            };
            let defaults = &file.defaults;
            let mut files = Vec::with_capacity(case.files.len());
            for file_ref in &case.files {
                let content = read(&file_ref.path).map_err(|e| {
                    anyhow::anyhow!("case `{}`: read {}: {e}", case.id, file_ref.path)
                })?;
                files.push((leak(file_ref.name.clone()), leak(content)));
            }
            anyhow::ensure!(!files.is_empty(), "case `{}` submits no file", case.id);
            cases.push(Scenario {
                time_limit_ms: number(
                    case.fields.time_limit_ms,
                    defaults.time_limit_ms,
                    "time_limit_ms",
                )?,
                memory_limit_kb: number(
                    case.fields.memory_limit_kb,
                    defaults.memory_limit_kb,
                    "memory_limit_kb",
                )?,
                checker_format: leak(field(
                    case.fields.checker_format.clone(),
                    &defaults.checker_format,
                    "checker_format",
                )?),
                test_input: leak(field(case.fields.input.clone(), &defaults.input, "input")?),
                test_expected_output: leak(field(
                    case.fields.expected_output.clone(),
                    &defaults.expected_output,
                    "expected_output",
                )?),
                id: leak(case.id),
                language: leak(case.language),
                files: Box::leak(files.into_boxed_slice()),
                expected_status: case.expected_status,
                expected_verdict: case.expected_verdict,
                load_weight: case.load_weight,
            });
        }
        Ok(Self {
            contest_type: file.contest_type.map(leak),
            problem_type: file.problem_type.map(leak),
            cases: Box::leak(cases.into_boxed_slice()),
            scoreboards: Box::leak(
                file.scoreboards
                    .into_iter()
                    .map(|(contest_type, route)| (leak(contest_type), leak(route)))
                    .collect::<Vec<_>>()
                    .into_boxed_slice(),
            ),
        })
    }

    /// The scoreboard route the scenario gives `contest_type`, if any.
    pub fn scoreboard(&self, contest_type: &str) -> Option<&'static str> {
        self.scoreboards
            .iter()
            .find(|(of, _)| *of == contest_type)
            .map(|(_, route)| *route)
    }

    /// The scenario in directory `dir`.
    pub fn load(dir: &Path) -> anyhow::Result<Self> {
        let manifest = dir.join("scenario.toml");
        let text = std::fs::read_to_string(&manifest)
            .map_err(|e| anyhow::anyhow!("read {}: {e}", manifest.display()))?;
        Self::parse(&text, |path| Ok(std::fs::read_to_string(dir.join(path))?))
            .map_err(|e| anyhow::anyhow!("{}: {e}", manifest.display()))
    }

    /// The built-in A+B scenario, embedded from `scenarios/ab`.
    pub fn builtin() -> Self {
        static BUILTIN: OnceLock<ScenarioSet> = OnceLock::new();
        *BUILTIN.get_or_init(|| {
            let files: BTreeMap<&str, &str> = embedded::FILES.iter().copied().collect();
            let text = files
                .get("scenario.toml")
                .expect("the built-in scenario has a scenario.toml");
            Self::parse(text, |path| {
                files
                    .get(path)
                    .map(|content| content.to_string())
                    .ok_or_else(|| anyhow::anyhow!("no such file in the built-in scenario"))
            })
            .expect("the built-in scenario parses")
        })
    }
}

/// The built-in scenario's cases.
pub fn builtin_scenarios() -> &'static [Scenario] {
    ScenarioSet::builtin().cases
}

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/builtin_scenario.rs"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_builtin_scenario_loads_with_unique_ids() {
        let set = ScenarioSet::builtin();
        let ids: HashSet<_> = set.cases.iter().map(|case| case.id).collect();
        assert_eq!(ids.len(), set.cases.len());
        assert!(set.cases.iter().any(|case| case.load_weight > 0));
    }

    #[test]
    fn the_builtin_scenario_on_disk_is_the_embedded_one() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("scenarios/ab");
        let on_disk = ScenarioSet::load(&dir).expect("load the scenario from disk");
        let embedded = ScenarioSet::builtin();
        assert_eq!(on_disk.cases.len(), embedded.cases.len());
        for (a, b) in on_disk.cases.iter().zip(embedded.cases) {
            assert_eq!((a.id, a.files), (b.id, b.files));
        }
    }

    #[test]
    fn a_case_takes_the_defaults_it_does_not_set() {
        let set = ScenarioSet::parse(
            r#"
            [defaults]
            time_limit_ms = 1000
            memory_limit_kb = 1024
            checker_format = "fmt"
            input = "in"
            expected_output = "out"

            [[case]]
            id = "a"
            language = "lang"
            files = [{ name = "main", path = "a.src" }]
            checker_format = "other"
            expected_status = "CompilationError"
            "#,
            |path| Ok(format!("content of {path}")),
        )
        .expect("parse");
        let case = &set.cases[0];
        assert_eq!(case.checker_format, "other");
        assert_eq!((case.time_limit_ms, case.test_input), (1000, "in"));
        assert_eq!(case.files, &[("main", "content of a.src")]);
        assert_eq!(case.load_weight, 0);
        assert_eq!(set.contest_type, None);
        assert_eq!(set.scoreboard("any"), None);
    }

    #[test]
    fn a_case_missing_a_field_with_no_default_is_refused() {
        let error = ScenarioSet::parse(
            r#"
            [[case]]
            id = "a"
            language = "lang"
            files = [{ name = "main", path = "a.src" }]
            expected_status = "Judged"
            "#,
            |_| Ok(String::new()),
        )
        .expect_err("no time limit");
        assert!(error.to_string().contains("time_limit_ms"), "{error}");
    }
}
