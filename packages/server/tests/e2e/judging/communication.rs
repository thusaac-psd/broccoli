//! The communication corpus: problems in the shape real contests use, each
//! judged end to end (server, worker, communication evaluator) with a correct
//! solution and the ways a submission goes wrong. Every case names the verdict
//! a contestant must see; none may end as a system error.
//!
//! Under the mock sandbox (`E2E_SANDBOX_BACKEND=mock`) the programs are real
//! host processes, so interaction, flushing, early exits, signals and wall
//! time are real; CPU time and memory limits are isolate's to enforce, so the
//! cases that need them run only on isolate:
//! `E2E_SANDBOX_BACKEND=isolate cargo test -p server --test e2e communication -- --include-ignored`.

use serde_json::{Value, json};

use crate::common::E2eTestApp;

/// How the contestants reach the manager.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The channels are the contestant's stdin and stdout.
    Redirect,
    /// The channels are FIFO paths passed as arguments.
    FifoArgs,
}

impl Mode {
    fn config(self) -> &'static str {
        match self {
            Self::Redirect => "redirect",
            Self::FifoArgs => "fifo_args",
        }
    }
}

/// A communication problem of the corpus.
pub struct Problem {
    pub title: &'static str,
    pub mode: Mode,
    pub num_processes: u32,
    /// The manager, in C++: argv holds, per contestant, the FIFO it writes to
    /// that contestant and the one it reads from; stdin is the test input; the
    /// first line of stdout is the score in [0, 1] and stderr the message.
    pub manager: &'static str,
    /// `cms`, or `testlib` for a testlib interactor.
    pub protocol: &'static str,
    /// Further manager sources (a header), by filename.
    pub manager_files: &'static [(&'static str, &'static str)],
    /// Files linked into every contestant's program (a grader or stub), by
    /// language.
    pub stubs: &'static [(&'static str, &'static str, &'static str)],
    /// Each test case's input.
    pub inputs: &'static [&'static str],
    pub time_limit_ms: i32,
    pub memory_limit_kb: i32,
    /// The manager's own time limit, when the problem sets one.
    pub manager_time_limit_s: Option<f64>,
}

/// One submission of the corpus and the outcome it must get.
pub struct Case {
    pub name: &'static str,
    pub language: &'static str,
    pub filename: &'static str,
    pub source: &'static str,
    pub verdict: &'static str,
    /// The submission's score, when the case pins it.
    pub score: Option<f64>,
    /// Whether the case needs a real sandbox's CPU or memory limits.
    pub needs_isolate: bool,
    /// Whether the outcome is the problem's own failure (a broken manager),
    /// which stands for staff to fix.
    pub problem_failure: bool,
}

/// Whether a judged submission's outcome is its problem's own failure.
fn problem_failure(body: &Value) -> bool {
    body["result"]["error_code"].as_str() == Some("PROBLEM_FAILED")
}

/// A problem created on a server, in an IOI contest of its own, which
/// records each case's fractional score.
pub struct Created {
    pub problem_id: i32,
    pub contest_id: i32,
}

async fn upload_blob(app: &E2eTestApp, filename: &str, content: &str, token: &str) -> String {
    let part = reqwest::multipart::Part::bytes(content.as_bytes().to_vec())
        .file_name(filename.to_string());
    let form = reqwest::multipart::Form::new().part("file", part);
    let res = app
        .client
        .post(format!("{}/api/v1/config/upload", app.base_url))
        .header("Authorization", format!("Bearer {token}"))
        .multipart(form)
        .send()
        .await
        .expect("upload a config blob");
    let status = res.status();
    let body: Value = res.json().await.expect("upload answer");
    assert_eq!(status, 201, "upload {filename}: {body}");
    body["content_hash"]
        .as_str()
        .expect("content hash")
        .to_string()
}

async fn upload_additional_file(
    app: &E2eTestApp,
    problem_id: i32,
    (language, filename, content): (&str, &str, &str),
    token: &str,
) {
    let part = reqwest::multipart::Part::bytes(content.as_bytes().to_vec())
        .file_name(filename.to_string());
    let form = reqwest::multipart::Form::new()
        .part("file", part)
        .text("language", language.to_string());
    let res = app
        .client
        .post(format!(
            "{}/api/v1/problems/{problem_id}/additional-files",
            app.base_url
        ))
        .header("Authorization", format!("Bearer {token}"))
        .multipart(form)
        .send()
        .await
        .expect("upload an additional file");
    let status = res.status();
    let text = res.text().await.unwrap_or_default();
    assert_eq!(status, 201, "additional file {filename}: {text}");
}

/// Creates `problem` on `app` as an administrator would: the problem, its test
/// cases, the manager uploaded as a blob, its communication config and its
/// stubs.
pub async fn create(app: &E2eTestApp, problem: &Problem, token: &str) -> Created {
    let res = app
        .post_with_token(
            "/api/v1/problems",
            &json!({
                "title": problem.title,
                "content": "Interact with the manager.",
                "time_limit": problem.time_limit_ms,
                "memory_limit": problem.memory_limit_kb,
                "problem_type": "communication",
                "default_contest_type": app.contest_type,
                "checker_format": "exact",
                "is_public": true,
            }),
            token,
        )
        .await;
    assert_eq!(res.status, 201, "create {}: {}", problem.title, res.text);
    let problem_id = res.id();
    for input in problem.inputs {
        app.create_test_case_with(problem_id, input, "", 100, false, token)
            .await;
    }
    let mut sources = vec![json!({
        "filename": "manager.cpp",
        "hash": upload_blob(app, "manager.cpp", problem.manager, token).await,
    })];
    for (filename, content) in problem.manager_files {
        sources.push(json!({
            "filename": filename,
            "hash": upload_blob(app, filename, content, token).await,
        }));
    }
    let res = app
        .put_with_token(
            &format!("/api/v1/problems/{problem_id}/config/communication-evaluator/communication"),
            &json!({ "config": {
                "num_processes": problem.num_processes,
                "communication_mode": problem.mode.config(),
                "manager_language": "cpp",
                "manager_sources": sources,
                "manager_protocol": problem.protocol,
                "manager_time_limit_s": problem.manager_time_limit_s.unwrap_or(30.0),
            }}),
            token,
        )
        .await;
    assert_eq!(res.status, 200, "configure {}: {}", problem.title, res.text);
    for stub in problem.stubs {
        upload_additional_file(app, problem_id, *stub, token).await;
    }
    let contest_id = app
        .create_typed_contest(token, problem.title, "ioi", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, token)
        .await;
    Created {
        problem_id,
        contest_id,
    }
}

/// What judging a submission came to.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub status: String,
    pub verdict: String,
    pub score: Option<f64>,
    pub body: Value,
}

pub async fn submit(app: &E2eTestApp, created: &Created, case: &Case, token: &str) -> i32 {
    let Created {
        problem_id,
        contest_id,
    } = created;
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest_id}/problems/{problem_id}/submissions"),
            &json!({
                "files": [{ "filename": case.filename, "content": case.source }],
                "language": case.language,
            }),
            token,
        )
        .await;
    assert_eq!(res.status, 201, "submit {}: {}", case.name, res.text);
    res.id()
}

/// An administrator of the corpus: signs in again whenever the token
/// lapses, since a corpus run outlives one.
pub struct Admin {
    pub username: &'static str,
    pub password: &'static str,
    pub token: String,
}

impl Admin {
    pub async fn new(app: &E2eTestApp, username: &'static str) -> Self {
        let password = "pass1234";
        let token = app.create_user_with_role(username, password, "admin").await;
        Self {
            username,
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
}

/// Waits for `submission_id` to finish judging.
pub async fn outcome(app: &E2eTestApp, submission_id: i32, admin: &mut Admin) -> Outcome {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(900);
    loop {
        let res = app
            .get_with_token(
                &format!("/api/v1/submissions/{submission_id}"),
                &admin.token,
            )
            .await;
        if res.status == 401 {
            admin.sign_in(app).await;
            continue;
        }
        assert_eq!(res.status, 200, "read submission: {}", res.text);
        let status = res.body["status"].as_str().unwrap_or_default();
        if matches!(status, "Judged" | "CompilationError" | "SystemError") {
            let body = res.body.clone();
            return Outcome {
                status: status.to_string(),
                verdict: body["result"]["verdict"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                score: body["result"]["score"].as_f64(),
                body,
            };
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "submission {submission_id} still {status}: {}",
            res.text
        );
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
}

/// Whether the in-process worker judges with the mock sandbox, where CPU and
/// memory limits are not enforced.
fn on_mock() -> bool {
    std::env::var("E2E_SANDBOX_BACKEND").is_ok_and(|b| b.eq_ignore_ascii_case("mock"))
        || (std::env::var("E2E_SANDBOX_BACKEND").is_err() && !cfg!(target_os = "linux"))
}

/// Judges every case of `problem` `runs` times, all submissions in flight at
/// once, and returns each mismatch with what was observed. A case that needs
/// a real sandbox is skipped on the mock.
pub async fn judge_corpus(
    app: &E2eTestApp,
    problem: &Problem,
    cases: &[Case],
    runs: usize,
    admin: &mut Admin,
) -> Vec<String> {
    let created = create(app, problem, &admin.token).await;
    let cases: Vec<&Case> = cases
        .iter()
        .filter(|case| !(case.needs_isolate && on_mock()))
        .collect();
    let mut submitted = Vec::new();
    for _ in 0..runs {
        for case in &cases {
            submitted.push((*case, submit(app, &created, case, &admin.token).await));
        }
    }
    let mut mismatches = Vec::new();
    let mut tally: std::collections::BTreeMap<&str, (usize, usize)> = Default::default();
    for (case, id) in submitted {
        let got = outcome(app, id, admin).await;
        let case_scores: Vec<f64> = got.body["result"]["test_case_results"]
            .as_array()
            // Each case weighs 100 points, so its recorded points are the
            // manager's score times 100.
            .map(|rows| {
                rows.iter()
                    .filter_map(|r| r["score"].as_f64())
                    .map(|points| points / 100.0)
                    .collect()
            })
            .unwrap_or_default();
        // A failure of the problem's own (a broken manager) stands as a
        // system error, which the submission's status may carry too.
        let finished = got.status == "Judged"
            || (case.verdict == "SystemError" && got.status == "SystemError");
        let ok = finished
            && got.verdict == case.verdict
            && case.problem_failure == problem_failure(&got.body)
            && case.score.is_none_or(|score| {
                !case_scores.is_empty() && case_scores.iter().all(|s| (s - score).abs() < 1e-6)
            });
        // On a real sandbox a case's time is the contestants' own CPU time,
        // never what they spent waiting on the manager.
        let within_time = on_mock()
            || got.body["result"]["test_case_results"]
                .as_array()
                .is_none_or(|rows| {
                    rows.iter()
                        .filter_map(|r| r["time_used"].as_i64())
                        .all(|ms| ms <= i64::from(problem.time_limit_ms) * 2)
                });
        let ok = ok && (case.verdict != "Accepted" || within_time);
        let entry = tally.entry(case.name).or_default();
        entry.0 += 1;
        if ok {
            entry.1 += 1;
        } else {
            let cases = &got.body["result"]["test_case_results"];
            mismatches.push(format!(
                "{} / {} [{}]: expected {} {:?}, got {} {} {:?}: {}",
                problem.title,
                case.name,
                case.language,
                case.verdict,
                case.score,
                got.status,
                got.verdict,
                got.score,
                cases
            ));
        }
    }
    for (name, (total, passed)) in tally {
        eprintln!("corpus {} / {name}: {passed}/{total}", problem.title);
    }
    mismatches
}

pub async fn corpus_app(workers: usize) -> E2eTestApp {
    E2eTestApp::spawn_with_workers(vec![E2eTestApp::platform_tools_dir(); workers]).await
}

/// How many times each case is judged: `COMM_CORPUS_RUNS`, or once.
pub fn runs() -> usize {
    std::env::var("COMM_CORPUS_RUNS")
        .ok()
        .and_then(|runs| runs.parse().ok())
        .unwrap_or(1)
}

pub mod broken;
pub mod guess;
pub mod interactor;
pub mod relay;
pub mod volume;
pub mod waiting;

/// Every problem of the corpus with its cases.
pub fn corpus() -> Vec<(&'static Problem, &'static [Case])> {
    vec![
        (&guess::PROBLEM, guess::CASES),
        (&interactor::PROBLEM, interactor::CASES),
        (&volume::PROBLEM, volume::CASES),
        (&relay::REDIRECT, relay::REDIRECT_CASES),
        (&relay::FIFO_ARGS, relay::FIFO_ARGS_CASES),
        (&waiting::PROBLEM, waiting::CASES),
        (&broken::CRASHES, broken::CASES),
        (&broken::SPINS, broken::SPINS_CASES),
        (&broken::NO_SCORE, broken::CASES),
    ]
}

/// The whole corpus on isolate, the cases that need its CPU and memory
/// limits included, every case judged `COMM_CORPUS_RUNS` times with all
/// submissions in flight at once over four workers:
/// `E2E_SANDBOX_BACKEND=isolate cargo test -p server --test e2e every_communication_problem_judges_on_isolate -- --ignored`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "judges real programs on isolate; set E2E_SANDBOX_BACKEND=isolate"]
async fn every_communication_problem_judges_on_isolate() {
    crate::common::require_real_sandbox();
    let app = corpus_app(4).await;
    let mut admin = Admin::new(&app, "comm_isolate_admin").await;
    let mut mismatches = Vec::new();
    for (problem, cases) in corpus() {
        mismatches.extend(judge_corpus(&app, problem, cases, runs(), &mut admin).await);
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}
