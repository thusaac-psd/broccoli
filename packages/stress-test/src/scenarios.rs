//! The workload a run judges: a scenario, read from data.
//!
//! A scenario is a directory holding a `scenario.toml` and the files it names
//! (see `scenarios/ab/scenario.toml` for a small one and
//! the stress test's README for the format). It declares, all as data:
//!
//! - `[[problem]]`: a problem's fields, its test cases (inline or a directory
//!   of `<name>.in` / `<name>.ans` pairs), files to upload as config blobs,
//!   its plugin config by namespace, and `[[problem.solution]]` entries, each
//!   a submission with the verdict it must get and its weight in the mix;
//!   or `from = "<dir>"`, the problem `<dir>/problem.toml` declares in the
//!   same shape, its paths relative to `<dir>`;
//! - `[[contest]]`: a contest's type, its problems, its contestants and its
//!   plugin config, for the `workload` command;
//! - `[arrivals]`: when submissions arrive over a modeled contest, as
//!   piecewise rates, for the `workload` command.
//!
//! The default profiles judge every solution once (correctness) and then
//! submit them in proportion to their weights (load). `--scenario <dir>`
//! runs a scenario from disk; without it a run judges the built-in A+B
//! scenario, embedded in the binary.
//!
//! The code never names a contest type, problem type, language, checker
//! format or plugin: every one comes from the scenario, the run's flags or
//! the server's registries (see `crate::bootstrap`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Deserialize;

use crate::dto::{CreateSubmissionRequest, SubmissionFileDto, SubmissionStatus, Verdict};

/// One test case of a problem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TestCase {
    /// Its label: the file stem of a test from a directory, else its
    /// position from 1. A config refers to test cases by label.
    pub label: &'static str,
    pub input: &'static str,
    pub expected_output: &'static str,
}

/// A file a problem uploads as a config blob, before its config is written.
#[derive(Debug, Clone, Copy)]
pub struct Upload {
    /// The name config values refer to it by (`{{upload.<name>}}`).
    pub name: &'static str,
    /// The file name it is uploaded under.
    pub filename: &'static str,
    pub content: &'static [u8],
}

/// A plugin config the run writes, as an administrator would.
#[derive(Debug, Clone)]
pub struct ConfigSpec {
    pub plugin: &'static str,
    pub namespace: &'static str,
    /// For a contest's config: the problem it applies to within the contest
    /// (the contest-problem scope), or none for the contest scope.
    pub problem: Option<&'static str>,
    /// The config, with every `"{{upload.<name>}}"` string standing for the
    /// uploaded blob's reference (`{"filename", "hash"}`) and every
    /// `"{{upload.<name>.hash}}"` for its hash alone.
    pub value: serde_json::Value,
}

/// A problem and what it needs before a submission to it is judged.
#[derive(Debug, Clone)]
pub struct ProblemSpec {
    pub id: &'static str,
    pub title: &'static str,
    pub problem_type: Option<&'static str>,
    pub checker_format: &'static str,
    pub time_limit_ms: i32,
    pub memory_limit_kb: i32,
    pub tests: &'static [TestCase],
    pub uploads: &'static [Upload],
    pub configs: &'static [ConfigSpec],
    /// Files a submission in a language is judged with (`additional-files`).
    pub additional_files: &'static [AdditionalFile],
    /// The files a submission in each language must consist of, if the
    /// problem fixes them.
    pub submission_format: &'static [(&'static str, &'static [&'static str])],
}

/// A file every submission in `language` is judged with.
#[derive(Debug, Clone, Copy)]
pub struct AdditionalFile {
    pub language: &'static str,
    pub name: &'static str,
    pub content: &'static [u8],
}

/// The program the pass-through phase submits to a problem it did not
/// create: it prints the problem's sample answer.
#[derive(Debug, Clone, Copy)]
pub struct Echo {
    pub language: &'static str,
    /// The file name it is submitted under.
    pub filename: &'static str,
    /// Its source, with `{{output_hex}}` standing for the answer's bytes in
    /// hexadecimal.
    pub template: &'static str,
    /// The checker formats a printed answer passes.
    pub checker_formats: &'static [&'static str],
}

impl Echo {
    /// The program printing `output`.
    pub fn source(&self, output: &str) -> String {
        let hex: String = output.bytes().map(|b| format!("{b:02x}")).collect();
        self.template.replace("{{output_hex}}", &hex)
    }

    /// Whether a printed answer passes checker format `format`.
    pub fn passes(&self, format: &str) -> bool {
        self.checker_formats.contains(&format)
    }
}

/// One case: a solution to a problem, with the verdict it must get.
///
/// A scenario is loaded once per run and lives for the whole process, so its
/// text is `'static`.
#[derive(Debug, Clone)]
pub struct Scenario {
    pub id: &'static str,
    pub problem: &'static ProblemSpec,
    pub language: &'static str,
    /// The submitted files: each name and its content.
    pub files: &'static [(&'static str, &'static str)],
    pub expected_status: SubmissionStatus,
    pub expected_verdict: Option<Verdict>,
    /// The case's share of the mix; `0` keeps it out.
    pub load_weight: u32,
}

impl Scenario {
    pub fn time_limit_ms(&self) -> i32 {
        self.problem.time_limit_ms
    }

    pub fn memory_limit_kb(&self) -> i32 {
        self.problem.memory_limit_kb
    }

    pub fn checker_format(&self) -> &'static str {
        self.problem.checker_format
    }

    pub fn tests(&self) -> &'static [TestCase] {
        self.problem.tests
    }

    /// The submission of this solution under `contest_type`.
    pub fn submission_request(&self, contest_type: &str) -> CreateSubmissionRequest {
        CreateSubmissionRequest {
            files: self
                .files
                .iter()
                .map(|(filename, content)| SubmissionFileDto {
                    filename: (*filename).to_string(),
                    content: (*content).to_string(),
                })
                .collect(),
            language: self.language.to_string(),
            contest_type: Some(contest_type.to_string()),
        }
    }

    /// Whether a submission of this solution that ended as `status` with
    /// `verdict` got what the scenario expects. A system error never does.
    pub fn passes(&self, status: SubmissionStatus, verdict: Option<&Verdict>) -> bool {
        if status == SubmissionStatus::SystemError || status != self.expected_status {
            return false;
        }
        status != SubmissionStatus::Judged || verdict == self.expected_verdict.as_ref()
    }
}

/// A contest the `workload` command creates and fills.
#[derive(Debug, Clone)]
pub struct ContestSpec {
    pub id: &'static str,
    pub title: &'static str,
    pub contest_type: Option<&'static str>,
    /// The problem ids it holds, in label order.
    pub problems: &'static [&'static str],
    /// How many contestants it enrolls.
    pub contestants: u32,
    /// Its share of the arriving submissions.
    pub weight: u32,
    pub configs: &'static [ConfigSpec],
}

/// One stretch of the modeled contest: from the previous phase's end to
/// `until_s`, submissions arrive at `rate` per modeled second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Phase {
    pub until_s: f64,
    pub rate: f64,
}

/// When submissions arrive over the modeled contest.
#[derive(Debug, Clone)]
pub struct Arrivals {
    pub phases: &'static [Phase],
}

impl Arrivals {
    /// The modeled contest's length, in seconds.
    pub fn duration_s(&self) -> f64 {
        self.phases.last().map_or(0.0, |phase| phase.until_s)
    }

    /// How many submissions arrive over the whole modeled contest.
    pub fn total(&self) -> u64 {
        let mut from = 0.0;
        let mut total = 0.0;
        for phase in self.phases {
            total += (phase.until_s - from) * phase.rate;
            from = phase.until_s;
        }
        total.round() as u64
    }

    /// The modeled instant, in seconds from the start, at which the
    /// `index`-th of [`Self::total`] submissions arrives: arrivals are spread
    /// evenly within each phase, so a burst is a phase with a higher rate.
    pub fn at(&self, index: u64) -> f64 {
        let mut from = 0.0;
        let mut before = 0.0;
        let target = index as f64 + 0.5;
        for phase in self.phases {
            let here = (phase.until_s - from) * phase.rate;
            if target <= before + here && phase.rate > 0.0 {
                return from + (target - before) / phase.rate;
            }
            before += here;
            from = phase.until_s;
        }
        from
    }
}

/// The questions and announcements each contest of the `workload` command
/// holds before its submissions arrive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clarifications {
    /// Questions per contest, each from a different contestant, so at most
    /// one per enrolled contestant.
    pub questions: u32,
    /// The share of the questions answered for every contestant.
    pub answered_publicly: f64,
    /// The share answered to the asker alone; the rest stay unanswered.
    pub answered_privately: f64,
    /// Announcements per contest.
    pub announcements: u32,
}

/// What a contest page reads again and again while it is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageRead {
    /// The contest itself (`GET /api/v1/contests/{id}`).
    Contest,
    /// The contest's clarifications.
    Clarifications,
    /// The contest's scoreboard, at the route `[scoreboards]` gives its
    /// contest type.
    Scoreboard,
}

/// One read a page repeats, at its pace.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PagePoll {
    pub read: PageRead,
    /// The wait between two reads.
    pub every: std::time::Duration,
    /// Each open page draws its pace once, within this share of `every`
    /// either way, as the web app spreads its seats.
    pub spread: f64,
}

/// A contest page a contestant keeps open, and what it polls.
#[derive(Debug, Clone, PartialEq)]
pub struct PageSpec {
    pub id: &'static str,
    /// Its share of the contestants.
    pub weight: u32,
    pub polls: &'static [PagePoll],
}

/// A loaded scenario.
#[derive(Debug, Clone, Copy)]
pub struct ScenarioSet {
    pub contest_type: Option<&'static str>,
    pub problem_type: Option<&'static str>,
    pub problems: &'static [ProblemSpec],
    /// Every solution of every problem, each a case.
    pub cases: &'static [Scenario],
    pub contests: &'static [ContestSpec],
    pub arrivals: Option<&'static Arrivals>,
    /// The seed of the scenario's mix, unless the run names another.
    pub seed: Option<u64>,
    /// Each contest type's scoreboard route, for the mixed profile's
    /// scoreboard reads (`{contest_id}` marks the contest).
    pub scoreboards: &'static [(&'static str, &'static str)],
    /// The pass-through phase's program, if the scenario has one.
    pub echo: Option<&'static Echo>,
    /// The questions and announcements of each contest of a workload.
    pub clarifications: Option<&'static Clarifications>,
    /// The contest pages the contestants of a workload keep open.
    pub pages: &'static [PageSpec],
}

/// Where a scenario's files are read from: a directory on disk, or the
/// built-in scenario embedded in the binary.
pub trait Source {
    /// The file at `path`, relative to the scenario directory.
    fn read(&self, path: &str) -> anyhow::Result<Vec<u8>>;
    /// The names of the files directly in directory `path`, sorted.
    fn list(&self, path: &str) -> anyhow::Result<Vec<String>>;
    /// What command `argv` prints, run in directory `dir` (relative to the
    /// scenario directory) with `stdin` as its input.
    fn run(&self, dir: &str, argv: &[String], stdin: &[u8]) -> anyhow::Result<Vec<u8>>;
}

/// `path`, relative to directory `dir`, as a path relative to the scenario
/// directory: `.` and `..` resolved lexically, a `..` past the scenario
/// directory kept.
fn join(dir: &str, path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in dir.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

/// A directory of `source`: what a problem directory (`from`) reads, its
/// paths relative to itself.
struct Within<'a> {
    source: &'a dyn Source,
    dir: String,
}

impl Source for Within<'_> {
    fn read(&self, path: &str) -> anyhow::Result<Vec<u8>> {
        self.source.read(&join(&self.dir, path))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<String>> {
        self.source.list(&join(&self.dir, path))
    }

    fn run(&self, dir: &str, argv: &[String], stdin: &[u8]) -> anyhow::Result<Vec<u8>> {
        self.source.run(&join(&self.dir, dir), argv, stdin)
    }
}

/// A scenario directory on disk.
pub struct Dir(pub PathBuf);

impl Source for Dir {
    fn read(&self, path: &str) -> anyhow::Result<Vec<u8>> {
        std::fs::read(self.0.join(path)).map_err(|e| anyhow::anyhow!("read {path}: {e}"))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<String>> {
        let mut names: Vec<String> = std::fs::read_dir(self.0.join(path))
            .map_err(|e| anyhow::anyhow!("list {path}: {e}"))?
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.path().is_file())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        Ok(names)
    }

    fn run(&self, dir: &str, argv: &[String], stdin: &[u8]) -> anyhow::Result<Vec<u8>> {
        use std::io::Write;
        let (program, args) = argv
            .split_first()
            .ok_or_else(|| anyhow::anyhow!("an empty command"))?;
        let mut child = std::process::Command::new(program)
            .args(args)
            .current_dir(self.0.join(dir))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::inherit())
            .spawn()
            .map_err(|e| anyhow::anyhow!("run {}: {e}", argv.join(" ")))?;
        let mut input = child.stdin.take().expect("piped stdin");
        let stdin = stdin.to_vec();
        let feeder = std::thread::spawn(move || input.write_all(&stdin));
        let output = child
            .wait_with_output()
            .map_err(|e| anyhow::anyhow!("run {}: {e}", argv.join(" ")))?;
        let _ = feeder.join();
        anyhow::ensure!(
            output.status.success(),
            "{} exited with {}",
            argv.join(" "),
            output.status
        );
        Ok(output.stdout)
    }
}

/// Files by their path relative to the scenario directory.
pub struct Files(pub BTreeMap<String, &'static [u8]>);

impl Source for Files {
    fn read(&self, path: &str) -> anyhow::Result<Vec<u8>> {
        self.0
            .get(&join("", path))
            .map(|content| content.to_vec())
            .ok_or_else(|| anyhow::anyhow!("no file {path} in the scenario"))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<String>> {
        let prefix = format!("{}/", join("", path));
        let names: Vec<String> = self
            .0
            .keys()
            .filter_map(|file| file.strip_prefix(&prefix))
            .filter(|rest| !rest.contains('/'))
            .map(str::to_string)
            .collect();
        anyhow::ensure!(!names.is_empty(), "no directory {path} in the scenario");
        Ok(names)
    }

    fn run(&self, _dir: &str, argv: &[String], _stdin: &[u8]) -> anyhow::Result<Vec<u8>> {
        anyhow::bail!(
            "an embedded scenario runs no command ({}); generate its tests into files",
            argv.join(" ")
        )
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScenarioFile {
    contest_type: Option<String>,
    problem_type: Option<String>,
    seed: Option<u64>,
    #[serde(default)]
    defaults: ProblemFields,
    /// Each a problem, or `{ from = "<dir>" }`: the problem `<dir>/problem.toml`
    /// declares, its paths relative to `<dir>`.
    #[serde(rename = "problem")]
    problems: Vec<toml::Table>,
    #[serde(default, rename = "contest")]
    contests: Vec<ContestFile>,
    arrivals: Option<ArrivalsFile>,
    #[serde(default)]
    scoreboards: BTreeMap<String, String>,
    echo: Option<EchoFile>,
    clarifications: Option<ClarificationsFile>,
    #[serde(default, rename = "page")]
    pages: Vec<PageFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClarificationsFile {
    questions: u32,
    #[serde(default)]
    answered_publicly: f64,
    #[serde(default)]
    answered_privately: f64,
    #[serde(default)]
    announcements: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PageFile {
    id: String,
    #[serde(default = "one")]
    weight: u32,
    #[serde(rename = "poll")]
    polls: Vec<PagePollFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PagePollFile {
    read: PageRead,
    every_ms: u64,
    #[serde(default)]
    spread: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EchoFile {
    language: String,
    file: FileRef,
    checker_formats: Vec<String>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(deny_unknown_fields)]
struct ProblemFields {
    problem_type: Option<String>,
    time_limit_ms: Option<i32>,
    memory_limit_kb: Option<i32>,
    checker_format: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProblemFile {
    id: String,
    title: Option<String>,
    #[serde(flatten)]
    fields: ProblemFields,
    /// A directory of `<name>.in` and `<name>.ans` (or `<name>.out`) pairs.
    tests: Option<String>,
    #[serde(default, rename = "test")]
    inline_tests: Vec<InlineTest>,
    generate: Option<GenerateFile>,
    #[serde(default, rename = "upload")]
    uploads: Vec<UploadFile>,
    #[serde(default, rename = "config")]
    configs: Vec<ConfigFile>,
    #[serde(default, rename = "additional_file")]
    additional_files: Vec<AdditionalFileRef>,
    #[serde(default)]
    submission_format: BTreeMap<String, Vec<String>>,
    #[serde(rename = "solution")]
    solutions: Vec<SolutionFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InlineTest {
    input: String,
    output: String,
}

/// Tests a command writes: `input` (with `{index}` for the test's index,
/// from 1) prints a test's input, and `answer`, given that input on its
/// standard input, prints its expected output (none when absent).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GenerateFile {
    count: usize,
    input: Vec<String>,
    answer: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UploadFile {
    name: String,
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigFile {
    plugin: String,
    namespace: String,
    problem: Option<String>,
    value: toml::Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SolutionFile {
    id: String,
    language: String,
    files: Vec<FileRef>,
    expected_status: SubmissionStatus,
    expected_verdict: Option<Verdict>,
    #[serde(default)]
    weight: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileRef {
    /// The name the file is submitted or uploaded under.
    name: String,
    /// Its path, relative to the scenario directory.
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AdditionalFileRef {
    language: String,
    name: String,
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContestFile {
    id: String,
    title: Option<String>,
    contest_type: Option<String>,
    problems: Vec<String>,
    #[serde(default)]
    contestants: u32,
    #[serde(default = "one")]
    weight: u32,
    #[serde(default, rename = "config")]
    configs: Vec<ConfigFile>,
}

fn one() -> u32 {
    1
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArrivalsFile {
    #[serde(rename = "phase")]
    phases: Vec<PhaseFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PhaseFile {
    until_s: f64,
    rate: f64,
}

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

fn leak_slice<T>(items: Vec<T>) -> &'static [T] {
    Box::leak(items.into_boxed_slice())
}

fn text(bytes: Vec<u8>, what: &str) -> anyhow::Result<&'static str> {
    String::from_utf8(bytes)
        .map(leak)
        .map_err(|_| anyhow::anyhow!("{what} is not UTF-8 text"))
}

fn configs(files: Vec<ConfigFile>, what: &str) -> anyhow::Result<&'static [ConfigSpec]> {
    files
        .into_iter()
        .map(|file| {
            let value = serde_json::to_value(file.value)
                .map_err(|e| anyhow::anyhow!("{what}: config {}: {e}", file.namespace))?;
            Ok(ConfigSpec {
                plugin: leak(file.plugin),
                namespace: leak(file.namespace),
                problem: file.problem.map(leak),
                value,
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()
        .map(leak_slice)
}

/// The test cases in directory `dir`: each `<name>.in` with its
/// `<name>.ans` (or `<name>.out`), in name order.
fn test_dir(source: &dyn Source, dir: &str) -> anyhow::Result<Vec<TestCase>> {
    let names = source.list(dir)?;
    let present: HashSet<&str> = names.iter().map(String::as_str).collect();
    let mut tests = Vec::new();
    for name in &names {
        let Some(stem) = name.strip_suffix(".in") else {
            continue;
        };
        let answer = [format!("{stem}.ans"), format!("{stem}.out")]
            .into_iter()
            .find(|candidate| present.contains(candidate.as_str()))
            .ok_or_else(|| anyhow::anyhow!("{dir}/{name} has no .ans or .out"))?;
        tests.push(TestCase {
            label: leak(stem.to_string()),
            input: text(source.read(&format!("{dir}/{name}"))?, name)?,
            expected_output: text(source.read(&format!("{dir}/{answer}"))?, &answer)?,
        });
    }
    anyhow::ensure!(!tests.is_empty(), "{dir} holds no <name>.in test");
    Ok(tests)
}

impl ScenarioSet {
    /// Parses `scenario.toml` text, reading the files it names from
    /// `source`.
    pub fn parse(text_toml: &str, source: &dyn Source) -> anyhow::Result<Self> {
        let file: ScenarioFile = toml::from_str(text_toml)?;
        anyhow::ensure!(!file.problems.is_empty(), "the scenario has no problem");
        let mut entries: Vec<(ProblemFile, Box<dyn Source + '_>)> = Vec::new();
        for (index, mut table) in file.problems.into_iter().enumerate() {
            let what = format!("problem {}", index + 1);
            let Some(from) = table.remove("from") else {
                let problem: ProblemFile = toml::Value::Table(table)
                    .try_into()
                    .map_err(|e| anyhow::anyhow!("{what}: {e}"))?;
                entries.push((
                    problem,
                    Box::new(Within {
                        source,
                        dir: String::new(),
                    }),
                ));
                continue;
            };
            let toml::Value::String(dir) = from else {
                anyhow::bail!("{what}: `from` names a directory");
            };
            anyhow::ensure!(
                table.is_empty(),
                "{what}: a problem `from` a directory sets nothing else; `{dir}/problem.toml` does"
            );
            let within = Within {
                source,
                dir: join("", &dir),
            };
            let manifest = within.read("problem.toml")?;
            let manifest = std::str::from_utf8(&manifest)
                .map_err(|_| anyhow::anyhow!("{dir}/problem.toml is not UTF-8 text"))?;
            let problem: ProblemFile =
                toml::from_str(manifest).map_err(|e| anyhow::anyhow!("{dir}/problem.toml: {e}"))?;
            entries.push((problem, Box::new(within)));
        }

        let defaults = file.defaults;
        let mut problem_ids = HashSet::new();
        let mut case_ids = HashSet::new();
        let mut problems = Vec::with_capacity(entries.len());
        let mut solutions = Vec::with_capacity(entries.len());
        for (problem, source) in entries {
            let source: &dyn Source = &*source;
            let id = problem.id;
            anyhow::ensure!(problem_ids.insert(id.clone()), "duplicate problem `{id}`");
            let what = format!("problem `{id}`");
            let need = |own: Option<i32>, default: Option<i32>, name: &str| {
                own.or(default)
                    .ok_or_else(|| anyhow::anyhow!("{what} sets no {name}"))
            };
            let mut tests = match &problem.tests {
                Some(dir) => test_dir(source, dir).map_err(|e| anyhow::anyhow!("{what}: {e}"))?,
                None => Vec::new(),
            };
            if let Some(generate) = &problem.generate {
                let first = tests.len();
                for index in 1..=generate.count {
                    let argv: Vec<String> = generate
                        .input
                        .iter()
                        .map(|arg| arg.replace("{index}", &index.to_string()))
                        .collect();
                    let input = source
                        .run(".", &argv, &[])
                        .map_err(|e| anyhow::anyhow!("{what}: test {index}: {e}"))?;
                    let answer = match &generate.answer {
                        Some(argv) => source
                            .run(".", argv, &input)
                            .map_err(|e| anyhow::anyhow!("{what}: answer {index}: {e}"))?,
                        None => Vec::new(),
                    };
                    tests.push(TestCase {
                        label: leak((first + index).to_string()),
                        input: text(input, "a generated input")?,
                        expected_output: text(answer, "a generated answer")?,
                    });
                }
            }
            let first = tests.len();
            tests.extend(
                problem
                    .inline_tests
                    .into_iter()
                    .enumerate()
                    .map(|(index, test)| TestCase {
                        label: leak((first + index + 1).to_string()),
                        input: leak(test.input),
                        expected_output: leak(test.output),
                    }),
            );
            anyhow::ensure!(!tests.is_empty(), "{what} has no test case");

            let mut upload_names = HashSet::new();
            let mut uploads = Vec::new();
            for upload in problem.uploads {
                anyhow::ensure!(
                    upload_names.insert(upload.name.clone()),
                    "{what}: duplicate upload `{}`",
                    upload.name
                );
                let filename = Path::new(&upload.path)
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| upload.path.clone());
                uploads.push(Upload {
                    name: leak(upload.name),
                    filename: leak(filename),
                    content: leak_slice(source.read(&upload.path)?),
                });
            }
            let mut additional_files = Vec::new();
            for file_ref in problem.additional_files {
                additional_files.push(AdditionalFile {
                    language: leak(file_ref.language),
                    name: leak(file_ref.name),
                    content: leak_slice(source.read(&file_ref.path)?),
                });
            }
            let submission_format = problem
                .submission_format
                .into_iter()
                .map(|(language, files)| {
                    (
                        leak(language),
                        leak_slice(files.into_iter().map(leak).collect())
                            as &'static [&'static str],
                    )
                })
                .collect();
            anyhow::ensure!(!problem.solutions.is_empty(), "{what} has no solution");

            problems.push(ProblemSpec {
                id: leak(id.clone()),
                title: leak(problem.title.unwrap_or_else(|| id.clone())),
                problem_type: problem
                    .fields
                    .problem_type
                    .or_else(|| defaults.problem_type.clone())
                    .map(leak),
                checker_format: leak(
                    problem
                        .fields
                        .checker_format
                        .or_else(|| defaults.checker_format.clone())
                        .ok_or_else(|| anyhow::anyhow!("{what} sets no checker_format"))?,
                ),
                time_limit_ms: need(
                    problem.fields.time_limit_ms,
                    defaults.time_limit_ms,
                    "time_limit_ms",
                )?,
                memory_limit_kb: need(
                    problem.fields.memory_limit_kb,
                    defaults.memory_limit_kb,
                    "memory_limit_kb",
                )?,
                tests: leak_slice(tests),
                uploads: leak_slice(uploads),
                configs: configs(problem.configs, &what)?,
                additional_files: leak_slice(additional_files),
                submission_format: leak_slice(submission_format),
            });

            let mut cases = Vec::new();
            for solution in problem.solutions {
                anyhow::ensure!(
                    case_ids.insert(solution.id.clone()),
                    "duplicate solution id `{}`",
                    solution.id
                );
                let mut files = Vec::with_capacity(solution.files.len());
                for file_ref in &solution.files {
                    let content = text(source.read(&file_ref.path)?, &file_ref.path)?;
                    files.push((leak(file_ref.name.clone()), content));
                }
                anyhow::ensure!(
                    !files.is_empty(),
                    "solution `{}` submits no file",
                    solution.id
                );
                cases.push((solution, files));
            }
            solutions.push(cases);
        }

        let problems: &'static [ProblemSpec] = leak_slice(problems);
        let mut cases = Vec::new();
        for (problem, solutions) in problems.iter().zip(solutions) {
            for (solution, files) in solutions {
                cases.push(Scenario {
                    id: leak(solution.id),
                    problem,
                    language: leak(solution.language),
                    files: leak_slice(files),
                    expected_status: solution.expected_status,
                    expected_verdict: solution.expected_verdict,
                    load_weight: solution.weight,
                });
            }
        }

        let mut contest_ids = HashSet::new();
        let mut contests = Vec::new();
        for contest in file.contests {
            let what = format!("contest `{}`", contest.id);
            anyhow::ensure!(contest_ids.insert(contest.id.clone()), "duplicate {what}");
            for problem in &contest.problems {
                anyhow::ensure!(
                    problem_ids.contains(problem),
                    "{what} holds an unknown problem `{problem}`"
                );
            }
            for config in &contest.configs {
                if let Some(problem) = &config.problem {
                    anyhow::ensure!(
                        contest.problems.contains(problem),
                        "{what} configures problem `{problem}`, which it does not hold"
                    );
                }
            }
            contests.push(ContestSpec {
                title: leak(contest.title.unwrap_or_else(|| contest.id.clone())),
                id: leak(contest.id),
                contest_type: contest.contest_type.map(leak),
                problems: leak_slice(contest.problems.into_iter().map(leak).collect()),
                contestants: contest.contestants,
                weight: contest.weight,
                configs: configs(contest.configs, &what)?,
            });
        }

        let arrivals = match file.arrivals {
            Some(arrivals) => {
                let mut from = 0.0;
                for phase in &arrivals.phases {
                    anyhow::ensure!(
                        phase.until_s > from && phase.rate >= 0.0,
                        "arrival phases end in increasing order, at non-negative rates"
                    );
                    from = phase.until_s;
                }
                anyhow::ensure!(!arrivals.phases.is_empty(), "[arrivals] has no phase");
                Some(&*Box::leak(Box::new(Arrivals {
                    phases: leak_slice(
                        arrivals
                            .phases
                            .into_iter()
                            .map(|phase| Phase {
                                until_s: phase.until_s,
                                rate: phase.rate,
                            })
                            .collect(),
                    ),
                })))
            }
            None => None,
        };

        let echo = match file.echo {
            Some(echo) => {
                let template = text(source.read(&echo.file.path)?, &echo.file.path)?;
                anyhow::ensure!(
                    template.contains("{{output_hex}}"),
                    "[echo] {} never prints {{{{output_hex}}}}",
                    echo.file.path
                );
                Some(&*Box::leak(Box::new(Echo {
                    language: leak(echo.language),
                    filename: leak(echo.file.name),
                    template,
                    checker_formats: leak_slice(
                        echo.checker_formats.into_iter().map(leak).collect(),
                    ),
                })))
            }
            None => None,
        };

        let clarifications = match file.clarifications {
            Some(c) => {
                let share = 0.0..=1.0;
                anyhow::ensure!(
                    share.contains(&c.answered_publicly)
                        && share.contains(&c.answered_privately)
                        && c.answered_publicly + c.answered_privately <= 1.0,
                    "[clarifications] answers shares between 0 and 1 of its questions, \
                     together at most 1"
                );
                Some(&*Box::leak(Box::new(Clarifications {
                    questions: c.questions,
                    answered_publicly: c.answered_publicly,
                    answered_privately: c.answered_privately,
                    announcements: c.announcements,
                })))
            }
            None => None,
        };

        let mut pages = Vec::with_capacity(file.pages.len());
        for page in file.pages {
            let mut polls = Vec::with_capacity(page.polls.len());
            for poll in page.polls {
                anyhow::ensure!(
                    poll.every_ms > 0 && (0.0..1.0).contains(&poll.spread),
                    "page `{}` polls every millisecond count above 0, spread by less than 1",
                    page.id
                );
                polls.push(PagePoll {
                    read: poll.read,
                    every: std::time::Duration::from_millis(poll.every_ms),
                    spread: poll.spread,
                });
            }
            anyhow::ensure!(!polls.is_empty(), "page `{}` polls nothing", page.id);
            pages.push(PageSpec {
                id: leak(page.id),
                weight: page.weight,
                polls: leak_slice(polls),
            });
        }
        anyhow::ensure!(
            pages.is_empty() || pages.iter().any(|page| page.weight > 0),
            "every [[page]] has weight 0"
        );

        Ok(Self {
            clarifications,
            pages: leak_slice(pages),
            echo,
            contest_type: file.contest_type.map(leak),
            problem_type: file.problem_type.map(leak),
            problems,
            cases: leak_slice(cases),
            contests: leak_slice(contests),
            arrivals,
            seed: file.seed,
            scoreboards: leak_slice(
                file.scoreboards
                    .into_iter()
                    .map(|(contest_type, route)| (leak(contest_type), leak(route)))
                    .collect(),
            ),
        })
    }

    /// The scenario in directory `dir`.
    pub fn load(dir: &Path) -> anyhow::Result<Self> {
        let manifest = dir.join("scenario.toml");
        let text = std::fs::read_to_string(&manifest)
            .map_err(|e| anyhow::anyhow!("read {}: {e}", manifest.display()))?;
        Self::parse(&text, &Dir(dir.to_path_buf()))
            .map_err(|e| anyhow::anyhow!("{}: {e}", manifest.display()))
    }

    /// The built-in A+B scenario, embedded from `scenarios/ab`.
    pub fn builtin() -> Self {
        static BUILTIN: OnceLock<ScenarioSet> = OnceLock::new();
        *BUILTIN.get_or_init(|| {
            let files = Files(
                embedded::FILES
                    .iter()
                    .map(|(path, content)| (path.to_string(), *content))
                    .collect(),
            );
            let text = std::str::from_utf8(
                files
                    .0
                    .get("scenario.toml")
                    .expect("the built-in scenario has a scenario.toml"),
            )
            .expect("scenario.toml is text");
            Self::parse(text, &files).expect("the built-in scenario parses")
        })
    }

    /// The scoreboard route the scenario gives `contest_type`, if any.
    pub fn scoreboard(&self, contest_type: &str) -> Option<&'static str> {
        self.scoreboards
            .iter()
            .find(|(of, _)| *of == contest_type)
            .map(|(_, route)| *route)
    }

    /// The problem with id `id`.
    pub fn problem(&self, id: &str) -> Option<&'static ProblemSpec> {
        self.problems.iter().find(|problem| problem.id == id)
    }

    /// The solutions of problem `id`, each a case.
    pub fn solutions_of(&self, id: &str) -> Vec<&'static Scenario> {
        self.cases
            .iter()
            .filter(|case| case.problem.id == id)
            .collect()
    }
}

/// The built-in scenario's cases.
pub fn builtin_scenarios() -> &'static [Scenario] {
    ScenarioSet::builtin().cases
}

/// `value` with each upload placeholder replaced by what the server answered
/// for that upload: `"{{upload.<name>}}"` by the blob reference
/// (`{"filename", "hash"}`) and `"{{upload.<name>.hash}}"` by the hash.
/// Fails on a placeholder that names no upload.
pub fn substitute(
    value: &serde_json::Value,
    uploaded: &HashMap<&str, (String, String)>,
) -> anyhow::Result<serde_json::Value> {
    use serde_json::Value;
    Ok(match value {
        Value::String(text) => {
            match text
                .strip_prefix("{{upload.")
                .and_then(|rest| rest.strip_suffix("}}"))
            {
                Some(reference) => {
                    let (name, field) = match reference.strip_suffix(".hash") {
                        Some(name) => (name, "hash"),
                        None => (reference, ""),
                    };
                    let (filename, hash) = uploaded
                        .get(name)
                        .ok_or_else(|| anyhow::anyhow!("`{text}` names no upload"))?;
                    if field == "hash" {
                        Value::String(hash.clone())
                    } else {
                        serde_json::json!({ "filename": filename, "hash": hash })
                    }
                }
                None => value.clone(),
            }
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| substitute(item, uploaded))
                .collect::<anyhow::Result<_>>()?,
        ),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, item)| Ok((key.clone(), substitute(item, uploaded)?)))
                .collect::<anyhow::Result<_>>()?,
        ),
        other => other.clone(),
    })
}

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/builtin_scenario.rs"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(entries: &[(&str, &str)]) -> Files {
        Files(
            entries
                .iter()
                .map(|(path, content)| (path.to_string(), leak_slice(content.as_bytes().to_vec())))
                .collect(),
        )
    }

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
            assert_eq!(a.tests(), b.tests());
        }
    }

    #[test]
    fn a_problem_from_a_directory_reads_its_problem_toml_with_paths_relative_to_it() {
        let shared = files(&[
            (
                "../corpus/sum/problem.toml",
                r#"
                id = "sum"
                tests = "tests"
                upload = [{ name = "grader", path = "../grader.src" }]
                solution = [{ id = "sum-ac", language = "lang", files = [{ name = "main", path = "ac.src" }], expected_status = "Judged", expected_verdict = "Accepted", weight = 1 }]
                "#,
            ),
            ("../corpus/sum/tests/a.in", "1 2"),
            ("../corpus/sum/tests/a.ans", "3"),
            ("../corpus/sum/ac.src", "ac"),
            ("../corpus/grader.src", "grader"),
        ]);
        let set = ScenarioSet::parse(
            r#"
            [defaults]
            time_limit_ms = 1000
            memory_limit_kb = 1024
            checker_format = "fmt"

            [[problem]]
            from = "../corpus/sum"

            [[contest]]
            id = "day"
            problems = ["sum"]
            "#,
            &shared,
        )
        .expect("parse");
        let problem = set
            .problem("sum")
            .expect("the problem its directory declares");
        assert_eq!(problem.tests[0].input, "1 2");
        assert_eq!(problem.uploads[0].content, b"grader");
        assert_eq!(problem.checker_format, "fmt");
        assert_eq!(set.cases[0].files, &[("main", "ac")]);

        let err = ScenarioSet::parse(
            r#"
            [[problem]]
            from = "../corpus/sum"
            id = "other"
            "#,
            &shared,
        )
        .expect_err("a `from` problem that sets more is refused")
        .to_string();
        assert!(err.contains("sets nothing else"), "got: {err}");
    }

    #[test]
    fn the_echo_prints_any_answer_through_its_template_and_names_the_formats_it_passes() {
        let set = ScenarioSet::parse(
            r#"
            [[problem]]
            id = "p"
            time_limit_ms = 1
            memory_limit_kb = 1
            checker_format = "fmt"
            test = [{ input = "", output = "" }]
            solution = [{ id = "a", language = "lang", files = [{ name = "main", path = "a.src" }], expected_status = "CompilationError" }]

            [echo]
            language = "lang"
            file = { name = "echo.src", path = "echo.src" }
            checker_formats = ["fmt"]
            "#,
            &files(&[("a.src", "a"), ("echo.src", "print(hex '{{output_hex}}')")]),
        )
        .expect("parse");
        let echo = set.echo.expect("the scenario's echo");
        assert_eq!((echo.language, echo.filename), ("lang", "echo.src"));
        assert_eq!(echo.source("A\n\"\u{ff}"), "print(hex '410a22c3bf')");
        assert!(echo.passes("fmt"));
        assert!(!echo.passes("other"));

        let bare = files(&[("a.src", "a"), ("echo.src", "print()")]);
        let err = ScenarioSet::parse(
            r#"
            [[problem]]
            id = "p"
            time_limit_ms = 1
            memory_limit_kb = 1
            checker_format = "fmt"
            test = [{ input = "", output = "" }]
            solution = [{ id = "a", language = "lang", files = [{ name = "main", path = "a.src" }], expected_status = "CompilationError" }]

            [echo]
            language = "lang"
            file = { name = "echo.src", path = "echo.src" }
            checker_formats = ["fmt"]
            "#,
            &bare,
        )
        .expect_err("an echo that prints no answer is refused")
        .to_string();
        assert!(err.contains("{{output_hex}}"), "got: {err}");
    }

    #[test]
    fn a_path_joins_its_directory_lexically() {
        assert_eq!(join("", "a/./b"), "a/b");
        assert_eq!(join("a/b", "../c"), "a/c");
        assert_eq!(join("a", "../../c"), "../c");
        assert_eq!(join("../x", "y"), "../x/y");
        assert_eq!(join("a", ".."), ".");
    }

    #[test]
    fn a_problem_takes_the_defaults_it_does_not_set_and_shares_them_with_its_solutions() {
        let set = ScenarioSet::parse(
            r#"
            [defaults]
            time_limit_ms = 1000
            memory_limit_kb = 1024
            checker_format = "fmt"

            [[problem]]
            id = "p"
            checker_format = "other"
            test = [{ input = "in", output = "out" }]
            solution = [
              { id = "a", language = "lang", files = [{ name = "main", path = "a.src" }], expected_status = "CompilationError" },
              { id = "b", language = "lang", files = [{ name = "main", path = "a.src" }], expected_status = "Judged", expected_verdict = "Accepted", weight = 3 },
            ]
            "#,
            &files(&[("a.src", "source")]),
        )
        .expect("parse");
        assert_eq!(set.cases.len(), 2);
        let case = &set.cases[0];
        assert_eq!(case.checker_format(), "other");
        assert_eq!(case.time_limit_ms(), 1000);
        assert_eq!(case.files, &[("main", "source")]);
        assert_eq!(set.cases[1].load_weight, 3);
        assert!(std::ptr::eq(set.cases[0].problem, set.cases[1].problem));
        assert_eq!(set.contest_type, None);
        assert_eq!(set.scoreboard("any"), None);
    }

    #[test]
    fn a_problem_missing_a_field_with_no_default_is_refused() {
        let error = ScenarioSet::parse(
            r#"
            [[problem]]
            id = "p"
            checker_format = "fmt"
            test = [{ input = "", output = "" }]
            solution = [{ id = "a", language = "lang", files = [{ name = "main", path = "a.src" }], expected_status = "Judged" }]
            "#,
            &files(&[("a.src", "")]),
        )
        .expect_err("no time limit");
        assert!(error.to_string().contains("time_limit_ms"), "{error}");
    }

    #[test]
    fn a_test_directory_pairs_each_input_with_its_answer_in_name_order() {
        let set = ScenarioSet::parse(
            r#"
            [[problem]]
            id = "p"
            checker_format = "fmt"
            time_limit_ms = 1
            memory_limit_kb = 1
            tests = "p/tests"
            solution = [{ id = "a", language = "lang", files = [{ name = "main", path = "a.src" }], expected_status = "Judged" }]
            "#,
            &files(&[
                ("a.src", ""),
                ("p/tests/02.in", "two"),
                ("p/tests/02.out", "2"),
                ("p/tests/01.in", "one"),
                ("p/tests/01.ans", "1"),
            ]),
        )
        .expect("parse");
        let tests: Vec<_> = set.problems[0]
            .tests
            .iter()
            .map(|test| (test.label, test.input, test.expected_output))
            .collect();
        assert_eq!(tests, [("01", "one", "1"), ("02", "two", "2")]);
    }

    #[test]
    fn contests_and_arrivals_are_read_and_checked_against_the_problems() {
        let text = r#"
            [[problem]]
            id = "p"
            checker_format = "fmt"
            time_limit_ms = 1
            memory_limit_kb = 1
            test = [{ input = "", output = "" }]
            solution = [{ id = "a", language = "lang", files = [{ name = "main", path = "a.src" }], expected_status = "Judged" }]

            [[contest]]
            id = "c"
            problems = ["p"]
            contestants = 5
            config = [{ plugin = "x", namespace = "y", problem = "p", value = { k = 1 } }]

            [arrivals]
            phase = [{ until_s = 10, rate = 2.0 }, { until_s = 20, rate = 0.5 }]
        "#;
        let set = ScenarioSet::parse(text, &files(&[("a.src", "")])).expect("parse");
        assert_eq!(set.contests[0].contestants, 5);
        assert_eq!(set.contests[0].configs[0].problem, Some("p"));
        let arrivals = set.arrivals.expect("arrivals");
        assert_eq!(arrivals.total(), 25);
        assert_eq!(arrivals.duration_s(), 20.0);
        assert!(arrivals.at(0) < 1.0 && arrivals.at(19) < 10.0);
        assert!(arrivals.at(20) > 10.0 && arrivals.at(24) < 20.0);

        let error = ScenarioSet::parse(
            &text.replace(r#"problems = ["p"]"#, r#"problems = ["q"]"#),
            &files(&[("a.src", "")]),
        )
        .expect_err("an unknown problem");
        assert!(error.to_string().contains("unknown problem `q`"), "{error}");
    }

    #[test]
    fn an_upload_placeholder_becomes_the_blob_reference_or_its_hash() {
        let uploaded: HashMap<&str, (String, String)> =
            [("manager", ("manager.cpp".to_string(), "abc".to_string()))].into();
        let value = serde_json::json!({
            "sources": ["{{upload.manager}}"],
            "hash": "{{upload.manager.hash}}",
            "plain": "text",
        });
        assert_eq!(
            substitute(&value, &uploaded).unwrap(),
            serde_json::json!({
                "sources": [{ "filename": "manager.cpp", "hash": "abc" }],
                "hash": "abc",
                "plain": "text",
            })
        );
        let missing = serde_json::json!("{{upload.other}}");
        assert!(substitute(&missing, &uploaded).is_err());
    }

    #[test]
    fn a_generator_writes_each_test_and_an_answer_command_its_output() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.src"), "").unwrap();
        let set = ScenarioSet::parse(
            r#"
            [[problem]]
            id = "p"
            checker_format = "fmt"
            time_limit_ms = 1
            memory_limit_kb = 1
            generate = { count = 3, input = ["sh", "-c", "echo {index} {index}"], answer = ["sh", "-c", "read a b; echo $((a + b))"] }
            solution = [{ id = "a", language = "lang", files = [{ name = "main", path = "a.src" }], expected_status = "Judged" }]
            "#,
            &Dir(dir.path().to_path_buf()),
        )
        .expect("parse");
        let tests: Vec<_> = set.problems[0]
            .tests
            .iter()
            .map(|test| (test.label, test.input, test.expected_output))
            .collect();
        assert_eq!(
            tests,
            [
                ("1", "1 1\n", "2\n"),
                ("2", "2 2\n", "4\n"),
                ("3", "3 3\n", "6\n")
            ]
        );
    }

    const ONE_PROBLEM: &str = r#"
        [[problem]]
        id = "p"
        checker_format = "fmt"
        time_limit_ms = 1
        memory_limit_kb = 1
        test = [{ input = "", output = "" }]
        solution = [{ id = "a", language = "lang", files = [{ name = "main", path = "a.src" }], expected_status = "Judged" }]
    "#;

    #[test]
    fn a_workload_declares_its_clarifications_and_the_pages_its_contestants_keep_open() {
        let text = format!(
            r#"
            [clarifications]
            questions = 300
            answered_publicly = 0.4
            answered_privately = 0.45
            announcements = 20

            [[page]]
            id = "problem"
            weight = 7
            poll = [
              {{ read = "contest", every_ms = 60000, spread = 0.25 }},
              {{ read = "clarifications", every_ms = 30000 }},
            ]

            [[page]]
            id = "scoreboard"
            poll = [{{ read = "scoreboard", every_ms = 30000, spread = 0.25 }}]
            {ONE_PROBLEM}
            "#
        );
        let set = ScenarioSet::parse(&text, &files(&[("a.src", "")])).expect("parse");
        assert_eq!(
            set.clarifications,
            Some(&Clarifications {
                questions: 300,
                answered_publicly: 0.4,
                answered_privately: 0.45,
                announcements: 20,
            })
        );
        const MINUTE: std::time::Duration = std::time::Duration::from_secs(60);
        const HALF_MINUTE: std::time::Duration = std::time::Duration::from_secs(30);
        assert_eq!(
            set.pages,
            [
                PageSpec {
                    id: "problem",
                    weight: 7,
                    polls: &[
                        PagePoll {
                            read: PageRead::Contest,
                            every: MINUTE,
                            spread: 0.25
                        },
                        PagePoll {
                            read: PageRead::Clarifications,
                            every: HALF_MINUTE,
                            spread: 0.0
                        },
                    ],
                },
                PageSpec {
                    id: "scoreboard",
                    weight: 1,
                    polls: &[PagePoll {
                        read: PageRead::Scoreboard,
                        every: HALF_MINUTE,
                        spread: 0.25
                    }],
                },
            ]
        );

        let bare = ScenarioSet::parse(ONE_PROBLEM, &files(&[("a.src", "")])).expect("parse");
        assert_eq!((bare.clarifications, bare.pages), (None, &[][..]));
    }

    #[test]
    fn answer_shares_and_poll_paces_out_of_range_are_refused() {
        for (table, refused) in [
            (
                "[clarifications]\nquestions = 1\nanswered_publicly = 0.6\nanswered_privately = 0.6",
                "at most 1",
            ),
            (
                "[clarifications]\nquestions = 1\nanswered_publicly = -0.1",
                "between 0 and 1",
            ),
            (
                "[[page]]\nid = \"x\"\npoll = [{ read = \"contest\", every_ms = 0 }]",
                "above 0",
            ),
            (
                "[[page]]\nid = \"x\"\npoll = [{ read = \"contest\", every_ms = 1, spread = 1.0 }]",
                "less than 1",
            ),
            ("[[page]]\nid = \"x\"\npoll = []", "polls nothing"),
            (
                "[[page]]\nid = \"x\"\nweight = 0\npoll = [{ read = \"contest\", every_ms = 1 }]",
                "weight 0",
            ),
        ] {
            let err =
                ScenarioSet::parse(&format!("{table}\n{ONE_PROBLEM}"), &files(&[("a.src", "")]))
                    .expect_err(table);
            assert!(err.to_string().contains(refused), "{table}: {err}");
        }
    }
}
