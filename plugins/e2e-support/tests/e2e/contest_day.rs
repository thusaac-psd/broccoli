use std::path::PathBuf;

use plugin_e2e_support::{E2eTestApp, SandboxBackend, require_real_sandbox, stack_with};
use stress_test::cli::AdminCreds;
use stress_test::scenarios::{PageRead, ScenarioSet};
use stress_test::workload::{Limits, Summary, WorkloadArgs, execute};

/// The plugins the contest day's identifiers name beyond the stack.
const DAY_PLUGINS: &[&str] = &["ioi", "communication-evaluator"];

/// The plugins the smoke day's identifiers name beyond the stack.
const SMOKE_PLUGINS: &[&str] = &["ioi"];

/// The arrivals a cut keeps: every solution of the day once, then more by
/// weight. A cut checks verdicts; the load test checks load.
const CUT_ARRIVALS: u64 = 75;

/// The seeds of the day's two cuts. Each draws its own arrivals by weight,
/// and CI judges them on two runners at once.
const FIRST_CUT: u64 = 20261201;
const SECOND_CUT: u64 = 20261202;

/// In-process workers judging at once.
const WORKERS: usize = 4;

fn scenario_dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("scenarios")
        .join(name)
}

/// The scenario is the contest day it describes: seven problems with 360
/// tests, two of them communication problems whose managers are uploaded
/// blobs their config names, two contests of 5,000 contestants each, bursts
/// at the start and in the last hour, a few hundred clarifications per
/// contest, and every contestant's open page polling what the web app polls.
#[test]
fn the_scenario_is_a_whole_contest_day() {
    let set = ScenarioSet::load(&scenario_dir("contest-day")).expect("the scenario loads");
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

    // A few hundred questions per contest, some answered for everyone and
    // more to the asker alone, and announcements.
    let clarifications = set
        .clarifications
        .expect("the scenario declares clarifications");
    assert!(clarifications.questions >= 200);
    assert!(clarifications.answered_publicly > 0.0 && clarifications.answered_privately > 0.0);
    assert!(clarifications.announcements > 0);
    // Every open page polls the clarifications, and some the scoreboard,
    // which every contest type of the day has a route for.
    assert!(!set.pages.is_empty());
    assert!(set.pages.iter().all(|page| {
        page.polls
            .iter()
            .any(|poll| poll.read == PageRead::Clarifications)
    }));
    assert!(set.pages.iter().any(|page| {
        page.polls
            .iter()
            .any(|poll| poll.read == PageRead::Scoreboard)
    }));
    for contest in set.contests {
        let contest_type = contest.contest_type.expect("each contest names its type");
        assert!(set.scoreboard(contest_type).is_some(), "{contest_type}");
    }
}

/// The batch day is the contest day without its communication problems: the
/// same batch problems, tests and solutions, contestants and arrivals. So
/// the day's cut already judges the batch day's problems and solutions, and no
/// test runs that second cut.
#[test]
fn the_batch_day_is_the_contest_day_without_its_communication_problems() {
    let day = ScenarioSet::load(&scenario_dir("contest-day")).expect("the day loads");
    let batch = ScenarioSet::load(&scenario_dir("contest-day-batch")).expect("the batch day loads");
    let batch_of_day: Vec<_> = day
        .problems
        .iter()
        .filter(|p| p.problem_type != Some("communication"))
        .collect();
    assert_eq!(batch.problems.len(), batch_of_day.len());
    for (a, b) in batch.problems.iter().zip(batch_of_day) {
        assert_eq!(
            (a.id, a.problem_type, a.tests),
            (b.id, b.problem_type, b.tests)
        );
        let ids = |set: &ScenarioSet, id| -> Vec<_> {
            set.solutions_of(id).iter().map(|c| c.id).collect()
        };
        assert_eq!(ids(&batch, a.id), ids(&day, b.id));
    }
    let contestants =
        |set: &ScenarioSet| -> Vec<u32> { set.contests.iter().map(|c| c.contestants).collect() };
    assert_eq!(contestants(&batch), contestants(&day));
    let (a, b) = (
        batch.arrivals.expect("arrivals"),
        day.arrivals.expect("arrivals"),
    );
    assert_eq!(a.total(), b.total());
    assert_eq!(batch.clarifications, day.clarifications);
    assert_eq!(batch.pages, day.pages);
}

/// The smoke day is small enough for a release check: a few hundred arrivals
/// of small tests.
#[test]
fn the_smoke_day_is_minutes_of_judging() {
    let set = ScenarioSet::load(&scenario_dir("smoke")).expect("the smoke day loads");
    let arrivals = set.arrivals.expect("the smoke day declares arrivals");
    assert!(arrivals.total() <= 300, "{} arrivals", arrivals.total());
    let largest = set
        .problems
        .iter()
        .flat_map(|p| p.tests)
        .map(|t| t.input.len())
        .max()
        .unwrap_or(0);
    assert!(largest < 100_000, "largest input {largest} bytes");
}

/// The verdicts the sandbox does not give reliably: the mock enforces only
/// a step's wall-clock limit, so a solution meant to exceed a limit may
/// finish on it, and one meant to finish may run out of wall time on a busy
/// machine.
fn unreliable() -> Vec<String> {
    match SandboxBackend::from_env() {
        SandboxBackend::Isolate => Vec::new(),
        _ => vec!["TimeLimitExceeded".into(), "MemoryLimitExceeded".into()],
    }
}

async fn run(scenario: &str, plugins: &[&str], seed: Option<u64>, limits: Limits) -> Summary {
    let app = E2eTestApp::start(
        stack_with(plugins)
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
        scenario: scenario_dir(scenario),
        time_scale: 0.0,
        seed,
        concurrency: 16,
        per_job_timeout: 300,
        keep_fixtures: false,
        out: None,
        limits,
        live_streams: false,
        announce_every: None,
    })
    .await
    .expect("the workload runs");
    app.judging_idle().await;
    assert!(
        summary.mismatched + summary.errors + summary.page_errors() == 0,
        "{} mismatched, {} errors, {} page read errors:\n{}",
        summary.mismatched,
        summary.errors,
        summary.page_errors(),
        summary.failures.join("\n")
    );
    summary
}

/// A cut of the day: a few contestants per contest and [`CUT_ARRIVALS`] of
/// the arrivals, drawn with `seed`.
async fn cut_of_the_day(seed: u64, unreliable: Vec<String>) {
    let summary = run(
        "contest-day",
        DAY_PLUGINS,
        Some(seed),
        Limits {
            max_contestants: Some(20),
            max_arrivals: Some(CUT_ARRIVALS),
            unreliable,
        },
    )
    .await;
    assert!(summary.submitted > 0 && summary.submitted <= CUT_ARRIVALS);
    assert_eq!(summary.viewers, 20);
    assert!(summary.clarifications_posted > 0);
}

/// On any sandbox, tolerating the verdicts it does not give reliably.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_cut_of_the_day_gets_every_expected_verdict() {
    cut_of_the_day(FIRST_CUT, unreliable()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_second_cut_of_the_day_gets_every_expected_verdict() {
    cut_of_the_day(SECOND_CUT, unreliable()).await;
}

/// The whole smoke day.
#[tokio::test(flavor = "multi_thread")]
async fn the_smoke_day_gets_every_expected_verdict() {
    let summary = run(
        "smoke",
        SMOKE_PLUGINS,
        None,
        Limits {
            max_contestants: None,
            max_arrivals: None,
            unreliable: unreliable(),
        },
    )
    .await;
    assert!(summary.submitted > 0);
}

/// The same cuts with every solution, time limits included, on isolate.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "judges on isolate; the sandbox CI job runs it"]
async fn the_first_cut_of_the_day_gets_every_expected_verdict_on_isolate() {
    require_real_sandbox();
    cut_of_the_day(FIRST_CUT, Vec::new()).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "judges on isolate; the sandbox CI job runs it"]
async fn the_second_cut_of_the_day_gets_every_expected_verdict_on_isolate() {
    require_real_sandbox();
    cut_of_the_day(SECOND_CUT, Vec::new()).await;
}
