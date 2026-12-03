use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{Value, json};
use server::dispatcher::plugin_timer::{TimerConfig, tick_once};

use crate::common::{CPP_SUM, E2eTestApp};

/// CPP_SUM with every name changed, a comment added and the layout redone.
const CPP_SUM_DISGUISED: &str = r#"
#include <iostream>
// totally my own work
int main()
{
    int count;
    std::cin >> count;
    long long total = 0;
    for (int k = 0; k < count; k++)
    {
        int value;
        std::cin >> value;
        total += value;
    }
    std::cout << total << std::endl;
    return 0;
}
"#;

/// A different program for the same task.
const PYTHON_SUM: &str = "import sys\ndata = sys.stdin.read().split()\nn = int(data[0])\nprint(sum(map(int, data[1:1 + n])))\n";

const CPP_OTHER: &str = r#"
#include <cstdio>
#include <vector>
#include <algorithm>
using namespace std;
int main() {
    int n;
    if (scanf("%d", &n) != 1) return 0;
    vector<long long> v(n);
    for (auto &x : v) scanf("%lld", &x);
    sort(v.rbegin(), v.rend());
    long long acc = 0;
    while (!v.empty()) { acc += v.back(); v.pop_back(); }
    printf("%lld\n", acc);
}
"#;

fn base(contest_id: i32) -> String {
    format!("/api/v1/p/dolos/api/plugins/dolos/contests/{contest_id}")
}

/// Waits until no problem of the contest has a check queued or running.
async fn checks_finished(app: &E2eTestApp, contest_id: i32, token: &str) -> Value {
    // The e2e stack runs no timer loop: deliver the plugin's timers here. Each
    // delivery runs one problem and the work timer is due again at once, so a
    // bounded number of ticks is enough without waiting on the clock.
    let mut last = String::new();
    for _ in 0..40 {
        tick_once(app.state(), &TimerConfig::default())
            .await
            .expect("timer tick");
        let res = app
            .get_with_token(&format!("{}/overview", base(contest_id)), token)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let problems = res.body["data"]["problems"].as_array().unwrap().clone();
        if problems
            .iter()
            .all(|p| p["pending"] == false && !p["run_status"].is_null())
        {
            return res.body["data"].clone();
        }
        last = res.text;
    }
    panic!("checks did not finish: {last}");
}

/// Runs one statement against the stack's database; the rows it touched.
async fn sql(app: &E2eTestApp, statement: &str) -> u64 {
    app.db
        .execute_raw(Statement::from_string(DbBackend::Postgres, statement))
        .await
        .expect(statement)
        .rows_affected()
}

struct Setup {
    admin: String,
    contest_id: i32,
    problem_id: i32,
    contestant: String,
}

/// A contest with one problem and four contestants: two submit the same
/// program in disguise, two submit their own.
async fn setup(app: &E2eTestApp) -> Setup {
    let admin = app
        .create_user_with_role("dolos_admin", "password", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "Sum").await;
    app.create_test_case(problem_id, &admin).await;
    let contest_id = app
        .create_contest(&admin, "Integrity Cup", true, false)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    let mut tokens = Vec::new();
    for (name, language, code) in [
        ("alice", "cpp", CPP_SUM),
        ("bob", "cpp", CPP_SUM_DISGUISED),
        ("carol", "cpp", CPP_OTHER),
        ("dave", "python3", PYTHON_SUM),
    ] {
        let token = app.create_authenticated_user(name, "password").await;
        app.register_for_contest(contest_id, &token).await;
        app.create_contest_submission(contest_id, problem_id, &token, language, code)
            .await;
        tokens.push(token);
    }
    Setup {
        admin,
        contest_id,
        problem_id,
        contestant: tokens.remove(0),
    }
}

/// One click checks every problem: the disguised copy is flagged with its
/// matched regions, the independent solutions are not, and a review stays
/// with the two contestants through a re-check.
#[tokio::test(flavor = "multi_thread")]
async fn a_disguised_copy_is_flagged_and_its_review_survives_a_recheck() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let s = setup(&app).await;

    let res = app
        .post_with_token(
            &format!("{}/runs", base(s.contest_id)),
            &json!({}),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["data"]["queued"], 1);

    let overview = checks_finished(&app, s.contest_id, &s.admin).await;
    let problem = &overview["problems"][0];
    assert_eq!(problem["run_status"], "done", "{overview}");
    assert_eq!(problem["submissions"], 4);
    assert_eq!(problem["flagged"], 1, "{overview}");
    assert_eq!(problem["flagged_unreviewed"], 1);

    let res = app
        .get_with_token(
            &format!("{}/pairs?min_similarity=75&search=ALI", base(s.contest_id)),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let pairs = res.body["data"].as_array().unwrap();
    assert_eq!(pairs.len(), 1, "{}", res.text);
    let pair = &pairs[0];
    let names = [
        pair["left_username"].as_str(),
        pair["right_username"].as_str(),
    ];
    assert!(
        names.contains(&Some("alice")) && names.contains(&Some("bob")),
        "{pair}"
    );
    assert!(pair["similarity"].as_f64().unwrap() > 0.9, "{pair}");
    assert_eq!(pair["review"], "unreviewed");
    let pair_id = pair["id"].as_i64().unwrap();

    // The two contestants' own pairs, whatever their rank.
    let (left, right) = (
        pair["left_user"].as_i64().unwrap(),
        pair["right_user"].as_i64().unwrap(),
    );
    let res = app
        .get_with_token(
            &format!(
                "{}/pairs?user_id={left}&with_user_id={right}",
                base(s.contest_id)
            ),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let between = res.body["data"].as_array().unwrap();
    assert_eq!(between.len(), 1, "{}", res.text);
    assert_eq!(between[0]["id"], pair_id);

    let res = app
        .get_with_token(&format!("{}/pairs/{pair_id}", base(s.contest_id)), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let detail = &res.body["data"];
    assert!(
        detail["left"]["source"]
            .as_str()
            .unwrap()
            .contains("std::cin")
    );
    assert!(
        !detail["fragments"].as_array().unwrap().is_empty(),
        "{detail}"
    );

    // The Python solution is never paired with C++.
    let res = app
        .get_with_token(
            &format!("{}/pairs?min_similarity=0&search=dave", base(s.contest_id)),
            &s.admin,
        )
        .await;
    assert_eq!(
        res.body["data"].as_array().unwrap().len(),
        0,
        "{}",
        res.text
    );

    let res = app
        .post_with_token(
            &format!("{}/reviews", base(s.contest_id)),
            &json!({ "pair_ids": [pair_id], "status": "confirmed", "note": "same loop" }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["data"]["updated"], 1);

    let res = app
        .post_with_token(
            &format!("{}/runs", base(s.contest_id)),
            &json!({ "problem_ids": [s.problem_id] }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let overview = checks_finished(&app, s.contest_id, &s.admin).await;
    assert_eq!(overview["problems"][0]["confirmed"], 1, "{overview}");
    assert_eq!(overview["problems"][0]["flagged_unreviewed"], 0);

    let res = app
        .get_with_token(
            &format!("{}/pairs?review=confirmed", base(s.contest_id)),
            &s.admin,
        )
        .await;
    let pairs = res.body["data"].as_array().unwrap();
    assert_eq!(pairs.len(), 1, "{}", res.text);
    assert_ne!(
        pairs[0]["id"].as_i64().unwrap(),
        pair_id,
        "a re-check stores new pairs"
    );
    assert_eq!(pairs[0]["note"], "same loop");

    let res = app
        .get_with_token(&format!("{}/clusters", base(s.contest_id)), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let clusters = res.body["data"].as_array().unwrap();
    assert_eq!(clusters.len(), 1, "{}", res.text);
    assert_eq!(clusters[0]["members"].as_array().unwrap().len(), 2);
}

/// A queued run whose work timer is gone (the plugin was disabled mid-check,
/// or the timer spent its deliveries) is started by the periodic sweep.
#[tokio::test(flavor = "multi_thread")]
async fn the_sweep_restarts_a_queued_run_without_a_work_timer() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let s = setup(&app).await;

    let res = app
        .post_with_token(
            &format!("{}/runs", base(s.contest_id)),
            &json!({}),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let deleted = sql(
        &app,
        "DELETE FROM plugin_timer WHERE plugin_id = 'dolos' AND key = 'work'",
    )
    .await;
    assert_eq!(deleted, 1, "the check queued a work timer");
    let due = sql(
        &app,
        "UPDATE plugin_timer SET fire_at = now() - interval '1 second' \
         WHERE plugin_id = 'dolos' AND key = 'sweep'",
    )
    .await;
    assert_eq!(due, 1, "the sweep is scheduled");

    let overview = checks_finished(&app, s.contest_id, &s.admin).await;
    assert_eq!(overview["problems"][0]["run_status"], "done", "{overview}");
}

/// Contestants cannot read or start checks, and a check names only the
/// contest's own problems.
#[tokio::test(flavor = "multi_thread")]
async fn only_staff_check_and_only_the_contests_problems() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let s = setup(&app).await;

    for (method, path) in [("GET", "overview"), ("GET", "pairs"), ("POST", "runs")] {
        let url = format!("{}/{path}", base(s.contest_id));
        let res = if method == "GET" {
            app.get_with_token(&url, &s.contestant).await
        } else {
            app.post_with_token(&url, &json!({}), &s.contestant).await
        };
        assert_eq!(res.status, 403, "{method} {path}: {}", res.text);
    }

    let res = app
        .post_with_token(
            &format!("{}/runs", base(s.contest_id)),
            &json!({ "problem_ids": [s.problem_id + 1000] }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(
        res.body["code"], "dolos.PROBLEM_NOT_IN_CONTEST",
        "{}",
        res.text
    );

    let res = app
        .get_with_token(
            &format!("{}/pairs?review=guilty", base(s.contest_id)),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
}

/// The overview's `contest_ended`.
async fn contest_ended(app: &E2eTestApp, contest_id: i32, token: &str) -> Value {
    let res = app
        .get_with_token(&format!("{}/overview", base(contest_id)), token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body["data"]["contest_ended"].clone()
}

/// A contest has ended by its clock: a pause after its start moves its end
/// later, so a contest past its scheduled end that paused for longer than
/// that has not ended yet.
#[tokio::test(flavor = "multi_thread")]
async fn a_pause_moves_the_end_the_overview_reads() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let s = setup(&app).await;

    // Scheduled to end ten minutes ago.
    sql(
        &app,
        &format!(
            "UPDATE contest SET start_time = now() - interval '2 hours', \
               end_time = now() - interval '10 minutes' WHERE id = {}",
            s.contest_id
        ),
    )
    .await;
    assert_eq!(contest_ended(&app, s.contest_id, &s.admin).await, true);

    // Paused for half an hour after its start: it ends twenty minutes from now.
    sql(
        &app,
        &format!(
            "INSERT INTO contest_pause (contest_id, started_at, ended_at, reason) \
             VALUES ({}, date_trunc('milliseconds', now() - interval '90 minutes'), \
                     date_trunc('milliseconds', now() - interval '60 minutes'), '')",
            s.contest_id
        ),
    )
    .await;
    assert_eq!(contest_ended(&app, s.contest_id, &s.admin).await, false);
}

/// A contest runs until its latest starter has had the full length: one
/// contestant starting half an hour late keeps it from ending at its
/// scheduled end.
#[tokio::test(flavor = "multi_thread")]
async fn a_late_starter_keeps_the_contest_from_ending() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let s = setup(&app).await;
    sql(
        &app,
        &format!(
            "UPDATE contest SET start_time = now() - interval '2 hours', \
               end_time = now() - interval '10 minutes' WHERE id = {}",
            s.contest_id
        ),
    )
    .await;
    assert_eq!(contest_ended(&app, s.contest_id, &s.admin).await, true);

    sql(
        &app,
        &format!(
            "UPDATE contest_user SET start_offset_seconds = 1800 \
             WHERE contest_id = {} AND user_id = \
               (SELECT MIN(user_id) FROM contest_user WHERE contest_id = {0})",
            s.contest_id
        ),
    )
    .await;
    assert_eq!(contest_ended(&app, s.contest_id, &s.admin).await, false);
}
