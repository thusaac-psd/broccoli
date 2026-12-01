use std::collections::HashMap;

use tracing::info;

use crate::client::Client;
use crate::dto::{
    AddContestProblemRequest, ContestResponse, CreateContestRequest, CreateProblemRequest,
    CreateTestCaseRequest, RegistriesResponse,
};
use crate::error::{StressError, StressResult};
use crate::scenarios::Scenario;

#[derive(Debug, Clone)]
pub struct BootstrapState {
    pub contest_type: String,
    pub problem_type: String,
    pub contest_id: i32,
    pub problem_ids_by_scenario: HashMap<&'static str, i32>,
    pub owns_fixtures: bool,
}

#[derive(Debug, Clone, Default)]
pub struct BootstrapConfig {
    pub contest_type: Option<String>,
    pub problem_type: Option<String>,
}

impl BootstrapConfig {
    /// The run's overrides, else the types `scenario` is written for.
    pub fn for_scenario(
        scenario: &crate::scenarios::ScenarioSet,
        contest_type: Option<String>,
        problem_type: Option<String>,
    ) -> Self {
        Self {
            contest_type: contest_type.or(scenario.contest_type.map(str::to_string)),
            problem_type: problem_type.or(scenario.problem_type.map(str::to_string)),
        }
    }
}

pub async fn bootstrap(
    client: &Client,
    scenarios: &[Scenario],
    config: &BootstrapConfig,
) -> StressResult<BootstrapState> {
    let registries = client.list_registries().await?;
    let contest_type = resolve_contest_type(&registries, config.contest_type.as_deref())?;
    let problem_type = resolve_problem_type(&registries, config.problem_type.as_deref())?;
    let practice_type = resolve_practice_type(&registries, &contest_type)?;

    info!(
        contest_type = %contest_type,
        practice_type = %practice_type,
        problem_type = %problem_type,
        "stress-test bootstrap resolved registry types",
    );

    let contest = create_scratch_contest(client, &contest_type).await?;
    info!(contest_id = contest.id, "bootstrap created scratch contest",);

    let mut problem_ids_by_scenario = HashMap::with_capacity(scenarios.len());

    for (idx, scenario) in scenarios.iter().enumerate() {
        let req = build_create_problem_request(scenario, &practice_type, &problem_type);
        let problem = client.create_problem(&req).await?;

        let tc_req = CreateTestCaseRequest {
            input: scenario.test_input.to_string(),
            expected_output: scenario.test_expected_output.to_string(),
            score: 100,
            is_sample: false,
            position: None,
            description: None,
            label: None,
        };
        client.create_test_case(problem.id, &tc_req).await?;

        let attach_req = AddContestProblemRequest {
            problem_id: problem.id,
            label: contest_label(idx),
            position: None,
        };
        client
            .add_problem_to_contest(contest.id, &attach_req)
            .await?;

        info!(
            scenario_id = scenario.id,
            problem_id = problem.id,
            "bootstrap created problem + test case",
        );
        problem_ids_by_scenario.insert(scenario.id, problem.id);
    }

    Ok(BootstrapState {
        contest_type,
        problem_type,
        contest_id: contest.id,
        problem_ids_by_scenario,
        owns_fixtures: true,
    })
}

pub async fn load_existing_contest(
    client: &Client,
    contest_id: i32,
    problem_id: Option<i32>,
    scenarios: &[Scenario],
    config: &BootstrapConfig,
) -> StressResult<BootstrapState> {
    let contest = client.get_contest(contest_id).await?;
    let registries = if config.contest_type.is_some()
        || contest.contest_type.is_none()
        || config.problem_type.is_some()
    {
        Some(client.list_registries().await?)
    } else {
        None
    };
    let contest_type = match config.contest_type.as_deref() {
        Some(override_value) => resolve_contest_type(
            registries
                .as_ref()
                .expect("registries loaded when contest type override is set"),
            Some(override_value),
        )?,
        None => match contest.contest_type.clone() {
            Some(contest_type) => contest_type,
            None => resolve_contest_type(
                registries
                    .as_ref()
                    .expect("registries loaded when contest type is absent"),
                None,
            )?,
        },
    };
    let problem_type = match config.problem_type.as_deref() {
        Some(override_value) => resolve_problem_type(
            registries
                .as_ref()
                .expect("registries loaded when problem type override is set"),
            Some(override_value),
        )?,
        None => "existing".to_string(),
    };

    let mut problems = client.list_contest_problems(contest_id).await?;
    if let Some(problem_id) = problem_id {
        problems.retain(|p| p.problem_id == problem_id);
    }
    if problems.is_empty() {
        return Err(StressError::Other(anyhow::anyhow!(
            "contest {contest_id} has no attached problems matching the requested target"
        )));
    }

    let mut problem_ids_by_scenario = HashMap::with_capacity(scenarios.len());
    for (idx, scenario) in scenarios.iter().enumerate() {
        let problem = &problems[idx % problems.len()];
        problem_ids_by_scenario.insert(scenario.id, problem.problem_id);
    }

    info!(
        contest_id,
        contest_type = %contest_type,
        problem_count = problems.len(),
        "stress-test loaded existing contest target",
    );

    Ok(BootstrapState {
        contest_type,
        problem_type,
        contest_id,
        problem_ids_by_scenario,
        owns_fixtures: false,
    })
}

/// Create a scratch contest of `contest_type` that is open from a minute ago
/// for a day, on the server's clock ([`Client::server_now`]), so a host whose
/// clock runs ahead of the server's still gets a contest that has started.
pub(crate) async fn create_scratch_contest(
    client: &Client,
    contest_type: &str,
) -> StressResult<ContestResponse> {
    let now = client.server_now().await?;
    client
        .create_contest(&build_create_contest_request(contest_type, now))
        .await
}

pub(crate) fn build_create_contest_request(
    contest_type: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> CreateContestRequest {
    let suffix = now.timestamp();
    CreateContestRequest {
        title: format!("stress-test-{suffix}"),
        description: "Auto-created by broccoli-stress-test. \
                      Will be deleted after the run unless --keep-fixtures is set."
            .into(),
        activate_time: Some(Some(now - chrono::Duration::seconds(60))),
        start_time: now - chrono::Duration::seconds(60),
        end_time: now + chrono::Duration::hours(24),
        deactivate_time: Some(Some(now + chrono::Duration::hours(24))),
        is_public: false,
        submissions_visible: None,
        show_compile_output: None,
        show_participants_list: None,
        contest_type: contest_type.to_string(),
    }
}

pub(crate) fn contest_label(index: usize) -> String {
    const ALPHA: usize = (b'Z' - b'A' + 1) as usize;
    if index < ALPHA {
        ((b'A' + index as u8) as char).to_string()
    } else {
        format!("X{index}")
    }
}

/// The contest type a run judges under: the override if given, else the
/// first contest type (by name) the server lists as judging practice, since
/// a scenario's submissions are ordinary ones such a type judges.
pub(crate) fn resolve_contest_type(
    registries: &RegistriesResponse,
    override_value: Option<&str>,
) -> StressResult<String> {
    resolve_type(
        "contest_type",
        &registries.contest_types,
        override_value,
        Unnamed::FirstOf(&registries.practice_contest_types),
    )
}

/// The problem's default contest type: the contest's own when it judges
/// practice, else the first that does, since the server accepts only those.
pub(crate) fn resolve_practice_type(
    registries: &RegistriesResponse,
    contest_type: &str,
) -> StressResult<String> {
    if registries
        .practice_contest_types
        .iter()
        .any(|t| t == contest_type)
    {
        return Ok(contest_type.to_string());
    }
    resolve_type(
        "practice_contest_type",
        &registries.practice_contest_types,
        None,
        Unnamed::FirstOf(&registries.practice_contest_types),
    )
}

/// The problem type of the created problems: the override if given, else
/// the server's only problem type. With several and no override the run asks
/// for one: a problem type decides what a solution is, so no default is safe.
pub(crate) fn resolve_problem_type(
    registries: &RegistriesResponse,
    override_value: Option<&str>,
) -> StressResult<String> {
    resolve_type(
        "problem_type",
        &registries.problem_types,
        override_value,
        Unnamed::OnlyOne,
    )
}

/// What [`resolve_type`] picks when no type is named.
enum Unnamed<'a> {
    /// The first of these, by name.
    FirstOf(&'a [String]),
    /// The only registered type.
    OnlyOne,
}

/// The type to bootstrap with: the override (the run's or the scenario's) if
/// given and registered, else what `unnamed` picks from the server's
/// registries. Nothing here names a type: every one comes from the server or
/// the run.
fn resolve_type(
    label: &str,
    available: &[String],
    override_value: Option<&str>,
    unnamed: Unnamed<'_>,
) -> StressResult<String> {
    let flag = label.replace('_', "-");
    if let Some(requested) = override_value {
        if available.iter().any(|t| t == requested) {
            return Ok(requested.to_string());
        }
        return Err(StressError::Other(anyhow::anyhow!(
            "{label} `{requested}` is not registered on the server. \
             Available {label}s: [{}]. {}",
            available.join(", "),
            EMPTY_REGISTRIES_HINT,
        )));
    }

    let picked = match unnamed {
        Unnamed::FirstOf(candidates) => candidates.iter().min().cloned(),
        Unnamed::OnlyOne => match available {
            [only] => Some(only.clone()),
            [] => None,
            _ => {
                return Err(StressError::Other(anyhow::anyhow!(
                    "several {label}s are registered; pass --{flag} (or set `{label}` in \
                     the scenario) to choose one of: [{}]",
                    available.join(", "),
                )));
            }
        },
    };
    picked.ok_or_else(|| {
        StressError::Other(anyhow::anyhow!(
            "no {label} to choose on the server (registered: [{}]). {}",
            available.join(", "),
            EMPTY_REGISTRIES_HINT,
        ))
    })
}

const EMPTY_REGISTRIES_HINT: &str = "Enable plugins that provide the scenario's contest type, \
     problem type, languages and checker formats, then re-run the stress test.";

pub(crate) fn build_create_problem_request(
    scenario: &Scenario,
    contest_type: &str,
    problem_type: &str,
) -> CreateProblemRequest {
    let mut submission_format = HashMap::new();
    submission_format.insert(
        scenario.language.to_string(),
        scenario
            .files
            .iter()
            .map(|(name, _)| name.to_string())
            .collect(),
    );

    CreateProblemRequest {
        title: format!("stress-test:{}", scenario.id),
        content: format!(
            "Auto-created by broccoli-stress-test for scenario `{}`. \n\
             This problem will be deleted after the run unless --keep-fixtures is set.",
            scenario.id,
        ),
        time_limit: scenario.time_limit_ms,
        memory_limit: scenario.memory_limit_kb,
        problem_type: problem_type.to_string(),
        checker_format: Some(scenario.checker_format.to_string()),
        default_contest_type: contest_type.to_string(),
        show_test_details: None,
        is_public: None,
        submission_format: Some(submission_format),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{client_with_login, contest_json, problem_json, test_case_json};

    fn types(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    fn registries(
        contest_types: &[&str],
        practice: &[&str],
        problem_types: &[&str],
    ) -> RegistriesResponse {
        RegistriesResponse {
            problem_types: types(problem_types),
            checker_formats: vec![],
            default_checker_format: None,
            contest_types: types(contest_types),
            practice_contest_types: types(practice),
            languages: vec![],
            evaluators: vec![],
            contest_type_handlers: vec![],
            hooks: vec![],
        }
    }

    #[test]
    fn an_unnamed_contest_type_is_the_first_that_judges_practice() {
        let registries = registries(&["bracket", "beta", "alpha"], &["beta", "alpha"], &[]);
        assert_eq!(resolve_contest_type(&registries, None).unwrap(), "alpha");
    }

    #[test]
    fn a_named_contest_type_is_used() {
        let registries = registries(&["bracket", "alpha"], &["alpha"], &[]);
        assert_eq!(
            resolve_contest_type(&registries, Some("bracket")).unwrap(),
            "bracket"
        );
    }

    #[test]
    fn a_named_type_the_server_lacks_is_refused() {
        let registries = registries(&["alpha"], &["alpha"], &[]);
        let err = resolve_contest_type(&registries, Some("missing"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("not registered"), "{err}");
    }

    #[test]
    fn a_problem_defaults_to_a_contest_type_that_judges_practice() {
        let registries = registries(&["alpha", "beta"], &["alpha"], &[]);
        assert_eq!(
            resolve_practice_type(&registries, "alpha").unwrap(),
            "alpha"
        );
        assert_eq!(resolve_practice_type(&registries, "beta").unwrap(), "alpha");
    }

    #[test]
    fn the_only_problem_type_is_used() {
        let registries = registries(&[], &[], &["only"]);
        assert_eq!(resolve_problem_type(&registries, None).unwrap(), "only");
    }

    #[test]
    fn several_problem_types_need_a_named_one() {
        let registries = registries(&[], &[], &["problem-a", "problem-b"]);
        let error = resolve_problem_type(&registries, None)
            .unwrap_err()
            .to_string();
        assert!(error.contains("--problem-type"), "{error}");
        assert_eq!(
            resolve_problem_type(&registries, Some("problem-b")).unwrap(),
            "problem-b"
        );
    }

    use crate::scenarios::builtin_scenarios;
    use serde_json::{Value, json};
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    #[derive(Default)]
    struct CapturingMatcher {
        captured: std::sync::Mutex<Vec<Value>>,
    }

    impl CapturingMatcher {
        fn snapshot(&self) -> Vec<Value> {
            self.captured.lock().unwrap().clone()
        }
    }

    impl wiremock::Match for &CapturingMatcher {
        fn matches(&self, req: &Request) -> bool {
            if let Ok(parsed) = serde_json::from_slice::<Value>(&req.body) {
                self.captured.lock().unwrap().push(parsed);
            }
            true
        }
    }

    async fn mount_problem_creation_with_capture(
        server: &MockServer,
        capture: &'static CapturingMatcher,
    ) {
        Mock::given(method("POST"))
            .and(path("/api/v1/problems"))
            .and(capture)
            .respond_with(|req: &Request| {
                let body_len = req.body.len() as i32;
                let id = 1000 + body_len;
                let parsed: Value = serde_json::from_slice(&req.body).unwrap();
                let problem_type = parsed
                    .get("problem_type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("problem-a")
                    .to_string();
                let contest_type = parsed
                    .get("default_contest_type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("alpha")
                    .to_string();
                ResponseTemplate::new(201).set_body_json(problem_json(
                    id,
                    &problem_type,
                    "exact",
                    &contest_type,
                ))
            })
            .expect(9)
            .mount(server)
            .await;
    }

    async fn mount_test_case_creation(server: &MockServer) {
        Mock::given(method("POST"))
            .and(path_regex(r"^/api/v1/problems/\d+/test-cases$"))
            .respond_with(ResponseTemplate::new(201).set_body_json(test_case_json(1, 1, "1\n")))
            .expect(9)
            .mount(server)
            .await;
    }

    async fn mount_contest_creation(server: &MockServer, contest_id: i32, contest_type: &str) {
        Mock::given(method("POST"))
            .and(path("/api/v1/contests"))
            .respond_with(
                ResponseTemplate::new(201)
                    .set_body_json(contest_json(contest_id, Some(contest_type))),
            )
            .expect(1)
            .mount(server)
            .await;
    }

    async fn mount_contest_problem_attach(server: &MockServer, contest_id: i32) {
        Mock::given(method("POST"))
            .and(path(format!("/api/v1/contests/{contest_id}/problems")))
            .respond_with(|req: &Request| {
                let parsed: Value = serde_json::from_slice(&req.body).unwrap();
                let pid = parsed
                    .get("problem_id")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0) as i32;
                let label = parsed
                    .get("label")
                    .and_then(|v| v.as_str())
                    .unwrap_or("A")
                    .to_string();
                ResponseTemplate::new(201).set_body_json(json!({
                    "contest_id": 9001,
                    "problem_id": pid,
                    "label": label,
                    "position": 0,
                    "problem_title": "stress-test:x",
                }))
            })
            .expect(9)
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn happy_path_creates_one_problem_and_one_test_case_per_scenario() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "t").await;

        Mock::given(method("GET"))
            .and(path("/api/v1/plugins/registries"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "problem_types": ["problem-a"],
                "checker_formats": ["exact", "tokens-case-insensitive"],
                "default_checker_format": "lines",
                "contest_types": ["alpha"],
                "practice_contest_types": ["alpha"],
                "languages": [],
                "evaluators": [],
                "contest_type_handlers": [],
                "hooks": []
            })))
            .expect(1)
            .mount(&server)
            .await;

        mount_contest_creation(&server, 9001, "alpha").await;
        mount_contest_problem_attach(&server, 9001).await;
        let capture: &'static CapturingMatcher = Box::leak(Box::default());
        mount_problem_creation_with_capture(&server, capture).await;
        mount_test_case_creation(&server).await;

        let state = bootstrap(&client, builtin_scenarios(), &BootstrapConfig::default())
            .await
            .expect("bootstrap succeeds");

        assert_eq!(state.contest_type, "alpha");
        assert_eq!(state.problem_type, "problem-a");
        assert_eq!(state.contest_id, 9001);
        assert!(state.owns_fixtures);
        assert_eq!(state.problem_ids_by_scenario.len(), 9);
        for s in builtin_scenarios() {
            assert!(
                state.problem_ids_by_scenario.contains_key(s.id),
                "missing problem id for scenario `{}`",
                s.id
            );
        }

        let captured = capture.snapshot();
        assert_eq!(captured.len(), 9);

        for body in &captured {
            let title = body.get("title").and_then(|v| v.as_str()).unwrap();
            let scenario = builtin_scenarios()
                .iter()
                .find(|s| title == format!("stress-test:{}", s.id))
                .expect("captured request matches a known scenario");

            let fmt = body
                .get("submission_format")
                .expect("submission_format must be present");
            assert!(!fmt.is_null(), "submission_format must not be null");
            let lang_files = fmt
                .get(scenario.language)
                .unwrap_or_else(|| panic!("missing language `{}` for {}", scenario.language, title))
                .as_array()
                .expect("language entry must be array");
            let want_filenames: Vec<&str> = scenario.files.iter().map(|(n, _)| *n).collect();
            let got_filenames: Vec<&str> = lang_files.iter().map(|v| v.as_str().unwrap()).collect();
            assert_eq!(
                got_filenames, want_filenames,
                "filenames for scenario {}",
                scenario.id
            );

            assert_eq!(
                body.get("default_contest_type").unwrap().as_str().unwrap(),
                "alpha"
            );
            assert_eq!(
                body.get("problem_type").unwrap().as_str().unwrap(),
                "problem-a"
            );
            assert_eq!(
                body.get("checker_format").unwrap().as_str().unwrap(),
                scenario.checker_format
            );
        }
    }

    #[tokio::test]
    async fn cli_override_wins_over_first_entry_when_valid() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "t").await;

        Mock::given(method("GET"))
            .and(path("/api/v1/plugins/registries"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "problem_types": ["problem-a", "interactive"],
                "checker_formats": ["exact"],
                "default_checker_format": "lines",
                "contest_types": ["alpha", "beta"],
                "practice_contest_types": ["alpha"],
                "languages": [],
                "evaluators": [],
                "contest_type_handlers": [],
                "hooks": []
            })))
            .expect(1)
            .mount(&server)
            .await;

        mount_contest_creation(&server, 9002, "beta").await;
        mount_contest_problem_attach(&server, 9002).await;
        let capture: &'static CapturingMatcher = Box::leak(Box::default());
        mount_problem_creation_with_capture(&server, capture).await;
        mount_test_case_creation(&server).await;

        let state = bootstrap(
            &client,
            builtin_scenarios(),
            &BootstrapConfig {
                contest_type: Some("beta".into()),
                problem_type: Some("problem-a".into()),
            },
        )
        .await
        .expect("bootstrap succeeds with valid override");

        assert_eq!(state.contest_type, "beta");
        assert_eq!(state.problem_type, "problem-a");
        assert_eq!(state.contest_id, 9002);
        assert!(state.owns_fixtures);

        for body in capture.snapshot() {
            assert_eq!(
                body.get("default_contest_type").unwrap().as_str().unwrap(),
                "alpha",
                "`beta` judges no practice, so the problem defaults to one that does"
            );
        }
    }

    #[tokio::test]
    async fn override_not_in_registries_fails_with_helpful_message() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "t").await;

        Mock::given(method("GET"))
            .and(path("/api/v1/plugins/registries"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "problem_types": ["problem-a"],
                "checker_formats": ["exact"],
                "default_checker_format": "lines",
                "contest_types": ["alpha"],
                "practice_contest_types": ["alpha"],
                "languages": [],
                "evaluators": [],
                "contest_type_handlers": [],
                "hooks": []
            })))
            .expect(1)
            .mount(&server)
            .await;

        let err = bootstrap(
            &client,
            builtin_scenarios(),
            &BootstrapConfig {
                contest_type: Some("nonsense".into()),
                problem_type: None,
            },
        )
        .await
        .expect_err("must fail on unknown override");

        let msg = format!("{}", err);
        assert!(
            msg.contains("nonsense"),
            "error must name the bad override; got: {msg}"
        );
        assert!(
            msg.contains("alpha"),
            "error must list available types; got: {msg}"
        );
    }

    #[tokio::test]
    async fn existing_contest_loads_attached_problem_ids_without_owning_fixtures() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "t").await;

        Mock::given(method("GET"))
            .and(path("/api/v1/contests/42"))
            .respond_with(ResponseTemplate::new(200).set_body_json(contest_json(42, Some("alpha"))))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/contests/42/problems"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {
                    "contest_id": 42,
                    "problem_id": 101,
                    "label": "A",
                    "position": 0,
                    "problem_title": "signpost"
                },
                {
                    "contest_id": 42,
                    "problem_id": 102,
                    "label": "B",
                    "position": 1,
                    "problem_title": "other"
                }
            ])))
            .expect(1)
            .mount(&server)
            .await;

        let state = load_existing_contest(
            &client,
            42,
            Some(101),
            builtin_scenarios(),
            &BootstrapConfig::default(),
        )
        .await
        .expect("existing contest loads");

        assert_eq!(state.contest_id, 42);
        assert_eq!(state.contest_type, "alpha");
        assert_eq!(state.problem_type, "existing");
        assert!(!state.owns_fixtures);
        assert_eq!(
            state.problem_ids_by_scenario.len(),
            builtin_scenarios().len()
        );
        assert!(state.problem_ids_by_scenario.values().all(|id| *id == 101));
    }

    #[test]
    fn contest_label_uses_uppercase_letters_and_falls_back_for_overflow() {
        assert_eq!(contest_label(0), "A");
        assert_eq!(contest_label(1), "B");
        assert_eq!(contest_label(8), "I");
        assert_eq!(contest_label(25), "Z");
        assert_eq!(contest_label(26), "X26");
        assert_eq!(contest_label(99), "X99");
    }

    #[tokio::test]
    async fn empty_registries_fails_fast_with_canonical_fix_hint() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "t").await;

        Mock::given(method("GET"))
            .and(path("/api/v1/plugins/registries"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "problem_types": [],
                "checker_formats": [],
                "default_checker_format": "lines",
                "contest_types": [],
                "practice_contest_types": [],
                "languages": [],
                "evaluators": [],
                "contest_type_handlers": [],
                "hooks": []
            })))
            .expect(1)
            .mount(&server)
            .await;

        let err = bootstrap(&client, builtin_scenarios(), &BootstrapConfig::default())
            .await
            .expect_err("must fail on empty registries");

        let msg = format!("{}", err);
        assert!(
            msg.contains("Enable plugins"),
            "error message must say how to populate the registries; got: {msg}"
        );
        assert!(
            msg.contains("contest_type") || msg.contains("contest"),
            "error message must explain which type is missing; got: {msg}"
        );
    }
}
