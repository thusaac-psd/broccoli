//! Judges the communication evaluator's problem corpus end to end: each
//! directory under `plugins/communication-evaluator/tests/` is one problem as
//! a setter writes it (`statement.md`, the manager or interactor, a
//! generator, stubs and solutions, described by `problem.toml`), and every
//! solution names the verdict and score a contestant must see.
//!
//! [`judge`] creates the problem as an administrator does, submits every
//! solution (all of them in flight at once, `COMM_CORPUS_RUNS` times each)
//! and returns each solution whose outcome differs from what it names.
//!
//! A case is charged its contestants' own CPU time, which a host running
//! more programs than it has CPUs inflates: a program that waits on its
//! peer for every round trip pays for each switch back in. So one problem
//! judges at a time, on as many workers as the machine has CPUs for its
//! operations ([`workers_for`]), and a limit holds on any machine, never only
//! on the one it was set on.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::common::{E2eTestApp, SandboxBackend, repo_root, require_real_sandbox, runs_in_a_box};

/// Held while a problem judges: one problem at a time.
static ONE_PROBLEM_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// How many in-process workers judge `spec`'s problem at once: one for each
/// set of CPUs an operation runs on, its manager and every contestant
/// process side by side, so no program waits for a CPU another took.
pub fn workers_for(spec: &Spec) -> usize {
    let cpus = std::thread::available_parallelism()
        .expect("the host says how many CPUs this process may use")
        .get();
    let per_operation = spec.processes as usize + 1;
    (cpus / per_operation).max(1)
}

/// The corpus directory.
pub fn corpus_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests")
}

/// `problem.toml`: one communication problem of the corpus.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub title: String,
    /// `redirect` or `fifo_args`.
    pub mode: String,
    pub processes: u32,
    /// `cms`, `testlib`, or `by_type` for an interactive problem that leaves
    /// the protocol to its type.
    pub protocol: String,
    pub time_limit_ms: i32,
    pub memory_limit_kb: i32,
    #[serde(default)]
    pub manager_time_limit_s: Option<f64>,
    /// The manager's sources, relative to the problem's directory, the
    /// first holding its `main`; `testlib.h` names the repository's copy.
    pub manager: Vec<String>,
    /// Files linked into every contestant's program, by language.
    #[serde(default)]
    pub stubs: Vec<Stub>,
    /// The file a language's program starts from, when its stub holds the
    /// entry point.
    #[serde(default)]
    pub entry_points: BTreeMap<String, String>,
    pub tests: Tests,
    #[serde(rename = "solution")]
    pub solutions: Vec<Solution>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stub {
    pub language: String,
    pub file: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tests {
    /// How many tests the generator makes: `python3 <generator> <index>
    /// <args...>` prints test `index`'s input, for `index` from 1.
    pub count: usize,
    #[serde(default = "default_generator")]
    pub generator: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// IOI subtasks over the tests' labels (their indexes); none scores
    /// every test alike.
    #[serde(default)]
    pub subtasks: Vec<Subtask>,
}

fn default_generator() -> String {
    "gen.py".into()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subtask {
    pub name: String,
    pub points: f64,
    /// An inclusive range of test indexes, `first-last`.
    pub tests: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    /// Relative to the problem's directory.
    pub file: String,
    pub language: String,
    /// What the submission must be judged.
    pub verdict: String,
    /// The submission's score as a percentage of the problem's full marks,
    /// when the solution pins it.
    #[serde(default)]
    pub score: Option<f64>,
    /// Whether the outcome needs isolate's CPU time or memory limits.
    #[serde(default)]
    pub isolate: bool,
    /// Whether the outcome is the problem's own failure, which stands for
    /// its setter to fix.
    #[serde(default)]
    pub problem_failure: bool,
    /// The file name it is submitted as: its own, or `Main.java` for Java.
    #[serde(default)]
    pub submit_as: Option<String>,
    /// What the solution does, for the report.
    pub why: String,
}

/// A problem directory of the corpus with its spec.
pub struct Problem {
    pub dir: PathBuf,
    pub spec: Spec,
}

impl Problem {
    /// The points a submission scores with every test right: its subtasks'
    /// points, or 100 a test.
    pub fn full_marks(&self) -> f64 {
        let tests = &self.spec.tests;
        if tests.subtasks.is_empty() {
            100.0 * tests.count as f64
        } else {
            tests.subtasks.iter().map(|subtask| subtask.points).sum()
        }
    }

    pub fn load(name: &str) -> Self {
        let dir = corpus_dir().join(name);
        let text = std::fs::read_to_string(dir.join("problem.toml"))
            .unwrap_or_else(|e| panic!("{name}/problem.toml: {e}"));
        let spec = toml::from_str(&text).unwrap_or_else(|e| panic!("{name}/problem.toml: {e}"));
        Self { dir, spec }
    }

    fn read(&self, file: &str) -> Vec<u8> {
        let path = self.resolve(file);
        std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    fn resolve(&self, file: &str) -> PathBuf {
        if file == "testlib.h" {
            repo_root().join("plugins/standard-checkers/vendor/testlib.h")
        } else {
            self.dir.join(file)
        }
    }

    /// Test `index`'s input, from the problem's generator.
    pub fn input(&self, index: usize) -> String {
        let generator = self.resolve(&self.spec.tests.generator);
        let out = std::process::Command::new("python3")
            .arg("-I")
            .arg(&generator)
            .arg(index.to_string())
            .args(&self.spec.tests.args)
            .output()
            .unwrap_or_else(|e| panic!("run {}: {e}", generator.display()));
        assert!(
            out.status.success(),
            "{} {index}: {}",
            generator.display(),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).expect("a generated input is text")
    }
}

fn basename(file: &str) -> String {
    Path::new(file)
        .file_name()
        .expect("a file name")
        .to_string_lossy()
        .into_owned()
}

/// The file a submission in `language` is sent as.
fn submitted_name(solution: &Solution) -> String {
    match (&solution.submit_as, solution.language.as_str()) {
        (Some(name), _) => name.clone(),
        (None, "java") => "Main.java".into(),
        (None, _) => basename(&solution.file),
    }
}

/// The tools `language` compiles or runs with that this host lacks: every
/// path the languages plugin's manifest names as a default for it.
fn missing_tools(language: &str) -> Vec<String> {
    let manifest = repo_root().join("plugins/standard-languages/plugin.toml");
    let manifest: toml::Value = toml::from_str(
        &std::fs::read_to_string(&manifest).expect("the languages plugin's manifest"),
    )
    .expect("the languages plugin's manifest is TOML");
    let properties = manifest
        .get("config")
        .and_then(|config| config.get("compilation"))
        .and_then(|compilation| compilation.get("properties"))
        .and_then(|languages| languages.get(language))
        .and_then(|language| language.get("properties"))
        .and_then(toml::Value::as_table)
        .unwrap_or_else(|| panic!("the languages plugin declares no tools for {language}"));
    properties
        .values()
        .filter_map(|property| property.get("default")?.as_str())
        .filter(|default| default.starts_with('/') && !runs_in_a_box(Path::new(default)))
        .map(str::to_string)
        .collect()
}

/// Whether a row whose toolchain this host lacks is a mismatch
/// (`COMM_CORPUS_EVERY_LANGUAGE` set, as `run-on-isolate.sh` does) rather
/// than named and left out.
fn every_language() -> bool {
    std::env::var_os("COMM_CORPUS_EVERY_LANGUAGE").is_some()
}

/// The server the corpus is judged on: the shipped stack with the evaluator
/// and the IOI contest type the corpus submits under, which records each
/// case's fractional score and the problem's subtasks, and `workers`
/// workers on the sandbox `E2E_SANDBOX_BACKEND` selects. ICPC, in the stack,
/// is each problem's default contest type for practice.
pub async fn app(workers: usize) -> E2eTestApp {
    let sandbox = SandboxBackend::from_env();
    if sandbox == SandboxBackend::Isolate {
        require_real_sandbox();
    }
    E2eTestApp::start(
        plugin_e2e_support::stack_with(&["communication-evaluator", "ioi"])
            .sandbox(sandbox)
            .db_pool(2 * 16 + 4)
            .workers(vec![E2eTestApp::platform_tools_dir(); workers]),
    )
    .await
}

/// An administrator of the corpus: signs in again whenever the token lapses,
/// since a corpus run outlives one.
pub struct Admin {
    username: String,
    password: &'static str,
    pub token: String,
}

impl Admin {
    pub async fn new(app: &E2eTestApp, username: &str) -> Self {
        let password = "corpus-pass-1234";
        let token = app.create_user_with_role(username, password, "admin").await;
        Self {
            username: username.into(),
            password,
            token,
        }
    }

    async fn sign_in(&mut self, app: &E2eTestApp) {
        let res = app
            .post_without_token(
                "/api/v1/auth/login",
                &json!({ "username": self.username, "password": self.password }),
            )
            .await;
        assert_eq!(res.status, 200, "sign in again: {}", res.text);
        self.token = res.body["token"].as_str().expect("token").to_string();
    }

    async fn get(&mut self, app: &E2eTestApp, path: &str) -> Value {
        loop {
            let res = app.get_with_token(path, &self.token).await;
            if res.status == 401 {
                self.sign_in(app).await;
                continue;
            }
            assert_eq!(res.status, 200, "GET {path}: {}", res.text);
            return res.body;
        }
    }
}

async fn upload(
    app: &E2eTestApp,
    path: &str,
    form: reqwest::multipart::Form,
    token: &str,
) -> Value {
    let res = app
        .client
        .post(format!("{}{path}", app.base_url))
        .header("Authorization", format!("Bearer {token}"))
        .multipart(form)
        .send()
        .await
        .unwrap_or_else(|e| panic!("POST {path}: {e}"));
    let status = res.status();
    let body: Value = res.json().await.unwrap_or(Value::Null);
    assert_eq!(status, 201, "POST {path}: {body}");
    body
}

fn file_part(name: &str, content: Vec<u8>) -> reqwest::multipart::Part {
    reqwest::multipart::Part::bytes(content).file_name(name.to_string())
}

/// A problem created on the server, in an IOI contest of its own.
pub struct Created {
    pub problem_id: i32,
    pub contest_id: i32,
}

/// Creates `problem` as an administrator does: the problem, its tests, the
/// manager uploaded as config blobs, its communication config, its stubs and
/// entry points, an IOI contest holding it and its subtasks.
pub async fn create(app: &E2eTestApp, problem: &Problem, token: &str) -> Created {
    let spec = &problem.spec;
    let statement = String::from_utf8(problem.read("statement.md")).expect("statement text");
    let res = app
        .post_with_token(
            "/api/v1/problems",
            &json!({
                "title": spec.title,
                "content": statement,
                "time_limit": spec.time_limit_ms,
                "memory_limit": spec.memory_limit_kb,
                "problem_type": if spec.protocol == "cms" {
                    "communication"
                } else {
                    "interactive"
                },
                "default_contest_type": "icpc",
                "checker_format": "exact",
                "is_public": true,
            }),
            token,
        )
        .await;
    assert_eq!(res.status, 201, "create {}: {}", spec.title, res.text);
    let problem_id = res.id();

    for index in 1..=spec.tests.count {
        let res = app
            .post_with_token(
                &format!("/api/v1/problems/{problem_id}/test-cases"),
                &json!({
                    "input": problem.input(index),
                    "expected_output": "",
                    "score": 100,
                    "is_sample": false,
                    "label": index.to_string(),
                }),
                token,
            )
            .await;
        assert_eq!(res.status, 201, "{} test {index}: {}", spec.title, res.text);
    }

    let mut sources = Vec::new();
    for file in &spec.manager {
        let name = basename(file);
        let form =
            reqwest::multipart::Form::new().part("file", file_part(&name, problem.read(file)));
        let body = upload(app, "/api/v1/config/upload", form, token).await;
        sources.push(json!({ "filename": name, "hash": body["content_hash"] }));
    }
    let mut config = json!({
        "num_processes": spec.processes,
        "communication_mode": spec.mode,
        "manager_language": "cpp",
        "manager_sources": sources,
        "manager_protocol": spec.protocol,
    });
    if let Some(limit) = spec.manager_time_limit_s {
        config["manager_time_limit_s"] = json!(limit);
    }
    let res = app
        .put_with_token(
            &format!("/api/v1/problems/{problem_id}/config/communication-evaluator/communication"),
            &json!({ "config": config }),
            token,
        )
        .await;
    assert_eq!(res.status, 200, "configure {}: {}", spec.title, res.text);

    for stub in &spec.stubs {
        let name = basename(&stub.file);
        let form = reqwest::multipart::Form::new()
            .part("file", file_part(&name, problem.read(&stub.file)))
            .text("language", stub.language.clone());
        upload(
            app,
            &format!("/api/v1/problems/{problem_id}/additional-files"),
            form,
            token,
        )
        .await;
    }
    if !spec.entry_points.is_empty() {
        let entry_points: serde_json::Map<String, Value> = spec
            .entry_points
            .iter()
            .map(|(language, file)| (language.clone(), json!({ "entry_point": file })))
            .collect();
        let res = app
            .put_with_token(
                &format!("/api/v1/problems/{problem_id}/config/standard-languages/entry-points"),
                &json!({ "config": entry_points }),
                token,
            )
            .await;
        assert_eq!(res.status, 200, "entry points {}: {}", spec.title, res.text);
    }

    let contest_id = app
        .create_typed_contest(token, &spec.title, "ioi", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, token)
        .await;
    if !spec.tests.subtasks.is_empty() {
        let subtasks: Vec<Value> = spec
            .tests
            .subtasks
            .iter()
            .map(|subtask| {
                let (first, last) = subtask
                    .tests
                    .split_once('-')
                    .and_then(|(a, b)| Some((a.parse::<usize>().ok()?, b.parse::<usize>().ok()?)))
                    .unwrap_or_else(|| panic!("subtask tests {:?}", subtask.tests));
                json!({
                    "name": subtask.name,
                    "scoring_method": "group_min",
                    "max_score": subtask.points,
                    "test_cases": (first..=last).map(|i| i.to_string()).collect::<Vec<_>>(),
                })
            })
            .collect();
        let res = app
            .put_with_token(
                &format!("/api/v1/contests/{contest_id}/problems/{problem_id}/config/ioi/task"),
                &json!({ "config": { "subtasks": subtasks } }),
                token,
            )
            .await;
        assert_eq!(res.status, 200, "subtasks {}: {}", spec.title, res.text);
    }
    Created {
        problem_id,
        contest_id,
    }
}

/// How many times each solution is judged: `COMM_CORPUS_RUNS`, or once.
pub fn runs() -> usize {
    std::env::var("COMM_CORPUS_RUNS")
        .ok()
        .map(|runs| runs.parse().expect("COMM_CORPUS_RUNS is a count"))
        .unwrap_or(1)
}

/// What judging one submission came to.
#[derive(Debug)]
pub struct Judged {
    pub status: String,
    pub verdict: String,
    /// The score as a percentage of the problem's full marks.
    pub score: Option<f64>,
    pub problem_failure: bool,
    /// The longest time any test case was charged, in ms.
    pub max_time_ms: Option<i64>,
    /// Every test case's result.
    pub rows: Vec<Value>,
    /// From submitting to the judged result.
    pub elapsed: Duration,
}

async fn judged(
    app: &E2eTestApp,
    id: i32,
    full_marks: f64,
    started: Instant,
    admin: &mut Admin,
) -> Judged {
    let deadline = Instant::now() + Duration::from_secs(1800);
    loop {
        let body = admin.get(app, &format!("/api/v1/submissions/{id}")).await;
        let status = body["status"].as_str().unwrap_or_default().to_string();
        if matches!(
            status.as_str(),
            "Judged" | "CompilationError" | "SystemError"
        ) {
            // The result shows its test cases a page at a time.
            let mut rows: Vec<Value> = body["result"]["test_case_results"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let pages = body["result"]["test_case_pagination"]["total_pages"]
                .as_u64()
                .unwrap_or(1);
            for page in 2..=pages {
                let more = admin
                    .get(app, &format!("/api/v1/submissions/{id}?page={page}"))
                    .await;
                rows.extend(
                    more["result"]["test_case_results"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default(),
                );
            }
            return Judged {
                // A submission that does not compile has no judged verdict:
                // its status says so.
                verdict: match status.as_str() {
                    "CompilationError" => "CompileError".to_string(),
                    _ => body["result"]["verdict"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                },
                score: body["result"]["score"]
                    .as_f64()
                    .map(|points| 100.0 * points / full_marks),
                problem_failure: body["result"]["error_code"].as_str() == Some("PROBLEM_FAILED"),
                max_time_ms: rows.iter().filter_map(|r| r["time_used"].as_i64()).max(),
                rows,
                elapsed: started.elapsed(),
                status,
            };
        }
        assert!(
            Instant::now() < deadline,
            "submission {id} is still {status}"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// A test case's stderr, as the failure detail shows it: its first lines,
/// bounded, or nothing when it has none.
fn stderr_detail(stderr: &Value) -> String {
    const MAX_CHARS: usize = 600;
    const MAX_LINES: usize = 8;
    let stderr = stderr.as_str().unwrap_or_default().trim();
    if stderr.is_empty() {
        return String::new();
    }
    let joined = stderr
        .lines()
        .take(MAX_LINES)
        .collect::<Vec<_>>()
        .join(" / ");
    let mut shown: String = joined.chars().take(MAX_CHARS).collect();
    if stderr.lines().count() > MAX_LINES || joined.chars().count() > MAX_CHARS {
        shown.push_str(" ...");
    }
    format!(" [stderr: {shown}]")
}

/// Whether `got` is the outcome `solution` names on `spec`'s problem.
fn matches(solution: &Solution, got: &Judged) -> bool {
    // A failure of the problem's own stands as a system error, which the
    // submission's status may carry too.
    let finished = got.status == "Judged"
        || (solution.verdict == "SystemError" && got.status == "SystemError")
        || got.status == "CompilationError";
    let score = solution
        .score
        .is_none_or(|score| got.score.is_some_and(|got| (got - score).abs() < 1e-6));
    finished
        && got.verdict == solution.verdict
        && got.problem_failure == solution.problem_failure
        && score
}

/// Which of a problem's solutions a test judges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rows {
    /// Those whose outcome any sandbox decides alike.
    Anywhere,
    /// Those whose outcome needs isolate's CPU time or memory limits.
    NeedingIsolate,
}

impl Rows {
    fn takes(self, solution: &Solution) -> bool {
        solution.isolate == (self == Rows::NeedingIsolate)
    }
}

/// Judges the `rows` solutions of the problem named `name` [`runs`] times,
/// all submissions in flight at once, on a server of its own, prints a row
/// per solution, and returns each outcome that differs from what its
/// solution names. A solution whose language's toolchain this host lacks is
/// left out and named on the mock sandbox, and fails on isolate.
pub async fn judge(name: &str, rows: Rows) -> Vec<String> {
    let problem = Problem::load(name);
    let spec = &problem.spec;
    if !spec.solutions.iter().any(|solution| rows.takes(solution)) {
        return Vec::new();
    }
    if rows == Rows::NeedingIsolate {
        require_real_sandbox();
    }
    let _one_at_a_time = ONE_PROBLEM_AT_A_TIME.lock().await;
    let app = app(workers_for(spec)).await;
    let app = &app;
    let mut admin = Admin::new(app, &format!("corpus_{}", name.replace('-', "_"))).await;
    let created = create(app, &problem, &admin.token).await;

    let mut mismatches_before = Vec::new();
    let mut submitted = Vec::new();
    for _ in 0..runs() {
        for solution in &spec.solutions {
            if !rows.takes(solution) {
                continue;
            }
            let missing = missing_tools(&solution.language);
            if !missing.is_empty() {
                // A run that judges every language fails on a row whose
                // toolchain the host lacks; elsewhere the row is named and
                // left out.
                let line = format!(
                    "{name} / {}: this host lacks {}",
                    solution.file,
                    missing.join(", ")
                );
                if every_language() {
                    mismatches_before.push(line);
                } else {
                    eprintln!("{line}, not judged here");
                }
                continue;
            }
            let source = String::from_utf8(problem.read(&solution.file)).expect("source text");
            let res = app
                .post_with_token(
                    &format!(
                        "/api/v1/contests/{}/problems/{}/submissions",
                        created.contest_id, created.problem_id
                    ),
                    &json!({
                        "files": [{ "filename": submitted_name(solution), "content": source }],
                        "language": solution.language,
                    }),
                    &admin.token,
                )
                .await;
            assert_eq!(res.status, 201, "submit {}: {}", solution.file, res.text);
            submitted.push((solution, res.id(), Instant::now()));
        }
    }

    let mut mismatches = mismatches_before;
    for (solution, id, started) in submitted {
        let got = judged(app, id, problem.full_marks(), started, &mut admin).await;
        let ok = matches(solution, &got);
        eprintln!(
            "{} {name} | {} | {} | {} {:?} | got {} {:?}{} | max {} ms | {:.1} s",
            if ok { "ok  " } else { "FAIL" },
            solution.file,
            solution.language,
            solution.verdict,
            solution.score,
            got.verdict,
            got.score,
            if got.problem_failure {
                " (problem failure)"
            } else {
                ""
            },
            got.max_time_ms.unwrap_or(-1),
            got.elapsed.as_secs_f64(),
        );
        if !ok {
            mismatches.push(format!(
                "{name} / {} [{}] ({}): expected {} {:?}{}, got {} {} {:?}{}: {}",
                solution.file,
                solution.language,
                solution.why,
                solution.verdict,
                solution.score,
                if solution.problem_failure {
                    " as the problem's failure"
                } else {
                    ""
                },
                got.status,
                got.verdict,
                got.score,
                if got.problem_failure {
                    " as the problem's failure"
                } else {
                    ""
                },
                got.rows
                    .iter()
                    .map(|r| format!(
                        "#{} {} {}ms: {}{}",
                        r["test_case_id"],
                        r["verdict"].as_str().unwrap_or_default(),
                        r["time_used"],
                        r["checker_output"]
                            .as_str()
                            .unwrap_or_default()
                            .lines()
                            .next()
                            .unwrap_or_default(),
                        stderr_detail(&r["stderr"]),
                    ))
                    .collect::<Vec<_>>()
                    .join("; "),
            ));
        }
    }
    mismatches
}

/// Two tests per problem directory. `judges` judges the solutions any
/// sandbox decides alike on the one `E2E_SANDBOX_BACKEND` selects: on the
/// mock sandbox the programs are real host processes, so interaction,
/// flushing, early exits, signals and wall time are real, and each step is
/// charged its own CPU time. `judges_on_isolate`, ignored elsewhere, judges
/// those whose outcome needs isolate's CPU time or memory limits; the
/// sandbox CI job runs it, and
/// `plugins/communication-evaluator/tests/run-on-isolate.sh` runs both.
mod problems {
    macro_rules! problems {
        ($($test:ident => $dir:literal,)+) => {
            $(
                mod $test {
                    use super::super::{Rows, judge};

                    #[tokio::test(flavor = "multi_thread")]
                    async fn judges() {
                        let mismatches = judge($dir, Rows::Anywhere).await;
                        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
                    }

                    #[tokio::test(flavor = "multi_thread")]
                    #[ignore = "judges on isolate; the sandbox CI job runs it"]
                    async fn judges_on_isolate() {
                        let mismatches = judge($dir, Rows::NeedingIsolate).await;
                        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
                    }
                }
            )+

            #[test]
            fn every_problem_directory_has_a_test() {
                let mut dirs: Vec<String> = std::fs::read_dir(super::corpus_dir())
                    .expect("the corpus directory")
                    .filter_map(|entry| entry.ok())
                    .filter(|entry| entry.path().join("problem.toml").is_file())
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect();
                dirs.sort();
                let mut tested = vec![$($dir.to_string()),+];
                tested.sort();
                assert_eq!(dirs, tested);
            }
        };
    }

    problems! {
        guess_adaptive => "guess-adaptive",
        mod_permutation => "mod-permutation",
        ping => "ping",
        ping_manager_crash => "ping-manager-crash",
        ping_manager_fragile => "ping-manager-fragile",
        ping_manager_killed => "ping-manager-killed",
        ping_manager_silent => "ping-manager-silent",
        ping_manager_spins => "ping-manager-spins",
        range_sums => "range-sums",
        relay_bits => "relay-bits",
        slow_reader => "slow-reader",
        treasure_tree => "treasure-tree",
        two_halves => "two-halves",
        xor_stream => "xor-stream",
    }
}
