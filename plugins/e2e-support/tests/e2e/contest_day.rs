use std::path::PathBuf;

use plugin_e2e_support::{E2eTestApp, SandboxBackend, require_real_sandbox, stack_with};
use stress_test::cli::AdminCreds;
use stress_test::scenarios::ScenarioSet;
use stress_test::workload::{Limits, Summary, WorkloadArgs, execute};

/// The plugins the scenario's identifiers name beyond the stack.
const ALSO: [&str; 2] = ["ioi", "communication-evaluator"];

/// In-process workers judging at once.
const WORKERS: usize = 4;

fn scenario_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scenarios/contest-day")
}

/// The scenario is the contest day it describes: seven problems with 360
/// tests, two of them communication problems whose managers are uploaded
/// blobs their config names, two contests of 5,000 contestants each, and
/// bursts at the start and in the last hour.
#[test]
fn the_scenario_is_a_whole_contest_day() {
    let set = ScenarioSet::load(&scenario_dir()).expect("the scenario loads");
    assert_eq!(set.problems.len(), 7);
    assert_eq!(
        set.problems.iter().map(|p| p.tests.len()).sum::<usize>(),
        360
    );
    let largest = set
        .problems
        .iter()
        .flat_map(|p| p.tests)
        .map(|t| t.input.len())
        .max()
        .unwrap_or(0);
    assert!(largest > 2_000_000, "largest input {largest} bytes");

    let communication: Vec<_> = set
        .problems
        .iter()
        .filter(|p| p.problem_type == Some("communication"))
        .collect();
    assert_eq!(communication.len(), 2);
    for problem in communication {
        assert!(
            !problem.uploads.is_empty(),
            "{} uploads its manager",
            problem.id
        );
        assert!(
            problem
                .configs
                .iter()
                .any(|c| c.value.to_string().contains("{{upload.manager}}")),
            "{} names its manager by its upload",
            problem.id
        );
    }

    assert_eq!(set.contests.len(), 2);
    assert!(set.contests.iter().all(|c| c.contestants == 5000));
    let arrivals = set.arrivals.expect("the scenario declares arrivals");
    let rate = |t: f64| {
        arrivals
            .phases
            .iter()
            .find(|p| t < p.until_s)
            .map(|p| p.rate)
    };
    let middle = rate(7200.0).expect("a middle phase");
    assert!(rate(0.0).expect("an opening phase") > middle);
    assert!(rate(arrivals.duration_s() - 1.0).expect("a last phase") > middle);
}

async fn run(limits: Limits) -> Summary {
    let app = E2eTestApp::start(
        stack_with(&ALSO)
            .workers(vec![E2eTestApp::platform_tools_dir(); WORKERS])
            .db_pool(64),
    )
    .await;
    let token = app
        .create_user_with_role("contest_day_admin", "contest-day-password", "admin")
        .await;
    let summary = execute(WorkloadArgs {
        url: app.base_url.clone(),
        admin: AdminCreds {
            admin_token: Some(token),
            admin_username: None,
            admin_password: None,
        },
        scenario: scenario_dir(),
        time_scale: 0.0,
        seed: None,
        concurrency: 16,
        per_job_timeout: 300,
        keep_fixtures: false,
        out: None,
        limits,
    })
    .await
    .expect("the workload runs");
    app.judging_idle().await;
    assert!(
        summary.mismatched + summary.errors == 0,
        "{} mismatched, {} errors:\n{}",
        summary.mismatched,
        summary.errors,
        summary.failures.join("\n")
    );
    summary
}

/// A cut of the day on any sandbox: a few contestants per contest and a few
/// hundred of the arrivals, without the solutions whose verdict needs a
/// sandbox that enforces limits.
#[tokio::test(flavor = "multi_thread")]
async fn a_cut_of_the_day_gets_every_expected_verdict() {
    let skip_expected = match SandboxBackend::from_env() {
        SandboxBackend::Isolate => Vec::new(),
        _ => vec!["TimeLimitExceeded".into(), "MemoryLimitExceeded".into()],
    };
    let summary = run(Limits {
        max_contestants: Some(20),
        max_arrivals: Some(300),
        skip_expected,
    })
    .await;
    assert!(summary.submitted > 0 && summary.submitted <= 300);
}

/// The same cut with every solution, time limits included, on isolate.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "judges on isolate; the sandbox CI job runs it"]
async fn a_cut_of_the_day_gets_every_expected_verdict_on_isolate() {
    require_real_sandbox();
    let summary = run(Limits {
        max_contestants: Some(20),
        max_arrivals: Some(300),
        skip_expected: Vec::new(),
    })
    .await;
    assert!(summary.submitted > 0 && summary.submitted <= 300);
}
