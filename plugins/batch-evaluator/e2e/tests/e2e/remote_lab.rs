//! A worker in a school lab reaches the cloud across the internet: tens of
//! milliseconds each way, lost segments, resets, and outages of minutes. It
//! reaches Redis and its blob store across [`WorkerLinks`] the tests steer;
//! the server sits next to both. Whatever the link does, every submission is
//! judged once, to its true verdict, with one result per case.

use std::time::{Duration, Instant};

use sea_orm::{ConnectionTrait, DbBackend, Statement};

use crate::common::{CPP_SUM, E2eTestApp, WorkerLinks};

const CASES: usize = 10;

/// [`CPP_SUM`] that first spins for 100 ms, about what a sandboxed run
/// costs a judge however fast the program: a mock run is far shorter.
const CPP_SUM_100MS: &str = r#"
#include <chrono>
#include <iostream>
int main() {
    auto until = std::chrono::steady_clock::now() + std::chrono::milliseconds(100);
    while (std::chrono::steady_clock::now() < until) {}
    int n;
    std::cin >> n;
    long long sum = 0;
    for (int i = 0; i < n; i++) {
        int x;
        std::cin >> x;
        sum += x;
    }
    std::cout << sum << std::endl;
    return 0;
}
"#;

/// An admin and a problem of [`CASES`] cases [`CPP_SUM`] passes.
async fn problem(app: &E2eTestApp) -> (String, i32) {
    let admin = app.create_user_with_role("lab", "pass1234", "admin").await;
    let problem_id = app.create_problem(&admin, "Remote lab").await;
    for _ in 0..CASES {
        app.create_test_case(problem_id, &admin).await;
    }
    (admin, problem_id)
}

async fn one_i64(app: &E2eTestApp, sql: String) -> i64 {
    app.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap()
        .expect("a row")
        .try_get_by_index::<i64>(0)
        .unwrap()
}

/// Submission `id` judged once, accepted, with one result per case and no
/// system error on its judgement. Read from the database, so no token
/// outlives an outage it waits through.
async fn assert_judged_once(app: &E2eTestApp, id: i32) {
    let deadline = Instant::now() + Duration::from_secs(600);
    while one_i64(
        app,
        format!("SELECT COUNT(*) FROM submission WHERE id = {id} AND status = 'Judged'"),
    )
    .await
        == 0
    {
        assert!(Instant::now() < deadline, "submission {id} never judged");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let counts = |condition: &str| {
        format!("SELECT COUNT(*) FROM submission_judgement WHERE submission_id = {id}{condition}")
    };
    assert_eq!(one_i64(app, counts("")).await, 1, "judged once");
    assert_eq!(
        one_i64(app, counts(" AND verdict::text = 'Accepted'")).await,
        1,
        "accepted"
    );
    assert_eq!(
        one_i64(app, counts(" AND error_code IS NOT NULL")).await,
        0,
        "no system error stands or shows"
    );
    let (results, distinct) = (
        one_i64(
            app,
            format!("SELECT COUNT(*) FROM test_case_result WHERE submission_id = {id}"),
        )
        .await,
        one_i64(
            app,
            format!(
                "SELECT COUNT(DISTINCT test_case_id) FROM test_case_result WHERE submission_id = {id}"
            ),
        )
        .await,
    );
    assert_eq!(
        (results, distinct),
        (CASES as i64, CASES as i64),
        "one result per case"
    );
}

/// Submit, and wait until the worker has recorded at least one case of it:
/// judging is under way.
async fn submit_and_start(app: &E2eTestApp, admin: &str, problem_id: i32) -> i32 {
    let id = app
        .create_submission(problem_id, admin, "cpp", CPP_SUM)
        .await;
    let deadline = Instant::now() + Duration::from_secs(300);
    while one_i64(
        app,
        format!("SELECT COUNT(*) FROM test_case_result WHERE submission_id = {id}"),
    )
    .await
        == 0
    {
        assert!(Instant::now() < deadline, "judging of {id} never started");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    id
}

/// An 80 ms round trip with a stalled segment every so often, and every
/// connection reset in the middle of a submission: each is judged once.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_lossy_link_with_resets_judges_each_submission_once() {
    if std::env::var("E2E_SERVER_URL").is_ok() {
        return;
    }
    let app = E2eTestApp::start(crate::common::stack().remote_worker()).await;
    let (admin, problem_id) = problem(&app).await;
    let links: &WorkerLinks = app.worker_links();
    links.set_one_way_delay(Duration::from_millis(40));
    // A segment in 50 waits out a retransmission timeout.
    links.set_stalls(50, Duration::from_millis(300));

    for _ in 0..3 {
        let id = submit_and_start(&app, &admin, problem_id).await;
        links.reset();
        assert_judged_once(&app, id).await;
    }
}

/// How long a partition lasts: `E2E_PARTITION_SECS`, or past the claim
/// threshold, so another consumer could take what the worker holds.
fn partition_for() -> Duration {
    match std::env::var("E2E_PARTITION_SECS") {
        Ok(secs) => Duration::from_secs(secs.parse().expect("E2E_PARTITION_SECS is whole seconds")),
        Err(_) => WorkerLinks::TAKEOVER_AFTER + Duration::from_secs(5),
    }
}

/// The lab loses the cloud in the middle of a submission, for longer than
/// the claim threshold; the worker reconnects once the link heals and the
/// submission is judged once, with no system error. Run with
/// `E2E_PARTITION_SECS=180` for a three-minute outage.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "an outage of real time, CLAIM_IDLE or longer; run with --ignored"]
async fn a_partition_mid_submission_ends_in_one_judgement() {
    if std::env::var("E2E_SERVER_URL").is_ok() {
        return;
    }
    let app = E2eTestApp::start(crate::common::stack().remote_worker()).await;
    let (admin, problem_id) = problem(&app).await;
    let links = app.worker_links();
    links.set_one_way_delay(Duration::from_millis(40));

    let id = submit_and_start(&app, &admin, problem_id).await;
    links.partition();
    tokio::time::sleep(partition_for()).await;
    assert_eq!(
        one_i64(
            &app,
            format!("SELECT COUNT(*) FROM submission WHERE id = {id} AND status = 'SystemError'"),
        )
        .await,
        0,
        "an outage shows as judging in flight, not a system error"
    );
    links.heal();
    assert_judged_once(&app, id).await;
    // The worker took work again: a submission after the outage is judged.
    let after = app
        .create_submission(problem_id, &admin, "cpp", CPP_SUM)
        .await;
    assert_judged_once(&app, after).await;
}

/// Submit and wait for the verdict, reading the status straight from the
/// database, off the links.
async fn time_to_judged(app: &E2eTestApp, admin: &str, problem_id: i32) -> Duration {
    let start = Instant::now();
    let id = app
        .create_submission(problem_id, admin, "cpp", CPP_SUM)
        .await;
    loop {
        let judged = one_i64(
            app,
            format!("SELECT COUNT(*) FROM submission WHERE id = {id} AND status = 'Judged'"),
        )
        .await;
        if judged == 1 {
            let took = start.elapsed();
            assert_judged_once(app, id).await;
            return took;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// A problem of [`CASES`] cases whose data no worker has fetched: each case's
/// input and answer carry `salt`.
async fn fresh_problem(app: &E2eTestApp, admin: &str, salt: &str) -> i32 {
    let problem_id = app.create_problem(admin, &format!("Fresh {salt}")).await;
    for case in 0..CASES {
        let value = format!("{salt}{case:03}")
            .bytes()
            .map(u64::from)
            .sum::<u64>()
            + case as u64;
        app.create_test_case_with(
            problem_id,
            &format!("1\n{value}\n"),
            &format!("{value}\n"),
            10,
            false,
            admin,
        )
        .await;
    }
    problem_id
}

/// What a WAN round trip costs a submission of [`CASES`] cases, its compile
/// cached: with the cases' data in the worker's cache (warm) and not (cold),
/// next to the cloud and at an 80 ms round trip. Prints the numbers; asserts
/// nothing about time.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement; run with --ignored --nocapture"]
async fn measure_the_wan_cost_of_a_submission() {
    let app = E2eTestApp::start(crate::common::stack().remote_worker()).await;
    let (admin, warm_problem) = problem(&app).await;
    let links = app.worker_links();
    // The compile is cached and the warm problem's data fetched.
    time_to_judged(&app, &admin, warm_problem).await;
    let mut rows = Vec::new();
    for one_way_ms in [0u64, 40] {
        links.set_one_way_delay(Duration::from_millis(one_way_ms));
        let (mut warm, mut cold) = (Vec::new(), Vec::new());
        for run in 0..3 {
            warm.push(time_to_judged(&app, &admin, warm_problem).await);
            let fresh = fresh_problem(&app, &admin, &format!("{one_way_ms}-{run}-")).await;
            cold.push(time_to_judged(&app, &admin, fresh).await);
        }
        warm.sort();
        cold.sort();
        rows.push((one_way_ms * 2, warm[1], cold[1]));
    }
    // A backlog, as in a contest: six submissions at once, of a program whose
    // runs take what a sandboxed run takes.
    let mut backlog = Vec::new();
    for one_way_ms in [0u64, 40] {
        links.set_one_way_delay(Duration::from_millis(one_way_ms));
        let trips = (links.redis.round_trips(), links.database.round_trips());
        let start = Instant::now();
        let mut ids = Vec::new();
        for _ in 0..6 {
            ids.push(
                app.create_submission(warm_problem, &admin, "cpp", CPP_SUM_100MS)
                    .await,
            );
        }
        for id in ids {
            assert_judged_once(&app, id).await;
        }
        backlog.push(start.elapsed());
        println!(
            "backlog at {} ms RTT: {:.1} Redis and {:.1} database round trips per case",
            one_way_ms * 2,
            (links.redis.round_trips() - trips.0) as f64 / (6 * CASES) as f64,
            (links.database.round_trips() - trips.1) as f64 / (6 * CASES) as f64,
        );
    }
    let per_case = backlog[1].saturating_sub(backlog[0]) / (6 * CASES as u32);
    println!(
        "backlog of 100 ms runs: 6 x {CASES} cases {:?} next to the cloud, {:?} at 80 ms RTT; \
         {per_case:?} per case, {:.1} round trips per case",
        backlog[0],
        backlog[1],
        per_case.as_secs_f64() * 1000.0 / 80.0
    );
    let (_, near_warm, near_cold) = rows[0];
    let (rtt, far_warm, far_cold) = rows[1];
    for (label, near, far) in [("warm", near_warm, far_warm), ("cold", near_cold, far_cold)] {
        let per_case = far.saturating_sub(near) / CASES as u32;
        println!(
            "{label}: {CASES} cases {near:?} next to the cloud, {far:?} at {rtt} ms RTT; \
             {per_case:?} per case, {:.1} round trips per case",
            per_case.as_secs_f64() * 1000.0 / rtt as f64
        );
    }
}
