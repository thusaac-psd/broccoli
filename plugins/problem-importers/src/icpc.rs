//! ICPC problem packages: the Kattis problem package format
//! (<https://www.kattis.com/problem-package-format/>), legacy and 2025-09,
//! which DOMjudge imports too. `problem.yaml` (or DOMjudge's
//! `domjudge-problem.ini`) describes the problem, `data/sample/` and
//! `data/secret/` hold the tests as `.in` and `.ans` pairs, with their
//! settings in `test_group.yaml` (`testdata.yaml` in legacy), and
//! `statement/` (`problem_statement/` in legacy) the statements.

use std::collections::{BTreeMap, BTreeSet};

use broccoli_server_sdk::types::{
    PACKAGE_LINK_SCHEME, PackageAdditionalFile, PackageAnalyzeInput, PackageConfig, PackagePlan,
    PackageStatement, PackageTest,
};
use serde_yaml::Value;

use crate::common::{
    Rounding, Subtask, apply_subtasks, attach, basename, dirname, error, fit_labels,
    float_tolerance_config, headings, image_missing, info, join, latex_argument, link_markdown,
    natural_cmp, spread_scores, unlink_package_file, warning,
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

/// The versions of the format read as 2025-09 is: it and the drafts before
/// it.
const NEW_VERSIONS: [&str; 4] = ["2025-09", "2025-09-draft", "2023-07-draft", "draft"];
/// The versions read as legacy is; a package that names none is one.
const LEGACY_VERSIONS: [&str; 2] = ["legacy", "legacy-icpc"];

/// The memory limit of a package that states none: the format's typical
/// system default.
const DEFAULT_MEMORY_MIB: i32 = 2048;

pub fn analyze(input: &PackageAnalyzeInput) -> PackagePlan {
    let mut plan = PackagePlan::default();
    let problem = yaml(input, "problem.yaml", &mut plan).unwrap_or(Value::Null);
    let ini = input
        .text("domjudge-problem.ini")
        .map(read_ini)
        .unwrap_or_default();

    let version = match problem.get("problem_format_version") {
        Some(Value::String(version)) => version.trim().to_string(),
        _ => "legacy".to_string(),
    };
    let legacy = LEGACY_VERSIONS.contains(&version.as_str());
    if !legacy && !NEW_VERSIONS.contains(&version.as_str()) {
        plan.notes.push(
            warning(
                "unknownFormatVersion",
                format!("The package is in version {version} of the format, which is read as 2025-09; check everything it became"),
            )
            .with("version", &version),
        );
    }

    // The 2025-09 format names a `type`; the legacy one a `validation` too.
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
    let unsupported: Vec<&str> = kinds
        .iter()
        .map(String::as_str)
        .filter(|kind| {
            !["pass-fail", "scoring", "score", "interactive", "multi-pass"].contains(kind)
        })
        .collect();
    if !unsupported.is_empty() {
        let kinds = unsupported.join(", ");
        plan.notes.push(
            error(
                "typeUnsupported",
                format!("No problem type here judges {kinds} problems"),
            )
            .with("type", kinds),
        );
    }
    if has_directory(input, "static_validator") {
        plan.notes.push(error(
            "staticValidator",
            "The package scores or refuses solutions by their source with a static validator, which nothing here runs",
        ));
    }
    if problem
        .get("constants")
        .and_then(Value::as_mapping)
        .is_some_and(|constants| !constants.is_empty())
    {
        plan.notes.push(warning(
            "constants",
            "The package's constants are not filled in; replace each {{name}} in the statement and the included files",
        ));
    }
    let scoring = has("scoring") || has("score");
    if scoring
        && problem
            .get("grading")
            .and_then(|g| g.get("objective"))
            .and_then(Value::as_str)
            == Some("min")
    {
        plan.notes.push(error(
            "minimizeUnsupported",
            "The lowest score wins this problem; here the highest does",
        ));
    }
    let settings = Settings::read(input, &mut plan);

    plan.title = title(input, &problem, &ini);
    read_limits(input, &problem, &ini, &mut plan);
    plan.problem_type = Some(stack::BATCH.into());
    read_tests(input, &mut plan);
    read_validator(input, &problem, &validation, &settings, &mut plan);
    fit_labels(&mut plan.tests);
    if scoring {
        read_scoring(input, &settings, legacy, &mut plan);
    } else {
        spread_scores(&mut plan.tests);
        if !plan.tests.is_empty() {
            plan.notes.push(info(
                "passFail",
                "The problem is pass-fail; its tests share 100 points, and an ICPC-style contest counts only a full solve",
            ));
        }
    }
    read_included(input, &mut plan);
    read_statements(input, &mut plan);
    read_attachments(input, &mut plan);
    plan
}

fn has_directory(input: &PackageAnalyzeInput, dir: &str) -> bool {
    under(input, dir).next().is_some()
}

/// The files under `dir`, as their package path and their path in it.
fn under<'a>(
    input: &'a PackageAnalyzeInput,
    dir: &'a str,
) -> impl Iterator<Item = (&'a str, &'a str)> {
    input.files.iter().filter_map(move |f| {
        let inside = f.path.strip_prefix(dir)?.strip_prefix('/')?;
        Some((f.path.as_str(), inside))
    })
}

const SAMPLE: &str = "data/sample";
const SECRET: &str = "data/secret";

/// The settings of the test data's folders, by folder: each one's
/// `test_group.yaml`, or `testdata.yaml` in legacy.
struct Settings(BTreeMap<String, Value>);

impl Settings {
    fn read(input: &PackageAnalyzeInput, plan: &mut PackagePlan) -> Self {
        let mut by_dir = BTreeMap::new();
        for path in input.texts.keys() {
            let dir = dirname(path);
            let within = |top: &str| dir == top || dir.starts_with(&format!("{top}/"));
            if matches!(basename(path), "test_group.yaml" | "testdata.yaml")
                && (dir == "data" || within(SAMPLE) || within(SECRET))
                && let Some(value) = yaml(input, path, plan)
            {
                by_dir.insert(dir.to_string(), value);
            }
        }
        Self(by_dir)
    }

    fn of(&self, dir: &str) -> Option<&Value> {
        self.0.get(dir)
    }

    /// `key` as `dir` sets it, else as the nearest folder above it does.
    fn nearest(&self, dir: &str, key: &str) -> Option<&Value> {
        let mut at = dir;
        loop {
            if let Some(value) = self.of(at).and_then(|v| v.get(key)) {
                return Some(value);
            }
            if at.is_empty() {
                return None;
            }
            at = dirname(at);
        }
    }

    /// The folders inside `dir` that have settings, by their path in it.
    fn inside<'a>(&'a self, dir: &'a str) -> impl Iterator<Item = &'a str> {
        self.0
            .keys()
            .filter_map(move |d| d.strip_prefix(dir)?.strip_prefix('/'))
    }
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
    let memory = number(limits.and_then(|l| l.get("memory"))).filter(|m| *m > 0.0);
    plan.memory_limit_kb = Some(match memory {
        Some(mib) => (mib * 1024.0).round() as i32,
        None => {
            plan.notes.push(
                warning(
                    "noMemoryLimit",
                    format!("The package sets no memory limit, so the format's usual {DEFAULT_MEMORY_MIB} MiB applies, or the most this server allows if lower"),
                )
                .with("limit", DEFAULT_MEMORY_MIB),
            );
            DEFAULT_MEMORY_MIB * 1024
        }
    });
}

/// How the default output validator compares outputs, from its arguments.
#[derive(Debug, Clone, Default, PartialEq)]
struct Comparison {
    /// The absolute and relative tolerance of numbers, when either is set.
    tolerance: Option<(f64, f64)>,
    case_sensitive: bool,
    space_sensitive: bool,
    /// Arguments the validator does not have, or whose value is no number.
    unknown: BTreeSet<String>,
}

impl Comparison {
    fn of(args: &[String]) -> Self {
        let mut comparison = Self::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "case_sensitive" => comparison.case_sensitive = true,
                "space_change_sensitive" => comparison.space_sensitive = true,
                "float_tolerance" | "float_absolute_tolerance" | "float_relative_tolerance" => {
                    let Some(epsilon) = args.next().and_then(|v| v.parse::<f64>().ok()) else {
                        comparison.unknown.insert(arg.clone());
                        continue;
                    };
                    let (abs, rel) = comparison.tolerance.get_or_insert((0.0, 0.0));
                    if arg != "float_relative_tolerance" {
                        *abs = epsilon;
                    }
                    if arg != "float_absolute_tolerance" {
                        *rel = epsilon;
                    }
                }
                _ => {
                    comparison.unknown.insert(arg.clone());
                }
            }
        }
        comparison
    }
}

fn read_validator(
    input: &PackageAnalyzeInput,
    problem: &Value,
    validation: &[String],
    settings: &Settings,
    plan: &mut PackagePlan,
) {
    let custom = validation.first().map(String::as_str) == Some("custom")
        || has_directory(input, "output_validators")
        || has_directory(input, "output_validator");
    if custom {
        plan.checker_format = Some(stack::TESTLIB.into());
        plan.notes.push(error(
            "customValidator",
            "The package's output validator follows the Kattis protocol, which testlib checkers do not; port it to a testlib checker and import the package again",
        ));
        return;
    }
    let mut shared = words(problem.get("validator_flags"));
    shared.extend(words(problem.get("output_validator_args")));
    let of_folder = |dir: &str| {
        let mut args = shared.clone();
        args.extend(words(
            settings
                .nearest(dir, "output_validator_args")
                .or_else(|| settings.nearest(dir, "output_validator_flags")),
        ));
        args
    };
    // Each test is compared by its own settings, else its folder's; a problem
    // here has one checker for all of them.
    let mut secret: Vec<Comparison> = Vec::new();
    let mut sample: Vec<Comparison> = Vec::new();
    let paths: Vec<(String, bool)> = plan
        .tests
        .iter()
        .map(|t| (t.input.clone(), t.sample))
        .collect();
    for (path, is_sample) in paths {
        let own = format!("{}.yaml", path.trim_end_matches(".in"));
        let own = yaml(input, &own, plan);
        let args = match own.as_ref().and_then(|v| v.get("output_validator_args")) {
            Some(own) => {
                let mut args = shared.clone();
                args.extend(words(Some(own)));
                args
            }
            None => of_folder(dirname(&path)),
        };
        let comparison = Comparison::of(&args);
        let met = if is_sample { &mut sample } else { &mut secret };
        if !met.contains(&comparison) {
            met.push(comparison);
        }
    }
    if secret.len() > 1 {
        plan.notes.push(error(
            "validatorArgsDiffer",
            "Tests are compared with different output validator arguments; here one checker setting holds for every test",
        ));
    }
    let comparison = secret
        .into_iter()
        .next()
        .unwrap_or_else(|| Comparison::of(&of_folder(SECRET)));
    if sample.iter().any(|s| *s != comparison) {
        plan.notes.push(warning(
            "sampleArgsDiffer",
            "The samples are compared with other output validator arguments than the secret tests; here they are compared as the secret tests are",
        ));
    }
    if let Some((abs, rel)) = comparison.tolerance {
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
    } else if comparison.case_sensitive {
        plan.checker_format = Some(stack::TOKENS.into());
    } else {
        plan.checker_format = Some(stack::TOKENS_CASE_INSENSITIVE.into());
    }
    if comparison.space_sensitive {
        plan.notes.push(info(
            "spaceInsensitive",
            "The package's validator counts changes in spacing; outputs here are compared token by token, so spacing is not checked",
        ));
    }
    if !comparison.unknown.is_empty() {
        let args = comparison
            .unknown
            .into_iter()
            .collect::<Vec<_>>()
            .join(", ");
        plan.notes.push(
            warning(
                "validatorArgUnknown",
                format!("The default output validator does not take {args}, so it is left out"),
            )
            .with("args", args),
        );
    }
}

fn read_tests(input: &PackageAnalyzeInput, plan: &mut PackagePlan) {
    let in_test_data = |p: &str| p.starts_with("data/sample/") || p.starts_with("data/secret/");
    let mut inputs: Vec<&str> = input
        .files
        .iter()
        .map(|f| f.path.as_str())
        .filter(|p| p.ends_with(".in") && in_test_data(p) && !p.contains(".files/"))
        .collect();
    inputs.sort_by(|a, b| {
        b.starts_with("data/sample/")
            .cmp(&a.starts_with("data/sample/"))
            .then_with(|| natural_cmp(a, b))
    });

    // A test can give a solution files and arguments beside its standard
    // input, which nothing here passes on.
    let mut with_inputs: BTreeSet<String> = input
        .files
        .iter()
        .map(|f| f.path.as_str())
        .filter(|p| in_test_data(p))
        .filter_map(|p| {
            p.split_once(".files/")
                .map(|(stem, _)| stem)
                .or_else(|| p.strip_suffix(".args"))
                .map(str::to_string)
        })
        .collect();
    for (path, text) in &input.texts {
        // The key alone tells the few files worth parsing for it.
        if path.ends_with(".yaml")
            && in_test_data(path)
            && text.lines().any(|l| l.starts_with("args:"))
            && let Ok(value) = serde_yaml::from_str::<Value>(text)
            && !words(value.get("args")).is_empty()
        {
            with_inputs.insert(path.trim_end_matches(".yaml").to_string());
        }
    }
    if let Some(first) = with_inputs.first() {
        plan.notes.push(
            error(
                "testInputsUnsupported",
                format!("{} tests or test groups give solutions files or command line arguments, {first} first; here a test is its standard input alone", with_inputs.len()),
            )
            .with("path", first)
            .with("count", with_inputs.len()),
        );
    }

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
    if missing_answers > 0 {
        plan.notes.push(
            error(
                "ansFilesMissing",
                format!("{missing_answers} tests have no .ans file beside their .in file"),
            )
            .with("count", missing_answers),
        );
    }
}

/// How a group of tests scores, its points as the package states them.
enum Scoring {
    /// Each passed test adds its share.
    Sum(f64),
    /// All the points when every test passes.
    All(f64),
}

/// The name of the subtask the samples make when groups wait for them.
const SAMPLE_SUBTASK: &str = "sample";
/// The name of the subtask all secret tests make when they score as one.
const SECRET_SUBTASK: &str = "secret";

fn read_scoring(
    input: &PackageAnalyzeInput,
    settings: &Settings,
    legacy: bool,
    plan: &mut PackagePlan,
) {
    // The files a package holds say how it scores: a draft of the new format
    // may still name them as legacy does.
    let named = |name: &str| input.texts.keys().any(|path| basename(path) == name);
    let modern = named("test_group.yaml") || (!legacy && !named("testdata.yaml"));
    if let Some(nested) = settings.inside(SECRET).find(|dir| dir.contains('/')) {
        plan.notes.push(
            error(
                "nestedGroups",
                format!("The test group {nested} sits inside another; subtasks here hold tests, not subtasks"),
            )
            .with("group", nested),
        );
    }
    let mut groups: Vec<String> = plan
        .tests
        .iter()
        .filter_map(|t| t.group.clone())
        .filter(|g| !modern || settings.of(&join(SECRET, g)).is_some())
        .collect();
    groups.dedup();

    let mut subtasks: Vec<(String, Vec<usize>, Scoring, Vec<String>)> = Vec::new();
    let secret: Vec<usize> = (0..plan.tests.len())
        .filter(|i| !plan.tests[*i].sample)
        .collect();
    let whole = if modern {
        new_scoring(settings, &groups, plan)
    } else {
        legacy_scoring(input, settings, &groups, plan)
    };
    match whole {
        Whole::Spread => return spread_scores(&mut plan.tests),
        Whole::Flat(total) => {
            let share = total / secret.len().max(1) as f64;
            let mut rounding = Rounding::default();
            rounding.award(plan, &secret, &vec![share; secret.len()]);
            return rounding.note(plan, false);
        }
        Whole::One(scoring, depends_on) => {
            subtasks.push((SECRET_SUBTASK.into(), secret, scoring, depends_on));
        }
        Whole::Groups(scored) => {
            for (name, scoring, depends_on) in scored {
                let members = secret
                    .iter()
                    .copied()
                    .filter(|i| plan.tests[*i].group.as_deref() == Some(&name))
                    .collect();
                subtasks.push((name, members, scoring, depends_on));
            }
            if plan
                .tests
                .iter()
                .any(|t| !t.sample && !t.group.as_ref().is_some_and(|g| groups.contains(g)))
            {
                plan.notes.push(warning(
                    "ungroupedTests",
                    "Some secret tests sit outside every test group; they are judged but score nothing",
                ));
            }
        }
    }

    let labels = |plan: &PackagePlan, members: &[usize]| -> Vec<String> {
        members
            .iter()
            .map(|i| plan.tests[*i].label.clone())
            .collect()
    };
    let samples: Vec<usize> = (0..plan.tests.len())
        .filter(|i| plan.tests[*i].sample)
        .collect();
    let mut written = Vec::new();
    if subtasks
        .iter()
        .any(|(_, _, _, deps)| deps.iter().any(|d| d == SAMPLE_SUBTASK))
    {
        written.push(Subtask {
            name: SAMPLE_SUBTASK.into(),
            method: stack::ALL_OR_NOTHING,
            max_score: 0.0,
            labels: labels(plan, &samples),
            depends_on: Vec::new(),
        });
    }
    let mut rounding = Rounding::default();
    for (name, members, scoring, depends_on) in subtasks {
        let (method, max_score) = match scoring {
            Scoring::Sum(total) if total > 0.0 => {
                let share = total / members.len().max(1) as f64;
                rounding.award(plan, &members, &vec![share; members.len()]);
                (stack::SUM, total)
            }
            Scoring::Sum(total) | Scoring::All(total) => (stack::ALL_OR_NOTHING, total),
        };
        written.push(Subtask {
            name,
            method,
            max_score,
            labels: labels(plan, &members),
            depends_on,
        });
    }
    rounding.note(plan, true);
    apply_subtasks(plan, &written);
}

/// How the secret tests of a scoring problem score.
enum Whole {
    /// The package says nothing: the tests share 100 points.
    Spread,
    /// The tests share this many points, each on its own.
    Flat(f64),
    /// All of them as one subtask, after the ones named.
    One(Scoring, Vec<String>),
    /// Each group as a subtask, after the ones named.
    Groups(Vec<(String, Scoring, Vec<String>)>),
}

/// The scoring of a 2025-09 package, from its `test_group.yaml` files: how
/// each folder adds up its tests' scores (`score_aggregation`) to at most
/// its `max_score`, and which it waits for (`require_pass`).
fn new_scoring(settings: &Settings, groups: &[String], plan: &mut PackagePlan) -> Whole {
    let file = |dir: &str| join(dir, "test_group.yaml");
    if settings
        .0
        .values()
        .any(|v| v.get("static_validation_score").is_some())
    {
        plan.notes.push(error(
            "staticValidator",
            "The package scores or refuses solutions by their source with a static validator, which nothing here runs",
        ));
    }
    let get = |dir: &str, key: &str| settings.of(dir).and_then(|v| v.get(key));
    // The points of `dir`, noting ones nothing here can give.
    let max_score = |dir: &str, default: Option<f64>, plan: &mut PackagePlan| -> f64 {
        let stated = get(dir, "max_score");
        let scored_by_validator = matches!(
            get(dir, "score_mode").and_then(Value::as_str),
            Some("absolute" | "relative")
        ) || stated.and_then(Value::as_str) == Some("unbounded");
        if scored_by_validator {
            plan.notes.push(
                error(
                    "scoreModeUnsupported",
                    format!("{} lets an output validator set the score of each test, which no checker here does", file(dir)),
                )
                .with("file", file(dir)),
            );
            return 0.0;
        }
        match (stated, default) {
            (None, Some(default)) => default,
            (stated, _) => number(stated)
                .filter(|m| *m >= 0.0 && m.is_finite())
                .unwrap_or_else(|| {
                    plan.notes.push(
                        error(
                            "noMaxScore",
                            format!("{} gives no max_score, a whole number of points", file(dir)),
                        )
                        .with("file", file(dir)),
                    );
                    0.0
                }),
        }
    };
    let aggregation = |dir: &str, default: &str, plan: &mut PackagePlan| -> String {
        let stated = get(dir, "score_aggregation")
            .and_then(Value::as_str)
            .unwrap_or(default)
            .to_string();
        if !["sum", "min", "pass-fail"].contains(&stated.as_str()) {
            aggregation_unsupported(plan, &file(dir), &stated);
        }
        stated
    };
    let requires = |dir: &str| -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for name in words(get(dir, "require_pass")) {
            let name = name.strip_prefix("secret/").unwrap_or(&name).to_string();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    };

    let secret_max = if groups.is_empty()
        || get(SECRET, "max_score").and_then(Value::as_str) != Some("unbounded")
    {
        max_score(SECRET, Some(100.0), plan)
    } else {
        0.0
    };
    let secret_requires = requires(SECRET);
    let secret_aggregation = aggregation(SECRET, "sum", plan);
    if secret_aggregation == "pass-fail" {
        let mut requires_all = secret_requires;
        // Every group must pass, so only the samples are left to wait for.
        requires_all.extend(groups.iter().flat_map(|g| requires(&join(SECRET, g))));
        requires_all.retain(|name| name == SAMPLE_SUBTASK);
        requires_all.dedup();
        return Whole::One(Scoring::All(secret_max), requires_all);
    }
    if groups.is_empty() {
        // Without a validator that scores, the lowest of the tests' scores is
        // all of the points or none.
        return if secret_aggregation == "min" {
            Whole::One(Scoring::All(secret_max), secret_requires)
        } else if secret_requires.is_empty() {
            Whole::Flat(secret_max)
        } else {
            Whole::One(Scoring::Sum(secret_max), secret_requires)
        };
    }
    if secret_aggregation == "min" {
        aggregation_unsupported(plan, &file(SECRET), "min");
    }
    Whole::Groups(
        groups
            .iter()
            .map(|name| {
                let dir = join(SECRET, name);
                let points = max_score(&dir, None, plan);
                let scoring = match aggregation(&dir, "pass-fail", plan).as_str() {
                    "sum" => Scoring::Sum(points),
                    _ => Scoring::All(points),
                };
                let mut depends_on = secret_requires.clone();
                for required in requires(&dir) {
                    if !depends_on.contains(&required) {
                        depends_on.push(required);
                    }
                }
                (name.clone(), scoring, depends_on)
            })
            .collect(),
    )
}

fn aggregation_unsupported(plan: &mut PackagePlan, file: &str, aggregation: &str) {
    plan.notes.push(
        error(
            "aggregationUnsupported",
            format!("{file} adds up scores by {aggregation}, which subtasks here do not do"),
        )
        .with("file", file)
        .with("aggregation", aggregation),
    );
}

/// What the default grader does with a folder's results, from its flags.
#[derive(Default)]
struct Grader {
    min: bool,
    /// The folder is accepted, and so scores, with tests that failed.
    partial: bool,
    unsupported: Vec<String>,
}

impl Grader {
    /// The grader's flags in `dir`: of conflicting modes the last one holds.
    fn of(settings: &Settings, dir: &str) -> Self {
        let mut grader = Self::default();
        let mut score_mode = String::from("sum");
        let (mut always, mut any) = (false, false);
        let mut flags = words(settings.nearest(dir, "grader_flags"));
        flags.extend(words(settings.nearest(dir, "aggregation")));
        for flag in flags {
            match flag.as_str() {
                "sum" | "min" | "max" | "avg" => score_mode = flag,
                "always_accept" => always = true,
                "worst_error" | "first_error" => always = false,
                "accept_if_any_accepted" => any = true,
                "ignore_sample" => {}
                _ => grader.unsupported.push(flag),
            }
        }
        if score_mode == "max" || score_mode == "avg" {
            grader.unsupported.push(score_mode.clone());
        }
        grader.min = score_mode == "min";
        grader.partial = always || any;
        grader
    }

    fn note(&self, dir: &str, plan: &mut PackagePlan) {
        if self.unsupported.is_empty() {
            return;
        }
        let flags = self.unsupported.join(", ");
        plan.notes.push(
            error(
                "graderFlags",
                format!("The grader flags {flags} of {dir} have no counterpart in subtasks here"),
            )
            .with("flags", flags)
            .with("folder", dir),
        );
    }
}

/// The scoring of a legacy package, from its `testdata.yaml` files. A folder
/// scores only when it is accepted, which takes every test unless its flags
/// say otherwise; a passed test is worth its `accept_score`.
fn legacy_scoring(
    input: &PackageAnalyzeInput,
    settings: &Settings,
    groups: &[String],
    plan: &mut PackagePlan,
) -> Whole {
    let custom = settings
        .0
        .values()
        .any(|v| v.get("grading").and_then(Value::as_str) == Some("custom"));
    if custom || has_directory(input, "graders") {
        plan.notes.push(error(
            "customGrader",
            "The package adds up scores with a grader program of its own, which nothing here runs",
        ));
    }
    let score_of = |dir: &str, tests: usize, plan: &mut PackagePlan| -> Scoring {
        let grader = Grader::of(settings, dir);
        grader.note(dir, plan);
        if grader.partial
            && number(settings.nearest(dir, "reject_score")).is_some_and(|score| score != 0.0)
        {
            plan.notes.push(
                error(
                    "graderFlags",
                    format!("The reject_score of {dir} has no counterpart in subtasks here"),
                )
                .with("flags", "reject_score")
                .with("folder", dir),
            );
        }
        let accept = number(settings.nearest(dir, "accept_score"))
            .or_else(|| {
                let range = words(settings.nearest(dir, "range"));
                range
                    .get(1)?
                    .parse()
                    .ok()
                    .filter(|m: &f64| m.is_finite() && grader.min)
            })
            .unwrap_or(1.0)
            .max(0.0);
        match (grader.min, grader.partial) {
            (true, _) => Scoring::All(accept),
            (false, true) => Scoring::Sum(accept * tests as f64),
            (false, false) => Scoring::All(accept * tests as f64),
        }
    };

    if groups.is_empty() {
        let tests = plan.tests.iter().filter(|t| !t.sample).count();
        let stated = ["accept_score", "range", "grader_flags"]
            .iter()
            .any(|key| settings.nearest(SECRET, key).is_some());
        if !stated {
            return Whole::Spread;
        }
        return match score_of(SECRET, tests, plan) {
            Scoring::Sum(total) => Whole::Flat(total),
            scoring => Whole::One(scoring, Vec::new()),
        };
    }

    let whole = Grader::of(settings, SECRET);
    whole.note(SECRET, plan);
    if whole.min {
        aggregation_unsupported(plan, &join(SECRET, "testdata.yaml"), "min");
    } else if !whole.partial && groups.len() > 1 {
        plan.notes.push(warning(
            "allGroupsRequired",
            "On Kattis a solution scores only when it passes every test group; here each subtask scores on its own",
        ));
    }
    Whole::Groups(
        groups
            .iter()
            .map(|name| {
                let tests = plan
                    .tests
                    .iter()
                    .filter(|t| t.group.as_deref() == Some(name))
                    .count();
                let scoring = score_of(&join(SECRET, name), tests, plan);
                (name.clone(), scoring, Vec::new())
            })
            .collect(),
    )
}

/// The languages submissions here may be in; the format's language table has
/// the same codes for them.
const LANGUAGES: [&str; 9] = [
    "c",
    "cpp",
    "go",
    "java",
    "javascript",
    "kotlin",
    "pascal",
    "python3",
    "rust",
];

/// The files of `include/<language>/`, copied beside every submission in that
/// language, and of `include/default/`, copied beside every submission: a
/// language's own file takes the place of a default one. A file named `main`
/// is where every submission starts.
fn read_included(input: &PackageAnalyzeInput, plan: &mut PackagePlan) {
    let mut left_out = BTreeSet::new();
    let mut files: BTreeMap<(&str, &str), &str> = BTreeMap::new();
    for (path, inside) in under(input, "include") {
        let Some((language, name)) = inside.split_once('/') else {
            left_out.insert(path.to_string());
            continue;
        };
        if language == "default" {
            for language in LANGUAGES {
                files.entry((language, name)).or_insert(path);
            }
        } else if LANGUAGES.contains(&language) {
            files.insert((language, name), path);
        } else {
            left_out.insert(format!("include/{language}"));
        }
    }
    let mut entry_points = serde_json::Map::new();
    for ((language, name), path) in files {
        plan.additional_files.push(PackageAdditionalFile {
            path: path.to_string(),
            language: language.to_string(),
            filename: name.to_string(),
        });
        // A C or C++ program starts in `main` wherever it is.
        let driver = name.to_ascii_lowercase().starts_with("main.")
            && !name.contains('/')
            && !path.starts_with("include/default/")
            && !["c", "cpp"].contains(&language);
        if driver {
            entry_points.insert(
                language.to_string(),
                serde_json::json!({ "entry_point": name }),
            );
        }
    }
    if !entry_points.is_empty() {
        plan.configs.push(PackageConfig {
            plugin: stack::LANGUAGES_PLUGIN.into(),
            namespace: stack::ENTRY_POINTS_NAMESPACE.into(),
            config: serde_json::Value::Object(entry_points),
        });
    }
    for path in left_out {
        plan.notes.push(
            warning(
                "includedLeftOut",
                format!("{path} is for a language no submission here is in, so it is left out"),
            )
            .with("path", path),
        );
    }
}

/// The files of `attachments/`, linked at the end of each statement, which
/// is where contestants find a problem's attachments. Its folders hold code
/// templates, which nothing here offers.
fn read_attachments(input: &PackageAnalyzeInput, plan: &mut PackagePlan) {
    let mut links = Vec::new();
    let mut folders = BTreeSet::new();
    for (path, inside) in under(input, "attachments") {
        if let Some((folder, _)) = inside.split_once('/') {
            folders.insert(format!("attachments/{folder}"));
            continue;
        }
        let filename = attach(plan, path, "attachment");
        links.push(format!("- [{filename}]({PACKAGE_LINK_SCHEME}{path})"));
    }
    for folder in folders {
        plan.notes.push(
            warning(
                "attachmentFolder",
                format!("The folder {folder} is left out; only the files directly in attachments/ become attachments"),
            )
            .with("path", folder),
        );
    }
    if links.is_empty() {
        return;
    }
    let links = links.join("\n");
    for statement in &mut plan.statements {
        let heading = headings(&statement.language).attachments;
        statement.content = format!(
            "{}\n\n## {heading}\n\n{links}",
            statement.content.trim_end()
        )
        .trim_start()
        .to_string();
    }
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
                        plan.notes.push(image_missing(&image));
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
                {"name": "group2", "scoring_method": "all_or_nothing", "max_score": 14.0, "test_cases": ["group2/a", "group2/b"]}
            ])
        );
        crate::common::tests::assert_subtask_points(&plan);
    }

    fn key_levels(plan: &PackagePlan) -> Vec<(&str, PackageNoteLevel)> {
        plan.notes
            .iter()
            .map(|n| {
                let key = n.key.strip_prefix("problem-importers.note.").unwrap();
                (key, n.level)
            })
            .collect()
    }

    fn errors(plan: &PackagePlan) -> Vec<&str> {
        key_levels(plan)
            .into_iter()
            .filter(|(_, level)| *level == PackageNoteLevel::Error)
            .map(|(key, _)| key)
            .collect()
    }

    const SCORING: &str = "problem_format_version: 2025-09\nname: S\ntype: scoring\nlimits:\n  time_limit: 1\n  memory: 256\n";

    /// A scoring package with a sample, and `count` tests in each of
    /// `groups` (`""`: directly in `data/secret`).
    fn scoring_package(
        yaml: &'static str,
        groups: &[(&str, usize)],
        extra: &[(&'static str, &'static str)],
    ) -> PackagePlan {
        let mut files = vec![
            ("problem.yaml", yaml),
            ("data/sample/1.in", ""),
            ("data/sample/1.ans", ""),
            ("statement/problem.en.md", "Text."),
        ];
        for (group, count) in groups {
            let folder = if group.is_empty() {
                SECRET.to_string()
            } else {
                join(SECRET, group)
            };
            for i in 0..*count {
                let stem = join(&folder, &i.to_string());
                files.push((leak(format!("{stem}.in")), ""));
                files.push((leak(format!("{stem}.ans")), ""));
            }
        }
        files.extend_from_slice(extra);
        analyze(&input(&files))
    }

    fn subtasks(plan: &PackagePlan) -> serde_json::Value {
        plan.configs
            .iter()
            .find(|c| c.namespace == stack::SUBTASKS_NAMESPACE)
            .map(|c| c.config["subtasks"].clone())
            .unwrap_or_default()
    }

    #[test]
    fn test_group_yaml_sets_scores_dependencies_and_the_checker() {
        let plan = scoring_package(
            SCORING,
            &[("group1", 2), ("group2", 3), ("group3", 1)],
            &[
                (
                    "data/secret/test_group.yaml",
                    "output_validator_args: [float_tolerance, 1e-4]\n",
                ),
                (
                    "data/secret/group1/test_group.yaml",
                    "max_score: 30\nrequire_pass: sample\n",
                ),
                (
                    "data/secret/group2/test_group.yaml",
                    "max_score: 40\nscore_aggregation: sum\nrequire_pass: [secret/group1]\n",
                ),
                (
                    "data/secret/group3/test_group.yaml",
                    "max_score: 30\nscore_aggregation: min\n",
                ),
            ],
        );
        assert_eq!(errors(&plan), [""; 0], "{:?}", plan.notes);
        assert_eq!(
            subtasks(&plan),
            serde_json::json!([
                {"name": "sample", "scoring_method": "all_or_nothing", "max_score": 0.0, "test_cases": ["sample/1"]},
                {"name": "group1", "scoring_method": "all_or_nothing", "max_score": 30.0, "test_cases": ["group1/0", "group1/1"], "depends_on": ["sample"]},
                {"name": "group2", "scoring_method": "sum", "max_score": 40.0, "test_cases": ["group2/0", "group2/1", "group2/2"], "depends_on": ["group1"]},
                {"name": "group3", "scoring_method": "all_or_nothing", "max_score": 30.0, "test_cases": ["group3/0"]}
            ])
        );
        crate::common::tests::assert_subtask_points(&plan);
        assert_eq!(plan.checker_format.as_deref(), Some("tokens-float"));
        assert!(
            key_levels(&plan).contains(&("sampleArgsDiffer", PackageNoteLevel::Warning)),
            "{:?}",
            plan.notes
        );
    }

    #[test]
    fn secret_tests_in_no_group_share_its_max_score() {
        let plan = scoring_package(
            SCORING,
            &[("", 3)],
            &[("data/secret/test_group.yaml", "max_score: 50\n")],
        );
        let scores: Vec<i32> = plan.tests.iter().map(|t| t.score).collect();
        assert_eq!(scores, [0, 17, 17, 16]);
        assert!(subtasks(&plan).is_null());

        let plan = scoring_package(
            SCORING,
            &[("", 3)],
            &[(
                "data/secret/test_group.yaml",
                "score_aggregation: pass-fail\n",
            )],
        );
        assert_eq!(
            subtasks(&plan),
            serde_json::json!([
                {"name": "secret", "scoring_method": "all_or_nothing", "max_score": 100.0, "test_cases": ["0", "1", "2"]}
            ])
        );
    }

    #[test]
    fn what_test_group_yaml_says_and_nothing_here_does_is_an_error() {
        for (settings, key) in [
            (
                "max_score: 10\nscore_mode: relative\nscore_aggregation: sum\n",
                "scoreModeUnsupported",
            ),
            (
                "max_score: unbounded\nscore_aggregation: min\n",
                "scoreModeUnsupported",
            ),
            ("score_aggregation: sum\n", "noMaxScore"),
            (
                "max_score: 10\nscore_aggregation: avg\n",
                "aggregationUnsupported",
            ),
            (
                "max_score: 10\nstatic_validation_score: pass-fail\n",
                "staticValidator",
            ),
            ("max_score: 10\nargs: [--fast]\n", "testInputsUnsupported"),
        ] {
            let plan = scoring_package(
                SCORING,
                &[("g", 1)],
                &[("data/secret/g/test_group.yaml", settings)],
            );
            assert_eq!(errors(&plan), [key], "{settings}");
        }
        let plan = scoring_package(
            SCORING,
            &[("a", 1), ("b", 1)],
            &[
                ("data/secret/test_group.yaml", "score_aggregation: min\n"),
                ("data/secret/a/test_group.yaml", "max_score: 10\n"),
                (
                    "data/secret/b/test_group.yaml",
                    "max_score: 10\noutput_validator_args: [case_sensitive]\n",
                ),
            ],
        );
        assert_eq!(
            errors(&plan),
            ["validatorArgsDiffer", "aggregationUnsupported"]
        );
    }

    #[test]
    fn legacy_grader_flags_decide_whether_failed_tests_cost_the_group() {
        const LEGACY: &str = "name: S\ntype: scoring\nlimits:\n  time_limit: 1\n  memory: 256\n";
        let plan = scoring_package(
            LEGACY,
            &[("a", 2), ("b", 2)],
            &[
                (
                    "data/testdata.yaml",
                    "range: 0 100\ngrader_flags: ignore_sample\n",
                ),
                (
                    "data/secret/testdata.yaml",
                    "grader_flags: accept_if_any_accepted\n",
                ),
                (
                    "data/secret/a/testdata.yaml",
                    "grader_flags: min\naccept_score: 40\n",
                ),
                (
                    "data/secret/b/testdata.yaml",
                    "grader_flags: always_accept sum\naccept_score: 30\n",
                ),
            ],
        );
        assert_eq!(errors(&plan), [""; 0], "{:?}", plan.notes);
        assert!(
            !key_levels(&plan)
                .iter()
                .any(|(k, _)| *k == "allGroupsRequired")
        );
        assert_eq!(
            subtasks(&plan),
            serde_json::json!([
                {"name": "a", "scoring_method": "all_or_nothing", "max_score": 40.0, "test_cases": ["a/0", "a/1"]},
                {"name": "b", "scoring_method": "sum", "max_score": 60.0, "test_cases": ["b/0", "b/1"]}
            ])
        );
        for flags in ["max", "avg", "median", "sum max"] {
            let plan = scoring_package(
                LEGACY,
                &[("a", 1)],
                &[(
                    "data/secret/a/testdata.yaml",
                    leak(format!("grader_flags: {flags}\n")),
                )],
            );
            assert_eq!(errors(&plan), ["graderFlags"], "{flags}");
        }
    }

    #[test]
    fn included_files_are_compiled_and_attachments_linked() {
        let mut files = package("name: A\n");
        files.extend([
            ("include/default/data.h", ""),
            ("include/cpp/data.h", ""),
            ("include/cpp/lib/x.h", ""),
            ("include/python3/main.py", ""),
            ("include/cobol/x.cob", ""),
            ("attachments/tool.py", ""),
            ("attachments/templates/cpp/t.cpp", ""),
        ]);
        let plan = analyze(&input(&files));
        let of = |language: &str| -> Vec<(&str, &str)> {
            plan.additional_files
                .iter()
                .filter(|f| f.language == language)
                .map(|f| (f.filename.as_str(), f.path.as_str()))
                .collect()
        };
        assert_eq!(
            of("cpp"),
            [
                ("data.h", "include/cpp/data.h"),
                ("lib/x.h", "include/cpp/lib/x.h")
            ]
        );
        assert_eq!(of("java"), [("data.h", "include/default/data.h")]);
        let entry = plan
            .configs
            .iter()
            .find(|c| c.namespace == "entry-points")
            .unwrap();
        assert_eq!(
            entry.config,
            serde_json::json!({"python3": {"entry_point": "main.py"}})
        );
        assert!(plan.attachments.iter().any(|a| a.filename == "tool.py"));
        assert!(
            plan.statements[1]
                .content
                .ends_with("## 附件\n\n- [tool.py](package:attachments/tool.py)"),
            "{}",
            plan.statements[1].content
        );
        let keys = key_levels(&plan);
        for key in ["includedLeftOut", "attachmentFolder"] {
            assert!(keys.contains(&(key, PackageNoteLevel::Warning)), "{keys:?}");
        }
    }

    #[test]
    fn problem_types_and_test_inputs_nothing_here_runs_are_errors() {
        for kind in ["submit-answer", "file-output"] {
            let yaml = leak(format!("name: A\ntype: {kind}\n"));
            assert_eq!(
                errors(&analyze(&input(&package(yaml)))),
                ["typeUnsupported"]
            );
        }
        for (path, text) in [
            ("data/secret/2.files/map.in", "x"),
            ("data/secret/2.args", "--x"),
            ("data/secret/2.yaml", "args: ['--x']\n"),
        ] {
            let mut files = package("name: A\n");
            files.push((path, text));
            let plan = analyze(&input(&files));
            assert_eq!(errors(&plan), ["testInputsUnsupported"], "{path}");
            assert_eq!(plan.tests.len(), 3, "{path}");
        }
    }

    #[test]
    fn an_unstated_memory_limit_is_the_format_s_and_an_unknown_version_is_noted() {
        let plan = analyze(&input(&package("name: A\n")));
        assert_eq!(plan.memory_limit_kb, Some(2_097_152));
        assert!(key_levels(&plan).contains(&("noMemoryLimit", PackageNoteLevel::Warning)));
        let known = analyze(&input(&package(
            "problem_format_version: 2025-09\nname: A\n",
        )));
        let unknown = analyze(&input(&package(
            "problem_format_version: 2031-01\nname: A\n",
        )));
        let noted = |plan: &PackagePlan| {
            key_levels(plan).contains(&("unknownFormatVersion", PackageNoteLevel::Warning))
        };
        assert!(!noted(&known) && noted(&unknown));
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
