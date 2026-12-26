use broccoli_server_sdk::permissions as perm;
use chrono::{Duration, TimeZone, Utc};
use common::{SubmissionStatus, Verdict};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::{Value, json};
use server::entity::{
    contest, plugin_storage, submission, submission_judgement, test_case_result, user,
};

use crate::common::{E2eTestApp, require_real_sandbox};

async fn seed_accepted_icpc_submission(
    app: &E2eTestApp,
    username: &str,
    problem_id: i32,
    contest_id: i32,
) -> i32 {
    let user_model = user::Entity::find()
        .filter(user::Column::Username.eq(username))
        .one(&app.db)
        .await
        .expect("query contestant")
        .expect("contestant should exist");
    let now = Utc::now();
    let submission = submission::ActiveModel {
        files: Set(json!([{ "filename": "main.cpp", "content": "int main() { return 0; }" }])),
        language: Set("cpp".into()),
        user_id: Set(user_model.id),
        problem_id: Set(problem_id),
        contest_id: Set(Some(contest_id)),
        contest_type: Set("icpc".into()),
        status: Set(SubmissionStatus::Judged),
        verdict: Set(Some(Verdict::Accepted)),
        score: Set(Some(1.0)),
        judge_epoch: Set(1),
        max_judge_epoch: Set(1),
        created_at: Set(now),
        judged_at: Set(Some(now)),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert ICPC submission");

    submission_judgement::ActiveModel {
        submission_id: Set(submission.id),
        version: Set(1),
        is_current: Set(true),
        is_finalized: Set(true),
        triggered_by_user_id: Set(None),
        status: Set(SubmissionStatus::Judged),
        verdict: Set(Some(Verdict::Accepted)),
        score: Set(Some(1.0)),
        judge_epoch: Set(1),
        created_at: Set(now),
        finalized_at: Set(Some(now)),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert ICPC judgement");

    plugin_storage::ActiveModel {
        plugin_id: Set("icpc".into()),
        collection: Set("default".into()),
        revision: Set(0),
        key: Set(format!(
            "standings:{contest_id}:{}:{problem_id}",
            user_model.id
        )),
        data: Set(json!(
            serde_json::to_string(&json!({
                "attempts": 1,
                "solved": true,
                "solve_time_ms": 60_000
            }))
            .unwrap()
        )),
        created_at: Set(now),
    }
    .insert(&app.db)
    .await
    .expect("insert ICPC standings state");

    submission.id
}

async fn user_id_by_username(app: &E2eTestApp, username: &str) -> i32 {
    user::Entity::find()
        .filter(user::Column::Username.eq(username))
        .one(&app.db)
        .await
        .expect("query contestant")
        .expect("contestant should exist")
        .id
}

async fn seed_current_icpc_submission(
    app: &E2eTestApp,
    user_id: i32,
    problem_id: i32,
    contest_id: i32,
    verdict: Verdict,
    created_at: chrono::DateTime<Utc>,
    version: i32,
) -> i32 {
    let accepted = verdict == Verdict::Accepted;
    let submission = submission::ActiveModel {
        files: Set(json!([{ "filename": "main.cpp", "content": "int main() { return 0; }" }])),
        language: Set("cpp".into()),
        user_id: Set(user_id),
        problem_id: Set(problem_id),
        contest_id: Set(Some(contest_id)),
        contest_type: Set("icpc".into()),
        status: Set(SubmissionStatus::Judged),
        verdict: Set(Some(verdict.clone())),
        score: Set(Some(if accepted { 1.0 } else { 0.0 })),
        judge_epoch: Set(version),
        max_judge_epoch: Set(version),
        created_at: Set(created_at),
        judged_at: Set(Some(Utc::now())),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert ICPC submission");

    submission_judgement::ActiveModel {
        submission_id: Set(submission.id),
        version: Set(version),
        is_current: Set(true),
        is_finalized: Set(true),
        triggered_by_user_id: Set(None),
        status: Set(SubmissionStatus::Judged),
        verdict: Set(Some(verdict)),
        score: Set(Some(if accepted { 1.0 } else { 0.0 })),
        judge_epoch: Set(version),
        created_at: Set(created_at),
        finalized_at: Set(Some(Utc::now())),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert ICPC judgement");

    submission.id
}

async fn seed_icpc_standings_state(
    app: &E2eTestApp,
    contest_id: i32,
    user_id: i32,
    problem_id: i32,
    attempts: i32,
    solved: bool,
    solve_time_ms: Option<i64>,
) {
    plugin_storage::ActiveModel {
        plugin_id: Set("icpc".into()),
        collection: Set("default".into()),
        revision: Set(0),
        key: Set(format!("standings:{contest_id}:{user_id}:{problem_id}")),
        data: Set(json!(
            serde_json::to_string(&json!({
                "attempts": attempts,
                "solved": solved,
                "solve_time_ms": solve_time_ms
            }))
            .unwrap()
        )),
        created_at: Set(Utc::now()),
    }
    .insert(&app.db)
    .await
    .expect("insert stale ICPC standings state");
}

#[tokio::test(flavor = "multi_thread")]
async fn icpc_contest_type_registered() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("icpc_admin1", "password", "admin")
        .await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC Contest 1", "icpc", true, true)
        .await;
    assert!(contest_id > 0, "Should successfully create an ICPC contest");
}

#[tokio::test(flavor = "multi_thread")]
async fn icpc_standings_reflects_judged_submission() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("icpc_admin3", "password", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("icpc_user3", "password")
        .await;

    let problem_id = app.create_problem(&admin, "ICPC Problem 3").await;

    let contest_id = app
        .create_typed_contest(&admin, "ICPC Contest 3", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant).await;

    seed_accepted_icpc_submission(&app, "icpc_user3", problem_id, contest_id).await;

    let standings_path = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/standings");
    let res = app.get_with_token(&standings_path, &contestant).await;
    assert_eq!(res.status, 200, "Standings request failed: {}", res.text);

    let rows = &res.body["rows"];
    assert!(rows.is_array(), "rows should be an array");
    let rows_arr = rows.as_array().unwrap();
    assert!(
        !rows_arr.is_empty(),
        "Standings should have at least one entry after a judged submission"
    );
    assert!(
        rows_arr[0]["username"].is_string(),
        "Row should have a username"
    );
}

// `standings_restriction` is the only enforcement point for
// `public_standings = false`: it drives the SQL `WHERE cu.user_id = $N` that
// removes every other team's row from the query entirely. This test registers
// two contestants and sets `public_standings: false` to make the row filter
// observable: a contestant must see only their own row, while an organizer
// (`contest:manage`) must see everyone's.
#[tokio::test(flavor = "multi_thread")]
async fn icpc_standings_private_restricts_each_contestant_to_their_own_row() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("icpc_priv_admin", "password", "admin")
        .await;
    let contestant_a = app
        .create_authenticated_user("icpc_priv_a", "password")
        .await;
    let contestant_b = app
        .create_authenticated_user("icpc_priv_b", "password")
        .await;

    let problem_id = app
        .create_problem(&admin, "ICPC Private Standings Problem")
        .await;

    let contest_id = app
        .create_typed_contest(&admin, "ICPC Private Standings Contest", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant_a).await;
    app.register_for_contest(contest_id, &contestant_b).await;

    let config_path = format!("/api/v1/contests/{contest_id}/config/icpc/contest");
    let config = app
        .put_with_token(
            &config_path,
            &json!({ "config": { "public_standings": false } }),
            &admin,
        )
        .await;
    assert_eq!(config.status, 200, "{}", config.text);
    app.set_enablement(&config_path, Some(true), &admin).await;
    seed_accepted_icpc_submission(&app, "icpc_priv_a", problem_id, contest_id).await;
    seed_accepted_icpc_submission(&app, "icpc_priv_b", problem_id, contest_id).await;

    let standings_path = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/standings");

    // Contestant A, mid-contest, private standings: must see ONLY their own row.
    let res_a = app.get_with_token(&standings_path, &contestant_a).await;
    assert_eq!(
        res_a.status, 200,
        "Standings request failed: {}",
        res_a.text
    );
    let rows_a = res_a.body["rows"]
        .as_array()
        .expect("rows should be an array");
    assert_eq!(
        rows_a.len(),
        1,
        "private standings should restrict a contestant to exactly their own row, got: {rows_a:?}"
    );
    assert_eq!(rows_a[0]["username"], "icpc_priv_a");

    // Contestant B: must likewise see only their own row, not A's.
    let res_b = app.get_with_token(&standings_path, &contestant_b).await;
    assert_eq!(
        res_b.status, 200,
        "Standings request failed: {}",
        res_b.text
    );
    let rows_b = res_b.body["rows"]
        .as_array()
        .expect("rows should be an array");
    assert_eq!(
        rows_b.len(),
        1,
        "private standings should restrict a contestant to exactly their own row, got: {rows_b:?}"
    );
    assert_eq!(rows_b[0]["username"], "icpc_priv_b");
    // A board of one row cannot place that row among the others: it carries
    // no rank rather than an invented first place.
    for row in rows_a.iter().chain(rows_b) {
        assert!(row["rank"].is_null(), "{row}");
    }
    assert_eq!(res_a.body["full_board"], false, "{}", res_a.text);

    // The organizer (`contest:manage`) always sees every row regardless of
    // `public_standings`.
    let res_admin = app.get_with_token(&standings_path, &admin).await;
    assert_eq!(
        res_admin.status, 200,
        "Standings request failed: {}",
        res_admin.text
    );
    let rows_admin = res_admin.body["rows"]
        .as_array()
        .expect("rows should be an array");
    assert_eq!(
        rows_admin.len(),
        2,
        "an organizer should see every contestant's row, got: {rows_admin:?}"
    );
    assert_eq!(res_admin.body["full_board"], true, "{}", res_admin.text);
}

// Companion to the test above: with `public_standings: true` explicitly set,
// the SAME two-contestant setup must show every row to every viewer -- proving
// the flag (not some other factor) is what differentiates the two outcomes.
#[tokio::test(flavor = "multi_thread")]
async fn icpc_standings_public_standings_true_shows_every_contestant_their_row() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("icpc_pub_admin", "password", "admin")
        .await;
    let contestant_a = app
        .create_authenticated_user("icpc_pub_a", "password")
        .await;
    let contestant_b = app
        .create_authenticated_user("icpc_pub_b", "password")
        .await;

    let problem_id = app
        .create_problem(&admin, "ICPC Public Standings Problem")
        .await;

    let contest_id = app
        .create_typed_contest(&admin, "ICPC Public Standings Contest", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant_a).await;
    app.register_for_contest(contest_id, &contestant_b).await;

    let config_path = format!("/api/v1/contests/{contest_id}/config/icpc/contest");
    let put_res = app
        .put_with_token(
            &config_path,
            &json!({
                "config": {
                    "public_standings": true
                }
            }),
            &admin,
        )
        .await;
    app.set_enablement(&config_path, Some(true), &admin).await;
    assert_eq!(
        put_res.status, 200,
        "Failed to set ICPC public_standings config: {}",
        put_res.text
    );

    seed_accepted_icpc_submission(&app, "icpc_pub_a", problem_id, contest_id).await;
    seed_accepted_icpc_submission(&app, "icpc_pub_b", problem_id, contest_id).await;

    let standings_path = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/standings");

    let res_a = app.get_with_token(&standings_path, &contestant_a).await;
    assert_eq!(
        res_a.status, 200,
        "Standings request failed: {}",
        res_a.text
    );
    let rows_a = res_a.body["rows"]
        .as_array()
        .expect("rows should be an array");
    assert_eq!(
        rows_a.len(),
        2,
        "public standings should show every contestant's row, got: {rows_a:?}"
    );
    let usernames: Vec<&str> = rows_a
        .iter()
        .map(|r| r["username"].as_str().unwrap())
        .collect();
    assert!(usernames.contains(&"icpc_pub_a"));
    assert!(usernames.contains(&"icpc_pub_b"));
}

#[tokio::test(flavor = "multi_thread")]
async fn icpc_standings_uses_current_judgements_instead_of_stale_storage() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("icpc_admin_rejudge1", "password", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("icpc_user_rejudge1", "password")
        .await;

    let problem_id = app.create_problem(&admin, "ICPC Rejudge Problem 1").await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC Rejudge Contest 1", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant).await;

    let user_id = user_id_by_username(&app, "icpc_user_rejudge1").await;
    let submitted_at = Utc.with_ymd_and_hms(2020, 1, 1, 0, 10, 0).unwrap();
    seed_current_icpc_submission(
        &app,
        user_id,
        problem_id,
        contest_id,
        Verdict::WrongAnswer,
        submitted_at,
        2,
    )
    .await;
    seed_icpc_standings_state(&app, contest_id, user_id, problem_id, 0, true, Some(60_000)).await;

    let standings_path = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/standings");
    let res = app.get_with_token(&standings_path, &admin).await;
    assert_eq!(res.status, 200, "Standings request failed: {}", res.text);

    let row = res.body["rows"]
        .as_array()
        .and_then(|rows| {
            rows.iter()
                .find(|row| row["username"].as_str() == Some("icpc_user_rejudge1"))
        })
        .expect("contestant row should exist");
    assert_eq!(row["solved"].as_i64(), Some(0), "{}", res.text);
    assert_eq!(
        row["problems"]["A"]["solved"].as_bool(),
        Some(false),
        "{}",
        res.text
    );
    assert_eq!(
        row["problems"]["A"]["attempts"].as_i64(),
        Some(1),
        "{}",
        res.text
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn icpc_standings_uses_submission_time_for_accept_penalty() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("icpc_admin_rejudge2", "password", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("icpc_user_rejudge2", "password")
        .await;

    let problem_id = app.create_problem(&admin, "ICPC Rejudge Problem 2").await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC Rejudge Contest 2", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant).await;

    let user_id = user_id_by_username(&app, "icpc_user_rejudge2").await;
    let contest_start = Utc.with_ymd_and_hms(2020, 1, 1, 0, 0, 0).unwrap();
    seed_current_icpc_submission(
        &app,
        user_id,
        problem_id,
        contest_id,
        Verdict::WrongAnswer,
        contest_start + Duration::minutes(3),
        1,
    )
    .await;
    seed_current_icpc_submission(
        &app,
        user_id,
        problem_id,
        contest_id,
        Verdict::Accepted,
        contest_start + Duration::minutes(10),
        1,
    )
    .await;
    seed_icpc_standings_state(&app, contest_id, user_id, problem_id, 0, true, Some(60_000)).await;

    let standings_path = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/standings");
    let res = app.get_with_token(&standings_path, &admin).await;
    assert_eq!(res.status, 200, "Standings request failed: {}", res.text);

    let row = res.body["rows"]
        .as_array()
        .and_then(|rows| {
            rows.iter()
                .find(|row| row["username"].as_str() == Some("icpc_user_rejudge2"))
        })
        .expect("contestant row should exist");
    assert_eq!(row["solved"].as_i64(), Some(1), "{}", res.text);
    assert_eq!(row["penalty"].as_i64(), Some(30), "{}", res.text);
    assert_eq!(
        row["problems"]["A"]["time"].as_i64(),
        Some(10),
        "{}",
        res.text
    );
    assert_eq!(
        row["problems"]["A"]["attempts"].as_i64(),
        Some(1),
        "{}",
        res.text
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn icpc_contest_info_returns_metadata() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("icpc_admin4", "password", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("icpc_user4", "password")
        .await;

    let contest_id = app
        .create_typed_contest(&admin, "ICPC Contest 4", "icpc", true, true)
        .await;
    app.register_for_contest(contest_id, &contestant).await;

    let info_path = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/info");
    let res = app.get_with_token(&info_path, &contestant).await;
    assert_eq!(res.status, 200, "Contest info request failed: {}", res.text);
    assert!(
        res.body["penalty_minutes"].is_number(),
        "penalty_minutes should be present: {}",
        res.text
    );
}

/// `/info` reports the freeze the board applies: a round shorter than twice
/// the default freeze that never saved one has none, so the organizer's menu
/// offers no results presentation for it.
#[tokio::test(flavor = "multi_thread")]
async fn icpc_contest_info_reports_the_freeze_the_board_applies() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_admin_short", "password", "admin")
        .await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC short round", "icpc", true, true)
        .await;
    let info_path = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/info");

    let res = app.get_with_token(&info_path, &admin).await;
    assert_eq!(
        res.body["freeze_minutes"].as_i64(),
        Some(60),
        "{}",
        res.text
    );

    let now = Utc::now();
    let mut short: contest::ActiveModel = contest::Entity::find_by_id(contest_id)
        .one(&app.db)
        .await
        .expect("query contest")
        .expect("contest should exist")
        .into();
    short.start_time = Set(now - Duration::minutes(10));
    short.end_time = Set(now + Duration::minutes(80));
    short
        .update(&app.db)
        .await
        .expect("make it a 90-minute round");

    let res = app.get_with_token(&info_path, &admin).await;
    assert_eq!(res.body["freeze_minutes"].as_i64(), Some(0), "{}", res.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn icpc_config_penalty_minutes() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("icpc_admin5", "password", "admin")
        .await;

    let contest_id = app
        .create_typed_contest(&admin, "ICPC Contest 5", "icpc", true, true)
        .await;

    let config_path = format!("/api/v1/contests/{contest_id}/config/icpc/contest");
    let put_res = app
        .put_with_token(
            &config_path,
            &json!({
                "config": {
                    "penalty_minutes": 30,
                    "count_compile_error": true,
                    "show_test_details": true
                }
            }),
            &admin,
        )
        .await;
    app.set_enablement(&config_path, Some(true), &admin).await;
    assert_eq!(
        put_res.status, 200,
        "Failed to set ICPC contest config: {}",
        put_res.text
    );

    let get_res = app.get_with_token(&config_path, &admin).await;
    assert_eq!(
        get_res.status, 200,
        "Failed to get ICPC contest config: {}",
        get_res.text
    );
    assert_eq!(get_res.body["config"]["penalty_minutes"].as_u64(), Some(30));
    assert_eq!(
        get_res.body["config"]["count_compile_error"].as_bool(),
        Some(true)
    );
    assert_eq!(
        get_res.body["config"]["show_test_details"].as_bool(),
        Some(true)
    );
}

/// Configures `contest_id` with public standings and a 4-minute freeze, and
/// moves it 8 minutes into a 10-minute contest, so the freeze window (the
/// final 4 minutes) opened 2 minutes ago and the contest is still running.
/// Returns the contest's start time. Public standings keep the redaction
/// under test purely the freeze, not the private-standings rule that shares
/// `must_hide_other_submission`.
async fn open_icpc_freeze_window(
    app: &E2eTestApp,
    contest_id: i32,
    admin: &str,
) -> chrono::DateTime<Utc> {
    let config_path = format!("/api/v1/contests/{contest_id}/config/icpc/contest");
    let put_res = app
        .put_with_token(
            &config_path,
            &json!({
                "config": { "public_standings": true, "freeze_minutes": 4, "show_test_details": true }
            }),
            admin,
        )
        .await;
    app.set_enablement(&config_path, Some(true), admin).await;
    assert_eq!(
        put_res.status, 200,
        "Failed to set ICPC freeze config: {}",
        put_res.text
    );

    let now = Utc::now();
    let start_time = now - Duration::minutes(8);
    let contest_model = contest::Entity::find_by_id(contest_id)
        .one(&app.db)
        .await
        .expect("query contest")
        .expect("contest should exist");
    let mut contest_active: contest::ActiveModel = contest_model.into();
    contest_active.start_time = Set(start_time);
    contest_active.end_time = Set(now + Duration::minutes(2));
    contest_active.activate_time = Set(Some(start_time));
    contest_active
        .update(&app.db)
        .await
        .expect("advance contest into its freeze window");
    start_time
}

// While an ICPC contest runs without `show_test_details`, a team judged one
// test at a time must not learn which test it failed from how many rows have
// arrived: its submission and its judgement carry no test case rows and no
// row count. Organisers still see every row.
#[tokio::test(flavor = "multi_thread")]
async fn a_running_contest_hides_a_teams_test_case_rows_and_their_count() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_rows_admin", "password", "admin")
        .await;
    let team = app
        .create_authenticated_user("icpc_rows_team", "password")
        .await;
    let problem_id = app.create_problem(&admin, "ICPC Rows Problem").await;
    app.create_test_case(problem_id, &admin).await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC Rows Contest", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &team).await;
    let config_path = format!("/api/v1/contests/{contest_id}/config/icpc/contest");
    let put_res = app
        .put_with_token(
            &config_path,
            &json!({
                "config": { "public_standings": true, "freeze_minutes": 0 }
            }),
            &admin,
        )
        .await;
    app.set_enablement(&config_path, Some(true), &admin).await;
    assert_eq!(put_res.status, 200, "{}", put_res.text);

    let now = Utc::now();
    let start_time = now - Duration::minutes(8);
    let mut contest_active: contest::ActiveModel = contest::Entity::find_by_id(contest_id)
        .one(&app.db)
        .await
        .expect("query contest")
        .expect("contest should exist")
        .into();
    contest_active.start_time = Set(start_time);
    contest_active.end_time = Set(now + Duration::minutes(2));
    contest_active.activate_time = Set(Some(start_time));
    contest_active
        .update(&app.db)
        .await
        .expect("start the contest");

    let team_id = user_id_by_username(&app, "icpc_rows_team").await;
    let submitted_at = start_time + Duration::minutes(7);
    let sub_id = submission::ActiveModel {
        files: Set(json!([{ "filename": "main.cpp", "content": "int main() {}" }])),
        language: Set("cpp".into()),
        user_id: Set(team_id),
        problem_id: Set(problem_id),
        contest_id: Set(Some(contest_id)),
        contest_type: Set("icpc".into()),
        status: Set(SubmissionStatus::Running),
        judge_epoch: Set(1),
        max_judge_epoch: Set(1),
        created_at: Set(submitted_at),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert running ICPC submission")
    .id;
    let judgement = submission_judgement::ActiveModel {
        submission_id: Set(sub_id),
        version: Set(1),
        is_current: Set(true),
        is_finalized: Set(false),
        triggered_by_user_id: Set(None),
        status: Set(SubmissionStatus::Running),
        judge_epoch: Set(1),
        created_at: Set(submitted_at),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert running ICPC judgement");
    // Two tests judged so far, the second one failed.
    for verdict in [Verdict::Accepted, Verdict::WrongAnswer] {
        test_case_result::ActiveModel {
            submission_id: Set(sub_id),
            judgement_id: Set(judgement.id),
            judge_epoch: Set(judgement.judge_epoch),
            test_case_id: Set(None),
            verdict: Set(verdict),
            score: Set(0.0),
            time_used: Set(Some(10)),
            memory_used: Set(Some(1024)),
            created_at: Set(submitted_at),
            ..Default::default()
        }
        .insert(&app.db)
        .await
        .expect("insert test case result");
    }

    let sub_path = format!("/api/v1/submissions/{sub_id}");
    let judgement_path = format!("{sub_path}/judgements/{}", judgement.id);

    let organizer = app.get_with_token(&sub_path, &admin).await;
    assert_eq!(organizer.status, 200, "{}", organizer.text);
    assert_eq!(
        organizer.body["result"]["test_case_results"]
            .as_array()
            .map(Vec::len),
        Some(2),
        "organisers see every row: {}",
        organizer.text
    );

    let own = app.get_with_token(&sub_path, &team).await;
    assert_eq!(own.status, 200, "{}", own.text);
    assert_eq!(
        own.body["result"]["test_case_results"],
        json!([]),
        "{}",
        own.text
    );
    assert!(
        own.body["result"]["test_case_pagination"].is_null(),
        "{}",
        own.text
    );

    let own_judgement = app.get_with_token(&judgement_path, &team).await;
    assert_eq!(own_judgement.status, 200, "{}", own_judgement.text);
    assert_eq!(
        own_judgement.body["test_case_results"],
        json!([]),
        "{}",
        own_judgement.text
    );
    assert!(
        own_judgement.body["test_case_pagination"].is_null(),
        "{}",
        own_judgement.text
    );
}

// Pins the ICPC scoreboard freeze end to end: the redaction it depends on is
// authored by the `icpc` plugin's own `decide_visibility` export (see
// `plugins/icpc/src/lib.rs::decide_visibility_decisions`), reached through
// the generic `GET /api/v1/submissions/{id}` handler rather than a
// plugin-specific endpoint. Before this test, the entire evidence base for
// this contest-integrity feature was 2 unit tests exercising the plugin in
// isolation against a mocked host - nothing proved the mechanism was even
// wired up behind a real HTTP handler with a real registered plugin. Mirrors
// the shape of `ioi_feedback_filter_redacts_judgement_history`.
#[tokio::test(flavor = "multi_thread")]
async fn icpc_scoreboard_freeze_redacts_peer_submission_but_not_owner_or_organizer() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("icpc_freeze_admin", "password", "admin")
        .await;
    let contestant_a = app
        .create_authenticated_user("icpc_freeze_a", "password")
        .await;
    let contestant_b = app
        .create_authenticated_user("icpc_freeze_b", "password")
        .await;
    // Holds `contest:manage` WITHOUT `submission:view_all` - unlike
    // `admin` above, which holds BOTH and so cannot isolate which permission
    // a bypass actually checks. A plausible problem-setter/judge role.
    let manage_only = app
        .create_user_with_permissions(
            "icpc_freeze_manage_only",
            "password",
            &[perm::CONTEST_MANAGE],
        )
        .await;

    let problem_id = app.create_problem(&admin, "ICPC Freeze Problem").await;
    app.create_test_case(problem_id, &admin).await;

    let contest_id = app
        .create_typed_contest(&admin, "ICPC Freeze Contest", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant_a).await;
    app.register_for_contest(contest_id, &contestant_b).await;
    // Host-level reachability for a non-owner, non-`submission:view_all`
    // viewer requires contest participation when `submissions_visible` is
    // true (see `visibility::host_rules::decide_submission`) - `contest:manage`
    // alone does not grant it. Without this, the request 404s before the
    // plugin's decision is ever consulted, and the assertions below would
    // not exercise the plugin's `CONTEST_MANAGE` branch.
    app.register_for_contest(contest_id, &manage_only).await;

    let start_time = open_icpc_freeze_window(&app, contest_id, &admin).await;

    let user_b = user::Entity::find()
        .filter(user::Column::Username.eq("icpc_freeze_b"))
        .one(&app.db)
        .await
        .expect("query contestant B")
        .expect("contestant B should exist");

    // Submitted 7 minutes after contest start: past the freeze start (6
    // minutes in, i.e. duration 10 - freeze 4) and before "now" (8 minutes
    // in), so it is a genuinely past submission sitting inside the window.
    let submitted_at = start_time + Duration::minutes(7);
    let submission_model = submission::ActiveModel {
        files: Set(json!([{ "filename": "main.cpp", "content": "int main() { return 0; }" }])),
        language: Set("cpp".into()),
        user_id: Set(user_b.id),
        problem_id: Set(problem_id),
        contest_id: Set(Some(contest_id)),
        contest_type: Set("icpc".into()),
        status: Set(SubmissionStatus::Judged),
        verdict: Set(Some(Verdict::Accepted)),
        score: Set(Some(1.0)),
        time_used: Set(Some(123)),
        memory_used: Set(Some(4096)),
        judge_epoch: Set(1),
        max_judge_epoch: Set(1),
        created_at: Set(submitted_at),
        judged_at: Set(Some(submitted_at)),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert frozen ICPC submission");
    let sub_id = submission_model.id;

    let judgement_model = submission_judgement::ActiveModel {
        submission_id: Set(sub_id),
        version: Set(1),
        is_current: Set(true),
        is_finalized: Set(true),
        triggered_by_user_id: Set(None),
        status: Set(SubmissionStatus::Judged),
        verdict: Set(Some(Verdict::Accepted)),
        score: Set(Some(1.0)),
        time_used: Set(Some(123)),
        memory_used: Set(Some(4096)),
        judge_epoch: Set(1),
        created_at: Set(submitted_at),
        finalized_at: Set(Some(submitted_at)),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert frozen ICPC judgement");

    // A non-empty test_case_results so the peer/owner distinction on this
    // field ([] vs non-empty) is meaningful rather than a no-op.
    test_case_result::ActiveModel {
        submission_id: Set(sub_id),
        judgement_id: Set(judgement_model.id),
        judge_epoch: Set(judgement_model.judge_epoch),
        test_case_id: Set(None),
        verdict: Set(Verdict::Accepted),
        score: Set(1.0),
        time_used: Set(Some(123)),
        memory_used: Set(Some(4096)),
        created_at: Set(submitted_at),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert frozen ICPC test case result");

    let sub_path = format!("/api/v1/submissions/{sub_id}");

    // Peer (contestant A) reading contestant B's submission during the
    // freeze: the submission's outcome is hidden, with no result at all.
    let peer_res = app.get_with_token(&sub_path, &contestant_a).await;
    assert_eq!(peer_res.status, 200, "Peer read failed: {}", peer_res.text);
    assert!(peer_res.body["status"].is_null(), "{}", peer_res.text);
    assert_eq!(peer_res.body["withheld"], json!({"reason": "hidden"}));
    assert!(peer_res.body["result"].is_null(), "{}", peer_res.text);

    // Owner (contestant B) reading their own submission during the same
    // freeze: a team always sees its own results, even while frozen.
    let owner_res = app.get_with_token(&sub_path, &contestant_b).await;
    assert_eq!(
        owner_res.status, 200,
        "Owner read failed: {}",
        owner_res.text
    );
    assert_eq!(
        owner_res.body["result"]["verdict"].as_str(),
        Some("Accepted"),
        "the owner must not be blanked: {}",
        owner_res.text
    );
    assert_eq!(
        owner_res.body["result"]["score"].as_f64(),
        Some(1.0),
        "{}",
        owner_res.text
    );
    assert_eq!(
        owner_res.body["result"]["time_used"].as_i64(),
        Some(123),
        "{}",
        owner_res.text
    );
    assert_eq!(
        owner_res.body["result"]["memory_used"].as_i64(),
        Some(4096),
        "{}",
        owner_res.text
    );
    assert_eq!(
        owner_res.body["result"]["test_case_results"]
            .as_array()
            .map(Vec::len),
        Some(1),
        "the owner should still see their own test case result: {}",
        owner_res.text
    );

    // Organizer (contest:manage, via the admin role) reading contestant B's
    // submission during the freeze: the ICPC rule is that organisers always
    // see the true board.
    let organizer_res = app.get_with_token(&sub_path, &admin).await;
    assert_eq!(
        organizer_res.status, 200,
        "Organizer read failed: {}",
        organizer_res.text
    );
    assert_eq!(
        organizer_res.body["result"]["verdict"].as_str(),
        Some("Accepted"),
        "an organiser must see the true board: {}",
        organizer_res.text
    );
    assert_eq!(
        organizer_res.body["result"]["score"].as_f64(),
        Some(1.0),
        "{}",
        organizer_res.text
    );
    assert_eq!(
        organizer_res.body["result"]["time_used"].as_i64(),
        Some(123),
        "{}",
        organizer_res.text
    );
    assert_eq!(
        organizer_res.body["result"]["memory_used"].as_i64(),
        Some(4096),
        "{}",
        organizer_res.text
    );

    // A viewer holding `contest:manage` WITHOUT `submission:view_all`
    // reading contestant B's submission during the freeze is not redacted:
    // `decide_visibility_decisions` honours `CONTEST_MANAGE` as well. The
    // `organizer_res` assertions above pass via `admin`'s
    // `SUBMISSION_VIEW_ALL` alone and never exercise the `CONTEST_MANAGE`
    // branch, since the default `admin` role holds both permissions.
    let manage_only_res = app.get_with_token(&sub_path, &manage_only).await;
    assert_eq!(
        manage_only_res.status, 200,
        "contest:manage-only read failed: {}",
        manage_only_res.text
    );
    assert_eq!(
        manage_only_res.body["result"]["verdict"].as_str(),
        Some("Accepted"),
        "a viewer with contest:manage but not submission:view_all must see the true board: {}",
        manage_only_res.text
    );
    assert_eq!(
        manage_only_res.body["result"]["score"].as_f64(),
        Some(1.0),
        "{}",
        manage_only_res.text
    );
    assert_eq!(
        manage_only_res.body["result"]["time_used"].as_i64(),
        Some(123),
        "{}",
        manage_only_res.text
    );
    assert_eq!(
        manage_only_res.body["result"]["memory_used"].as_i64(),
        Some(4096),
        "{}",
        manage_only_res.text
    );
}

/// A frozen peer submission reveals only that it was submitted: its status
/// reads as running in the contest list, the detail and the judgement
/// history, and a list filtered or sorted by status never places it, so a
/// compilation error (an attempt that may count as penalty) cannot be read
/// off the status column, a `?status=` filter or the sort order.
#[tokio::test(flavor = "multi_thread")]
async fn icpc_freeze_hides_a_peer_submission_status_from_lists_filters_and_sorts() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_status_admin", "password", "admin")
        .await;
    let peer = app
        .create_authenticated_user("icpc_status_peer", "password")
        .await;
    let owner = app
        .create_authenticated_user("icpc_status_owner", "password")
        .await;
    let problem_id = app.create_problem(&admin, "ICPC Status Problem").await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC Status Contest", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &peer).await;
    app.register_for_contest(contest_id, &owner).await;
    let start_time = open_icpc_freeze_window(&app, contest_id, &admin).await;

    let owner_id = user_id_by_username(&app, "icpc_status_owner").await;
    let frozen = seed_current_icpc_submission(
        &app,
        owner_id,
        problem_id,
        contest_id,
        Verdict::WrongAnswer,
        start_time + Duration::minutes(7),
        1,
    )
    .await;
    let mut frozen_row: submission::ActiveModel = submission::Entity::find_by_id(frozen)
        .one(&app.db)
        .await
        .unwrap()
        .unwrap()
        .into();
    frozen_row.status = Set(SubmissionStatus::CompilationError);
    frozen_row.verdict = Set(None);
    frozen_row.update(&app.db).await.unwrap();

    let list = format!("/api/v1/contests/{contest_id}/submissions");
    let rows = |body: &serde_json::Value| -> Vec<serde_json::Value> {
        body["data"].as_array().cloned().unwrap_or_default()
    };

    let res = app.get_with_token(&list, &peer).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let row = rows(&res.body)
        .into_iter()
        .find(|r| r["id"] == frozen)
        .unwrap_or_else(|| panic!("the unfiltered list shows the row: {}", res.text));
    assert!(row["status"].is_null(), "{row}");
    assert_eq!(row["withheld"], json!({"reason": "hidden"}), "{row}");
    assert!(row["verdict"].is_null(), "{row}");

    // A status sort lists the row after every row whose status the peer
    // sees, whichever the direction.
    for query in [
        "?sort_by=status&sort_order=asc",
        "?sort_by=status&sort_order=desc",
    ] {
        let res = app.get_with_token(&format!("{list}{query}"), &peer).await;
        assert_eq!(res.status, 200, "{query}: {}", res.text);
        let listed = rows(&res.body);
        let at = listed
            .iter()
            .position(|r| r["id"] == frozen)
            .unwrap_or_else(|| panic!("{query} lists the hidden row: {}", res.text));
        assert!(
            listed[..at].iter().all(|r| !r["status"].is_null())
                && listed[at..].iter().all(|r| r["status"].is_null()),
            "{query} groups hidden rows last: {}",
            res.text
        );
    }

    for query in ["?status=CompilationError", "?status=Running"] {
        let res = app.get_with_token(&format!("{list}{query}"), &peer).await;
        assert_eq!(res.status, 200, "{query}: {}", res.text);
        assert!(
            rows(&res.body).iter().all(|r| r["id"] != frozen),
            "{query} must not place a row whose status is hidden: {}",
            res.text
        );
    }

    // The owner still sees, filters and sorts by the real status.
    let res = app
        .get_with_token(&format!("{list}?status=CompilationError"), &owner)
        .await;
    assert!(
        rows(&res.body).iter().any(|r| r["id"] == frozen),
        "{}",
        res.text
    );

    let detail = app
        .get_with_token(&format!("/api/v1/submissions/{frozen}"), &peer)
        .await;
    assert_eq!(detail.status, 200, "{}", detail.text);
    assert!(detail.body["status"].is_null(), "{}", detail.text);
    assert!(detail.body["result"].is_null(), "{}", detail.text);

    let history = app
        .get_with_token(&format!("/api/v1/submissions/{frozen}/judgements"), &peer)
        .await;
    assert_eq!(history.status, 200, "{}", history.text);
    let judgements = history.body.as_array().cloned().unwrap_or_default();
    assert!(!judgements.is_empty(), "{}", history.text);
    for judgement in judgements {
        assert!(judgement["status"].is_null(), "{judgement}");
        assert!(judgement["verdict"].is_null(), "{judgement}");
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "judges real programs in isolate; the sandbox CI job runs it (see common::require_real_sandbox)"]
async fn icpc_short_circuits_after_first_wrong_answer() {
    require_real_sandbox();
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("icpc_short_admin1", "password", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("icpc_short_user1", "password")
        .await;

    let problem_id = app.create_problem(&admin, "ICPC Short Circuit").await;
    let tc1 = app
        .create_test_case_with(problem_id, "1\n", "1\n", 10, true, &admin)
        .await;
    let tc2 = app
        .create_test_case_with(problem_id, "2\n", "0\n", 10, false, &admin)
        .await;
    let tc3 = app
        .create_test_case_with(problem_id, "3\n", "0\n", 10, false, &admin)
        .await;

    let contest_id = app
        .create_typed_contest(&admin, "ICPC Short Circuit Contest", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant).await;

    let always_zero = r#"
#include <iostream>
int main() {
    std::cout << 0 << std::endl;
    return 0;
}
"#;
    let sub_id = app
        .create_contest_submission(contest_id, problem_id, &contestant, "cpp", always_zero)
        .await;
    let res = app.wait_for_submission_terminal(sub_id, &admin, 120).await;

    assert_eq!(
        res.body["status"].as_str(),
        Some("Judged"),
        "ICPC short-circuit submission should judge cleanly: {}",
        res.text
    );
    assert_eq!(
        res.body["result"]["verdict"].as_str(),
        Some("WrongAnswer"),
        "ICPC short-circuit submission should stop on first WA: {}",
        res.text
    );

    let results = res.body["result"]["test_case_results"]
        .as_array()
        .expect("submission response should include testcase results");
    assert_eq!(results.len(), 3, "{}", res.text);

    for (test_case_id, verdict) in [(tc1, "WrongAnswer"), (tc2, "Skipped"), (tc3, "Skipped")] {
        let row = results
            .iter()
            .find(|row| row["test_case_id"].as_i64() == Some(test_case_id as i64))
            .unwrap_or_else(|| panic!("missing testcase result for {test_case_id}: {}", res.text));
        assert_eq!(
            row["verdict"].as_str(),
            Some(verdict),
            "unexpected testcase verdict for {test_case_id}: {}",
            res.text
        );
    }
}

// -- Real-isolate judging through the shared detached-eval driver ------------
// Unlike the seeded tests above, these judge for real end to end: submission
// POST -> dispatch routes to the icpc contest type -> on_submission ->
// DetachedEval::start -> windowed evaluate in a real isolate sandbox ->
// on_icpc_eval_result callback -> the shared driver's record/finalize ->
// terminal submission verdict.

/// Correct: prints the sum of the n integers (the default test case expects "15\n").
const CPP_SUM_AC: &str = r#"#include <iostream>
int main() { int n; std::cin >> n; long long s = 0, x; for (int i = 0; i < n; i++) { std::cin >> x; s += x; } std::cout << s << std::endl; return 0; }
"#;

/// Wrong: prints sum + 1 (yields "16\n", expected "15\n").
const CPP_SUM_WA: &str = r#"#include <iostream>
int main() { int n; std::cin >> n; long long s = 0, x; for (int i = 0; i < n; i++) { std::cin >> x; s += x; } std::cout << (s + 1) << std::endl; return 0; }
"#;

async fn judge_icpc_contest_solution(
    prefix: &str,
    contest_name: &str,
    code: &str,
) -> (E2eTestApp, i32) {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role(&format!("{prefix}_admin"), "pass1234", "admin")
        .await;
    let user = app
        .create_authenticated_user(&format!("{prefix}_user"), "pass1234")
        .await;

    let problem_id = app.create_problem(&admin, "ICPC Detached Problem").await;
    app.create_test_case(problem_id, &admin).await;

    let contest_id = app
        .create_typed_contest(&admin, contest_name, "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &user).await;

    let sub_id = app
        .create_contest_submission(contest_id, problem_id, &user, "cpp", code)
        .await;
    let res = app.wait_for_submission_terminal(sub_id, &user, 90).await;
    assert_eq!(
        res.body["status"], "Judged",
        "submission should judge cleanly: {}",
        res.text
    );
    (app, sub_id)
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "judges real programs in isolate; the sandbox CI job runs it (see common::require_real_sandbox)"]
async fn icpc_contest_accepted_through_detached_driver() {
    require_real_sandbox();
    let (app, sub_id) =
        judge_icpc_contest_solution("icpc_rj_ac", "ICPC Detached AC", CPP_SUM_AC).await;
    let sub = submission::Entity::find_by_id(sub_id)
        .one(&app.db)
        .await
        .expect("query submission")
        .expect("submission exists");
    assert_eq!(
        sub.verdict,
        Some(Verdict::Accepted),
        "a correct sum must judge Accepted through the detached driver"
    );
    assert_eq!(
        sub.score,
        Some(1.0),
        "an accepted ICPC submission scores 1.0"
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "judges real programs in isolate; the sandbox CI job runs it (see common::require_real_sandbox)"]
async fn icpc_contest_wrong_answer_through_detached_driver() {
    require_real_sandbox();
    let (app, sub_id) =
        judge_icpc_contest_solution("icpc_rj_wa", "ICPC Detached WA", CPP_SUM_WA).await;
    let sub = submission::Entity::find_by_id(sub_id)
        .one(&app.db)
        .await
        .expect("query submission")
        .expect("submission exists");
    assert_eq!(
        sub.verdict,
        Some(Verdict::WrongAnswer),
        "a wrong sum must judge WrongAnswer through the detached driver"
    );
    assert_eq!(
        sub.score,
        Some(0.0),
        "a wrong-answer ICPC submission scores 0.0"
    );
}

/// A board polls while it may still change: after the end, a frozen board
/// stays live until it is revealed, even with nothing left to judge, and
/// stops once the reveal shows the final results.
#[tokio::test(flavor = "multi_thread")]
async fn icpc_a_frozen_board_stays_live_after_the_end_until_it_is_revealed() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_live_admin", "password", "admin")
        .await;
    // A team reads the frozen board; organizers always see the real one.
    let team = app
        .create_authenticated_user("icpc_live_team", "password")
        .await;
    let problem_id = app.create_problem(&admin, "ICPC Live Problem").await;
    app.create_test_case(problem_id, &admin).await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC Live Contest", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &team).await;
    open_icpc_freeze_window(&app, contest_id, &admin).await;

    let now = Utc::now();
    let mut ended: contest::ActiveModel = contest::Entity::find_by_id(contest_id)
        .one(&app.db)
        .await
        .expect("query contest")
        .expect("contest should exist")
        .into();
    ended.end_time = Set(now - Duration::minutes(1));
    ended.update(&app.db).await.expect("end the contest");

    let base = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}");
    let board = app
        .get_with_token(&format!("{base}/standings"), &team)
        .await;
    assert_eq!(board.status, 200, "{}", board.text);
    assert_eq!(board.body["frozen"], json!(true), "{}", board.text);
    assert_eq!(
        board.body["live"],
        json!(true),
        "awaits its reveal: {}",
        board.text
    );

    let revealed = app
        .post_with_token(&format!("{base}/reveal"), &json!({}), &admin)
        .await;
    assert_eq!(revealed.status, 200, "{}", revealed.text);
    let board = app
        .get_with_token(&format!("{base}/standings"), &team)
        .await;
    assert_eq!(board.status, 200, "{}", board.text);
    assert_eq!(board.body["live"], json!(false), "final: {}", board.text);
}

/// The results presentation carries every frozen result, so only an
/// organizer reads it, and only once the contest has ended. Reading it
/// reveals nothing: contestants keep the frozen board until the reveal.
#[tokio::test(flavor = "multi_thread")]
async fn icpc_the_results_presentation_is_for_organizers_after_the_end() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_present_admin", "password", "admin")
        .await;
    let team = app
        .create_authenticated_user("icpc_present_team", "password")
        .await;
    let problem_id = app.create_problem(&admin, "ICPC Present Problem").await;
    app.create_test_case(problem_id, &admin).await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC Present Contest", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &team).await;
    open_icpc_freeze_window(&app, contest_id, &admin).await;

    let base = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}");
    let running = app
        .get_with_token(&format!("{base}/resolver"), &admin)
        .await;
    assert_eq!(running.status, 409, "{}", running.text);
    assert_eq!(
        running.body["code"],
        json!("icpc.REVEAL_BEFORE_END"),
        "{}",
        running.text
    );

    let mut ended: contest::ActiveModel = contest::Entity::find_by_id(contest_id)
        .one(&app.db)
        .await
        .expect("query contest")
        .expect("contest should exist")
        .into();
    ended.end_time = Set(Utc::now() - Duration::minutes(1));
    ended.update(&app.db).await.expect("end the contest");

    let contestant = app.get_with_token(&format!("{base}/resolver"), &team).await;
    assert_eq!(contestant.status, 403, "{}", contestant.text);

    let presented = app
        .get_with_token(&format!("{base}/resolver"), &admin)
        .await;
    assert_eq!(presented.status, 200, "{}", presented.text);
    assert_eq!(
        presented.body["revealed"],
        json!(false),
        "{}",
        presented.text
    );
    assert_eq!(
        presented.body["teams"].as_array().map(Vec::len),
        Some(1),
        "{}",
        presented.text
    );
    assert_eq!(
        presented.body["steps"],
        json!([{ "kind": "finalize", "team": 0, "position": 0, "rank": 1 }]),
        "{}",
        presented.text
    );
    let board = app
        .get_with_token(&format!("{base}/standings"), &team)
        .await;
    assert_eq!(board.body["frozen"], json!(true), "{}", board.text);

    let revealed = app
        .post_with_token(&format!("{base}/reveal"), &json!({}), &admin)
        .await;
    assert_eq!(revealed.status, 200, "{}", revealed.text);
    let replay = app
        .get_with_token(&format!("{base}/resolver"), &admin)
        .await;
    assert_eq!(replay.status, 200, "{}", replay.text);
    assert_eq!(replay.body["revealed"], json!(true), "{}", replay.text);
}

/// While contestants read a frozen board, an organizer's board stays live and
/// says since when contestants see it frozen, so the organizer knows this view
/// and its export must not be shown to them. A contestant's board, and every
/// board once revealed, says nothing of the kind.
#[tokio::test(flavor = "multi_thread")]
async fn an_organizer_board_says_since_when_contestants_see_it_frozen() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_since_admin", "password", "admin")
        .await;
    let team = app
        .create_authenticated_user("icpc_since_team", "password")
        .await;
    let problem_id = app.create_problem(&admin, "ICPC Since Problem").await;
    app.create_test_case(problem_id, &admin).await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC Since Contest", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &team).await;
    let start = open_icpc_freeze_window(&app, contest_id, &admin).await;
    // A 10-minute contest with a 4-minute freeze: frozen 6 minutes in.
    let since_ms = (start + Duration::minutes(6)).timestamp_millis();

    let base = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}");
    let organizer = app
        .get_with_token(&format!("{base}/standings"), &admin)
        .await;
    assert_eq!(organizer.status, 200, "{}", organizer.text);
    assert_eq!(organizer.body["frozen"], json!(false), "{}", organizer.text);
    let reported = organizer.body["contestants_frozen_since_ms"]
        .as_i64()
        .unwrap_or_else(|| panic!("organizer is told of the freeze: {}", organizer.text));
    assert!(
        (reported - since_ms).abs() < 1_000,
        "frozen since the window opened: {reported} vs {since_ms}"
    );

    let contestant = app
        .get_with_token(&format!("{base}/standings"), &team)
        .await;
    assert_eq!(contestant.status, 200, "{}", contestant.text);
    assert_eq!(
        contestant.body["frozen"],
        json!(true),
        "{}",
        contestant.text
    );
    assert_eq!(
        contestant.body["frozen_since_ms"],
        json!(reported),
        "a contestant is told the same instant: {}",
        contestant.text
    );
    assert_eq!(
        organizer.body["frozen_since_ms"],
        json!(null),
        "{}",
        organizer.text
    );
    // Someone in the contest may open its problems, so the board links them.
    assert_eq!(
        contestant.body["problems"],
        json!([{ "id": problem_id, "title": "ICPC Since Problem" }]),
        "{}",
        contestant.text
    );
    assert_eq!(
        contestant.body["contestants_frozen_since_ms"],
        json!(null),
        "{}",
        contestant.text
    );

    let mut ended: contest::ActiveModel = contest::Entity::find_by_id(contest_id)
        .one(&app.db)
        .await
        .expect("query contest")
        .expect("contest should exist")
        .into();
    ended.end_time = Set(Utc::now() - Duration::minutes(1));
    ended.update(&app.db).await.expect("end the contest");
    let after = app
        .get_with_token(&format!("{base}/standings"), &admin)
        .await;
    assert!(
        after.body["contestants_frozen_since_ms"].is_i64(),
        "still frozen for contestants until revealed: {}",
        after.text
    );
    let revealed = app
        .post_with_token(&format!("{base}/reveal"), &json!({}), &admin)
        .await;
    assert_eq!(revealed.status, 200, "{}", revealed.text);
    let after = app
        .get_with_token(&format!("{base}/standings"), &admin)
        .await;
    assert_eq!(
        after.body["contestants_frozen_since_ms"],
        json!(null),
        "revealed: {}",
        after.text
    );
}

/// A frozen board shows every team's frozen-window results as pending, the
/// viewer's own row too, as DOMjudge's team scoreboard does: a row whose
/// results and rank come from the same submissions never shows a team with a
/// solve tied with teams on none. A team reads its own frozen-window
/// verdicts in its submission list. This holds whichever board the viewer
/// reads: the one every participant shares, or a private board of their own
/// row, and no participant sees another's frozen-window results.
#[tokio::test(flavor = "multi_thread")]
async fn a_frozen_board_freezes_every_row_the_viewers_own_too() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_shared_freeze_admin", "password", "admin")
        .await;
    let alice = app
        .create_authenticated_user("icpc_shared_freeze_a", "password")
        .await;
    let bob = app
        .create_authenticated_user("icpc_shared_freeze_b", "password")
        .await;
    let carol = app
        .create_authenticated_user("icpc_shared_freeze_c", "password")
        .await;
    let problem_id = app.create_problem(&admin, "Shared Freeze").await;
    app.create_test_case(problem_id, &admin).await;
    let contest_id = app
        .create_typed_contest(&admin, "Shared Freeze Contest", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    for user in [&alice, &bob, &carol] {
        app.register_for_contest(contest_id, user).await;
    }
    let start = open_icpc_freeze_window(&app, contest_id, &admin).await;
    let alice_id = user_id_by_username(&app, "icpc_shared_freeze_a").await;
    let bob_id = user_id_by_username(&app, "icpc_shared_freeze_b").await;
    let carol_id = user_id_by_username(&app, "icpc_shared_freeze_c").await;
    // Alice and Bob solve the problem inside the freeze (it opens 6 minutes
    // in); Carol never submits.
    for user in [alice_id, bob_id] {
        seed_current_icpc_submission(
            &app,
            user,
            problem_id,
            contest_id,
            Verdict::Accepted,
            start + Duration::minutes(7),
            1,
        )
        .await;
    }
    let board_path = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/standings");
    let row = |board: &Value, user: i32| -> Value {
        board["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["user_id"] == user)
            .cloned()
            .unwrap_or(Value::Null)
    };
    let frozen_row = |board: &Value, user: i32| {
        let row = row(board, user);
        assert_eq!(row["solved"], 0, "{board}");
        assert_eq!(row["penalty"], 0, "{board}");
        assert_eq!(row["problems"]["A"]["solved"], false, "{board}");
        assert_eq!(row["problems"]["A"]["pending"], 1, "{board}");
        row
    };

    // A private board of the viewer's own row: frozen. Read before the shared
    // board, so no shared answer is cached.
    let config_path = format!("/api/v1/contests/{contest_id}/config/icpc/contest");
    let put_res = app
        .put_with_token(
            &config_path,
            &json!({
                "config": { "public_standings": false, "freeze_minutes": 4 }
            }),
            &admin,
        )
        .await;
    app.set_enablement(&config_path, Some(true), &admin).await;
    assert_eq!(put_res.status, 200, "{}", put_res.text);
    for (token, me, peer) in [(&alice, alice_id, bob_id), (&bob, bob_id, alice_id)] {
        let own = app.get_with_token(&board_path, token).await;
        assert_eq!(own.status, 200, "{}", own.text);
        assert_eq!(own.body["frozen"], true, "{}", own.text);
        assert_eq!(
            own.body["rows"].as_array().unwrap().len(),
            1,
            "{}",
            own.text
        );
        frozen_row(&own.body, me);
        assert_eq!(row(&own.body, peer), Value::Null, "{}", own.text);
    }

    // The board every participant shares: each row frozen, ranks from
    // before the freeze, so all three tie.
    let put_res = app
        .put_with_token(
            &config_path,
            &json!({
                "config": { "public_standings": true, "freeze_minutes": 4 }
            }),
            &admin,
        )
        .await;
    app.set_enablement(&config_path, Some(true), &admin).await;
    assert_eq!(put_res.status, 200, "{}", put_res.text);
    let for_alice = app.get_with_token(&board_path, &alice).await;
    assert_eq!(for_alice.status, 200, "{}", for_alice.text);
    let for_bob = app.get_with_token(&board_path, &bob).await;
    assert_eq!(for_alice.text, for_bob.text, "one board for both");
    assert_eq!(for_alice.body["frozen"], true);
    for user in [alice_id, bob_id] {
        assert_eq!(frozen_row(&for_alice.body, user)["rank"], 1);
    }
    assert_eq!(row(&for_alice.body, carol_id)["rank"], 1);

    // No route serves a participant's live row beside the frozen board.
    let live_row = app
        .get_with_token(&format!("{board_path}/own"), &alice)
        .await;
    assert_eq!(live_row.status, 404, "{}", live_row.text);

    // Staff see the true board, which is not the participants'.
    let staff = app.get_with_token(&board_path, &admin).await;
    assert_eq!(staff.body["frozen"], false, "{}", staff.text);
    assert_eq!(row(&staff.body, bob_id)["solved"], 1, "{}", staff.text);
}

/// Sets the contest to run from `start` for `minutes` and pauses it over
/// each `(from, until)` minute pair after `start` (`None`: still paused).
async fn schedule_with_pauses(
    app: &E2eTestApp,
    contest_id: i32,
    start: chrono::DateTime<Utc>,
    minutes: i64,
    pauses: &[(i64, Option<i64>)],
) {
    let mut row: contest::ActiveModel = contest::Entity::find_by_id(contest_id)
        .one(&app.db)
        .await
        .expect("query contest")
        .expect("contest exists")
        .into();
    row.start_time = Set(start);
    row.end_time = Set(start + Duration::minutes(minutes));
    row.activate_time = Set(Some(start - Duration::minutes(1)));
    row.deactivate_time = Set(None);
    row.update(&app.db).await.expect("schedule the contest");
    for (from, until) in pauses {
        server::entity::contest_pause::ActiveModel {
            contest_id: Set(contest_id),
            started_at: Set(start + Duration::minutes(*from)),
            ended_at: Set(until.map(|u| start + Duration::minutes(u))),
            paused_by: Set(None),
            resumed_by: Set(None),
            reason: Set("outage".into()),
            ..Default::default()
        }
        .insert(&app.db)
        .await
        .expect("record the pause");
    }
}

/// Now, to the whole second, so every instant a test derives from it is
/// exact to the millisecond the host keeps pauses at.
fn whole_second_now() -> chrono::DateTime<Utc> {
    let now = Utc::now();
    now - Duration::nanoseconds(i64::from(now.timestamp_subsec_nanos()))
}

fn standings_row<'a>(body: &'a Value, username: &str) -> &'a Value {
    body["rows"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["username"] == username))
        .unwrap_or_else(|| panic!("{username} has a row: {body}"))
}

/// A pause stops the contest clock: a solve after it counts the time to it
/// with the pause taken out, so its time and penalty are those of a contest
/// that never paused.
#[tokio::test(flavor = "multi_thread")]
async fn icpc_penalty_leaves_out_the_time_the_contest_was_paused() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_pause_admin", "password", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("icpc_pause_team", "password")
        .await;
    let problem_id = app.create_problem(&admin, "ICPC Pause Problem").await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC Pause Contest", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant).await;
    let user_id = user_id_by_username(&app, "icpc_pause_team").await;

    // Paused from minute 10 to 40 and from minute 60 to 61 (wall).
    let start = whole_second_now() - Duration::minutes(100);
    schedule_with_pauses(
        &app,
        contest_id,
        start,
        300,
        &[(10, Some(40)), (60, Some(61))],
    )
    .await;
    // A wrong answer at minute 5, before any pause, and an accepted one at
    // wall minute 70: contest minute 70 - 30 - 1 = 39.
    let at = |m: i64| start + Duration::minutes(m);
    seed_current_icpc_submission(
        &app,
        user_id,
        problem_id,
        contest_id,
        Verdict::WrongAnswer,
        at(5),
        1,
    )
    .await;
    seed_current_icpc_submission(
        &app,
        user_id,
        problem_id,
        contest_id,
        Verdict::Accepted,
        at(70),
        1,
    )
    .await;

    let standings_path = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/standings");
    let res = app.get_with_token(&standings_path, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let row = standings_row(&res.body, "icpc_pause_team");
    assert_eq!(row["solved"], 1, "{}", res.text);
    assert_eq!(row["problems"]["A"]["time"], 39, "{}", res.text);
    assert_eq!(row["problems"]["A"]["attempts"], 1, "{}", res.text);
    // 39 minutes plus one wrong answer at the default 20 minutes.
    assert_eq!(row["penalty"], 59, "{}", res.text);
}

/// A contestant who starts late counts their time from their own start, and
/// only the part of a pause after it stops their clock; everyone else's is
/// the contest's.
#[tokio::test(flavor = "multi_thread")]
async fn icpc_penalty_counts_from_a_late_contestants_own_start() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_offset_admin", "password", "admin")
        .await;
    let on_time = app
        .create_authenticated_user("icpc_offset_on_time", "password")
        .await;
    let late = app
        .create_authenticated_user("icpc_offset_late", "password")
        .await;
    let problem_id = app.create_problem(&admin, "ICPC Offset Problem").await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC Offset Contest", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &on_time).await;
    app.register_for_contest(contest_id, &late).await;
    let on_time_id = user_id_by_username(&app, "icpc_offset_on_time").await;
    let late_id = user_id_by_username(&app, "icpc_offset_late").await;

    // The late contestant starts at wall minute 30; the contest is paused
    // from minute 10 to 40, so 10 minutes of the pause are theirs.
    let start = whole_second_now() - Duration::minutes(100);
    schedule_with_pauses(&app, contest_id, start, 300, &[(10, Some(40))]).await;
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest_id}/participants/time"),
            &json!({
                "user_ids": [late_id],
                "change": { "action": "set_late_start", "seconds": 30 * 60 },
            }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body["participants"][0]["time"]["start_offset_seconds"], 1800,
        "{}",
        res.text
    );

    let at = |m: i64| start + Duration::minutes(m);
    // Both solve at wall minute 70. On time: 70 - 30 = 40. Late: a wrong
    // answer at wall minute 45, then 70 - 30 - 10 = 30.
    for (user_id, verdict, minute) in [
        (on_time_id, Verdict::Accepted, 70),
        (late_id, Verdict::WrongAnswer, 45),
        (late_id, Verdict::Accepted, 70),
    ] {
        seed_current_icpc_submission(
            &app,
            user_id,
            problem_id,
            contest_id,
            verdict,
            at(minute),
            1,
        )
        .await;
    }

    let standings_path = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/standings");
    let res = app.get_with_token(&standings_path, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let row = standings_row(&res.body, "icpc_offset_on_time");
    assert_eq!(row["problems"]["A"]["time"], 40, "{}", res.text);
    assert_eq!(row["penalty"], 40, "{}", res.text);
    let row = standings_row(&res.body, "icpc_offset_late");
    assert_eq!(row["problems"]["A"]["time"], 30, "{}", res.text);
    // 30 minutes plus one wrong answer at the default 20 minutes.
    assert_eq!(row["penalty"], 50, "{}", res.text);
}

/// The freeze starts at a contest time, so a pause before it moves its wall
/// start later, and one during it keeps the board frozen while the end moves.
#[tokio::test(flavor = "multi_thread")]
async fn icpc_freeze_follows_the_contest_clock_through_pauses() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_pfreeze_admin", "password", "admin")
        .await;
    let viewer = app
        .create_authenticated_user("icpc_pfreeze_viewer", "password")
        .await;
    let team = app
        .create_authenticated_user("icpc_pfreeze_team", "password")
        .await;
    let problem_a = app.create_problem(&admin, "ICPC PFreeze A").await;
    let problem_b = app.create_problem(&admin, "ICPC PFreeze B").await;
    let problem_c = app.create_problem(&admin, "ICPC PFreeze C").await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC PFreeze Contest", "icpc", true, true)
        .await;
    for (problem_id, label) in [(problem_a, "A"), (problem_b, "B"), (problem_c, "C")] {
        app.add_problem_to_contest_with_label(contest_id, problem_id, label, &admin)
            .await;
    }
    app.register_for_contest(contest_id, &viewer).await;
    app.register_for_contest(contest_id, &team).await;
    let config_path = format!("/api/v1/contests/{contest_id}/config/icpc/contest");
    let put = app
        .put_with_token(
            &config_path,
            &json!({"config": {"public_standings": true, "freeze_minutes": 60}}),
            &admin,
        )
        .await;
    assert_eq!(put.status, 200, "{}", put.text);
    app.set_enablement(&config_path, Some(true), &admin).await;

    // 300 minutes, freeze from contest minute 240. Paused from wall minute
    // 100 to 130 (before the freeze) and from 280 to 290 (during it). Now is
    // wall minute 300, contest minute 260: frozen, with 40 minutes left.
    let now = whole_second_now();
    let start = now - Duration::minutes(300);
    schedule_with_pauses(
        &app,
        contest_id,
        start,
        300,
        &[(100, Some(130)), (280, Some(290))],
    )
    .await;
    let at = |m: i64| start + Duration::minutes(m);
    let team_id = user_id_by_username(&app, "icpc_pfreeze_team").await;
    // Wall minute 260 is contest minute 230: before the freeze, so it shows,
    // though a clock without the pause would freeze it.
    seed_current_icpc_submission(
        &app,
        team_id,
        problem_a,
        contest_id,
        Verdict::Accepted,
        at(260),
        1,
    )
    .await;
    // Wall minute 275 is contest minute 245: frozen.
    seed_current_icpc_submission(
        &app,
        team_id,
        problem_b,
        contest_id,
        Verdict::Accepted,
        at(275),
        1,
    )
    .await;
    // Wall minute 295 is contest minute 255, after the pause in the freeze:
    // frozen.
    seed_current_icpc_submission(
        &app,
        team_id,
        problem_c,
        contest_id,
        Verdict::Accepted,
        at(295),
        1,
    )
    .await;

    let standings_path = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/standings");
    let res = app.get_with_token(&standings_path, &viewer).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["phase"], "during", "{}", res.text);
    assert_eq!(res.body["frozen"], true, "{}", res.text);
    let row = standings_row(&res.body, "icpc_pfreeze_team");
    assert_eq!(row["solved"], 1, "{}", res.text);
    assert_eq!(row["problems"]["A"]["time"], 230, "{}", res.text);
    assert_eq!(row["problems"]["B"]["pending"], 1, "{}", res.text);
    assert_eq!(row["problems"]["C"]["pending"], 1, "{}", res.text);

    // The organizer's live board says when contestants' froze: contest
    // minute 240, wall minute 270.
    let res = app.get_with_token(&standings_path, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body["contestants_frozen_since_ms"],
        at(270).timestamp_millis(),
        "{}",
        res.text
    );
    let row = standings_row(&res.body, "icpc_pfreeze_team");
    assert_eq!(row["solved"], 3, "{}", res.text);
    assert_eq!(row["problems"]["C"]["time"], 255, "{}", res.text);

    // A frozen peer submission stays hidden on the generic submission reads.
    let frozen = submission::Entity::find()
        .filter(submission::Column::ContestId.eq(contest_id))
        .filter(submission::Column::ProblemId.eq(problem_b))
        .one(&app.db)
        .await
        .unwrap()
        .unwrap();
    let peer = app
        .get_with_token(&format!("/api/v1/submissions/{}", frozen.id), &viewer)
        .await;
    assert_eq!(peer.status, 200, "{}", peer.text);
    assert_eq!(
        peer.body["withheld"],
        json!({"reason": "hidden"}),
        "{}",
        peer.text
    );
    let live = submission::Entity::find()
        .filter(submission::Column::ContestId.eq(contest_id))
        .filter(submission::Column::ProblemId.eq(problem_a))
        .one(&app.db)
        .await
        .unwrap()
        .unwrap();
    let peer = app
        .get_with_token(&format!("/api/v1/submissions/{}", live.id), &viewer)
        .await;
    assert_eq!(peer.status, 200, "{}", peer.text);
    assert!(peer.body["withheld"].is_null(), "{}", peer.text);
}

// A public board is served a page at a time: the board is ranked whole, a
// search keeps its ranks, and the viewer's own row comes with any page.
#[tokio::test(flavor = "multi_thread")]
async fn icpc_standings_are_served_a_page_at_a_time_with_the_viewers_row() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_page_admin", "password", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "ICPC Paged Problem").await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC Paged Contest", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    let config_path = format!("/api/v1/contests/{contest_id}/config/icpc/contest");
    let put_res = app
        .put_with_token(
            &config_path,
            &json!({ "config": { "public_standings": true } }),
            &admin,
        )
        .await;
    assert_eq!(put_res.status, 200, "{}", put_res.text);
    app.set_enablement(&config_path, Some(true), &admin).await;
    let mut tokens = Vec::new();
    for name in ["icpc_page_a", "icpc_page_b", "icpc_page_c"] {
        let token = app.create_authenticated_user(name, "password").await;
        app.register_for_contest(contest_id, &token).await;
        tokens.push(token);
    }
    // Only b solves, so b ranks first and a and c tie behind.
    seed_accepted_icpc_submission(&app, "icpc_page_b", problem_id, contest_id).await;
    let c_id = user_id_by_username(&app, "icpc_page_c").await;

    let path = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/standings");
    let first = app
        .get_with_token(&format!("{path}?per_page=1&pin={c_id}"), &tokens[2])
        .await;
    assert_eq!(first.status, 200, "{}", first.text);
    let rows = first.body["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["username"], "icpc_page_b");
    assert_eq!(rows[0]["rank"], 1);
    assert_eq!(first.body["pagination"]["total"], 3);
    assert_eq!(first.body["pinned"]["username"], "icpc_page_c");
    assert_eq!(
        first.body["problem_labels"].as_array().map(Vec::len),
        Some(1)
    );

    let found = app
        .get_with_token(&format!("{path}?search=PAGE_C"), &tokens[0])
        .await;
    let rows = found.body["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "{}", found.text);
    assert_eq!(rows[0]["username"], "icpc_page_c");
    assert_eq!(rows[0]["rank"], 2, "a search keeps the board's ranks");
}

/// The board ranks by the ICPC order through the API: solved, penalty, the
/// earlier last solve, then the earlier solve before it, then a shared rank
/// (ICPC World Finals rules; CCS scoreboard; DOMjudge). Each team below ties
/// the next on solved and penalty, so only the solve times order them; the
/// usernames run against the expected order, so a board that broke ties by
/// name would fail.
#[tokio::test(flavor = "multi_thread")]
async fn icpc_standings_break_a_penalty_tie_by_the_earlier_last_solve() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_tie_admin", "password", "admin")
        .await;
    let problem_a = app.create_problem(&admin, "ICPC Tie A").await;
    let problem_b = app.create_problem(&admin, "ICPC Tie B").await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC Tie Contest", "icpc", true, true)
        .await;
    app.add_problem_to_contest_with_label(contest_id, problem_a, "A", &admin)
        .await;
    app.add_problem_to_contest_with_label(contest_id, problem_b, "B", &admin)
        .await;

    let start = Utc.with_ymd_and_hms(2020, 1, 1, 0, 0, 0).unwrap();
    // (username, [(problem, minute, verdict)]); every team solves both
    // problems for a penalty of 60 minutes.
    type Team<'a> = (&'a str, &'a [(i32, i64, Verdict)]);
    let teams: [Team; 4] = [
        // Last solve at 50, the one before at 10.
        (
            "icpc_tie_a",
            &[
                (problem_a, 10, Verdict::Accepted),
                (problem_b, 50, Verdict::Accepted),
            ],
        ),
        // Last solve at 40, the one before at 0, after a wrong try.
        (
            "icpc_tie_b",
            &[
                (problem_a, 0, Verdict::WrongAnswer),
                (problem_a, 0, Verdict::Accepted),
                (problem_b, 40, Verdict::Accepted),
            ],
        ),
        // Last solve at 40, the one before at 20: behind icpc_tie_b.
        (
            "icpc_tie_c",
            &[
                (problem_a, 20, Verdict::Accepted),
                (problem_b, 40, Verdict::Accepted),
            ],
        ),
        // The same solve times as icpc_tie_c: they share a rank.
        (
            "icpc_tie_d",
            &[
                (problem_b, 20, Verdict::Accepted),
                (problem_a, 40, Verdict::Accepted),
            ],
        ),
    ];
    for (username, submissions) in teams {
        let token = app.create_authenticated_user(username, "password").await;
        app.register_for_contest(contest_id, &token).await;
        let user_id = user_id_by_username(&app, username).await;
        for (offset, (problem_id, minute, verdict)) in submissions.iter().enumerate() {
            seed_current_icpc_submission(
                &app,
                user_id,
                *problem_id,
                contest_id,
                verdict.clone(),
                start + Duration::minutes(*minute) + Duration::seconds(offset as i64),
                1,
            )
            .await;
        }
    }

    let standings_path = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/standings");
    let res = app.get_with_token(&standings_path, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let board: Vec<(Option<i64>, &str, i64, i64)> = res.body["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| {
            (
                row["rank"].as_i64(),
                row["username"].as_str().unwrap(),
                row["solved"].as_i64().unwrap(),
                row["penalty"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        board,
        vec![
            (Some(1), "icpc_tie_b", 2, 60),
            (Some(2), "icpc_tie_c", 2, 60),
            (Some(2), "icpc_tie_d", 2, 60),
            (Some(4), "icpc_tie_a", 2, 60),
        ],
        "{}",
        res.text
    );
}

/// Seeds a contest submission like `seed_current_icpc_submission`, then shows
/// it at `status` with `verdict`: one still being judged (`Pending`,
/// `Running`) or a compile error (`CompilationError`, no verdict).
async fn seed_icpc_submission_at(
    app: &E2eTestApp,
    user_id: i32,
    problem_id: i32,
    contest_id: i32,
    status: SubmissionStatus,
    verdict: Option<Verdict>,
    created_at: chrono::DateTime<Utc>,
) {
    let id = seed_current_icpc_submission(
        app,
        user_id,
        problem_id,
        contest_id,
        Verdict::WrongAnswer,
        created_at,
        1,
    )
    .await;
    let mut row: submission::ActiveModel = submission::Entity::find_by_id(id)
        .one(&app.db)
        .await
        .expect("query submission")
        .expect("submission exists")
        .into();
    row.status = Set(status);
    row.verdict = Set(verdict);
    row.update(&app.db)
        .await
        .expect("set the submission's status");
}

/// A frozen board counts every other team's try after the freeze as
/// pending, those still being judged and a compile error included, even
/// while compile errors cost nothing (CCS `num_pending`; DOMjudge shows them
/// "to not leak any info"), and a try from before the freeze that is still
/// being judged. A first solve waits while another team's earlier
/// submission on the problem is still being judged (DOMjudge).
#[tokio::test(flavor = "multi_thread")]
async fn a_frozen_board_counts_tries_still_being_judged_and_a_first_solve_waits_for_them() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_pend_admin", "password", "admin")
        .await;
    let alice = app
        .create_authenticated_user("icpc_pend_alice", "password")
        .await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC Pending Contest", "icpc", true, true)
        .await;
    let mut problems = Vec::new();
    for label in ["A", "B", "C"] {
        let problem_id = app
            .create_problem(&admin, &format!("ICPC Pending {label}"))
            .await;
        app.add_problem_to_contest_with_label(contest_id, problem_id, label, &admin)
            .await;
        problems.push(problem_id);
    }
    let (a, b, c) = (problems[0], problems[1], problems[2]);
    app.register_for_contest(contest_id, &alice).await;
    for username in ["icpc_pend_bob", "icpc_pend_carol"] {
        let token = app.create_authenticated_user(username, "password").await;
        app.register_for_contest(contest_id, &token).await;
    }
    let start = open_icpc_freeze_window(&app, contest_id, &admin).await;
    let alice_id = user_id_by_username(&app, "icpc_pend_alice").await;
    let bob_id = user_id_by_username(&app, "icpc_pend_bob").await;
    let carol_id = user_id_by_username(&app, "icpc_pend_carol").await;
    let at = |minute: i64| start + Duration::minutes(minute);

    // Before the freeze (it opens 6 minutes in): Alice solves B at 2 while
    // Bob's B from minute 1 is still being judged, and solves C at 3 before
    // Bob's C at 4.
    seed_current_icpc_submission(&app, alice_id, b, contest_id, Verdict::Accepted, at(2), 1).await;
    seed_icpc_submission_at(
        &app,
        bob_id,
        b,
        contest_id,
        SubmissionStatus::Running,
        None,
        at(1),
    )
    .await;
    seed_current_icpc_submission(&app, alice_id, c, contest_id, Verdict::Accepted, at(3), 1).await;
    seed_icpc_submission_at(
        &app,
        bob_id,
        c,
        contest_id,
        SubmissionStatus::Pending,
        None,
        at(4),
    )
    .await;
    // After the freeze, on A: Bob has a wrong try and one still waiting to be judged;
    // Carol has only a compile error.
    seed_current_icpc_submission(&app, bob_id, a, contest_id, Verdict::WrongAnswer, at(7), 1).await;
    seed_icpc_submission_at(
        &app,
        bob_id,
        a,
        contest_id,
        SubmissionStatus::Pending,
        None,
        at(7),
    )
    .await;
    seed_icpc_submission_at(
        &app,
        carol_id,
        a,
        contest_id,
        SubmissionStatus::CompilationError,
        None,
        at(7),
    )
    .await;

    let board_path = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/standings");
    let board = app.get_with_token(&board_path, &alice).await;
    assert_eq!(board.status, 200, "{}", board.text);
    assert_eq!(board.body["frozen"], true, "{}", board.text);
    let cell = |user: i32, label: &str| -> Value {
        board.body["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["user_id"] == user)
            .map(|row| row["problems"][label].clone())
            .unwrap_or(Value::Null)
    };
    assert_eq!(cell(bob_id, "A")["pending"], 2, "{}", board.text);
    assert_eq!(cell(bob_id, "A")["attempts"], 0, "{}", board.text);
    assert_eq!(cell(carol_id, "A")["pending"], 1, "{}", board.text);
    assert_eq!(cell(alice_id, "B")["solved"], true, "{}", board.text);
    assert_eq!(
        cell(alice_id, "B")["first_solve"],
        Value::Null,
        "{}",
        board.text
    );
    assert_eq!(cell(alice_id, "C")["first_solve"], true, "{}", board.text);
    assert_eq!(cell(bob_id, "B")["pending"], 1, "{}", board.text);
    assert_eq!(cell(bob_id, "C")["pending"], 1, "{}", board.text);
}

/// A first solve belongs to a team on the board. Staff may submit to a
/// contest they manage without registering, to check a reference solution
/// mid-contest, and a removed team's submissions stay behind: neither takes
/// the balloon from the team that solved first, nor holds it back while it
/// is still being judged.
#[tokio::test(flavor = "multi_thread")]
async fn a_submission_by_someone_off_the_board_neither_takes_nor_holds_a_first_solve() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_staff_admin", "password", "admin")
        .await;
    let alice = app
        .create_authenticated_user("icpc_staff_alice", "password")
        .await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC Staff Contest", "icpc", true, true)
        .await;
    let mut problems = Vec::new();
    for label in ["A", "B"] {
        let problem_id = app
            .create_problem(&admin, &format!("ICPC Staff {label}"))
            .await;
        app.add_problem_to_contest_with_label(contest_id, problem_id, label, &admin)
            .await;
        problems.push(problem_id);
    }
    let (a, b) = (problems[0], problems[1]);
    app.register_for_contest(contest_id, &alice).await;
    let start = open_icpc_freeze_window(&app, contest_id, &admin).await;
    let admin_id = user_id_by_username(&app, "icpc_staff_admin").await;
    let alice_id = user_id_by_username(&app, "icpc_staff_alice").await;
    let at = |minute: i64| start + Duration::minutes(minute);

    // The unregistered admin solves A at minute 1 and has a B from minute 1
    // still being judged; Alice solves both at minute 2.
    seed_current_icpc_submission(&app, admin_id, a, contest_id, Verdict::Accepted, at(1), 1).await;
    seed_icpc_submission_at(
        &app,
        admin_id,
        b,
        contest_id,
        SubmissionStatus::Running,
        None,
        at(1),
    )
    .await;
    seed_current_icpc_submission(&app, alice_id, a, contest_id, Verdict::Accepted, at(2), 1).await;
    seed_current_icpc_submission(&app, alice_id, b, contest_id, Verdict::Accepted, at(2), 1).await;

    let board_path = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/standings");
    let board = app.get_with_token(&board_path, &alice).await;
    assert_eq!(board.status, 200, "{}", board.text);
    let rows = board.body["rows"].as_array().unwrap();
    assert!(
        rows.iter().all(|row| row["user_id"] != admin_id),
        "{}",
        board.text
    );
    let cell = |label: &str| -> Value {
        rows.iter()
            .find(|row| row["user_id"] == alice_id)
            .map(|row| row["problems"][label].clone())
            .unwrap_or(Value::Null)
    };
    assert_eq!(cell("A")["first_solve"], true, "{}", board.text);
    assert_eq!(cell("B")["first_solve"], true, "{}", board.text);
}

/// Moving the end later while the freeze is open keeps it open: the window is
/// the contest's last minutes, and without the recorded cut its opening would
/// move past now, so every result it hid would read live, for good. The
/// freeze grows by the extension instead.
#[tokio::test(flavor = "multi_thread")]
async fn an_end_moved_later_during_the_freeze_keeps_the_board_frozen() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_extend_admin", "password", "admin")
        .await;
    let alice = app
        .create_authenticated_user("icpc_extend_alice", "password")
        .await;
    let bob = app
        .create_authenticated_user("icpc_extend_bob", "password")
        .await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC Extend Contest", "icpc", true, true)
        .await;
    let problem_id = app.create_problem(&admin, "ICPC Extend A").await;
    app.add_problem_to_contest_with_label(contest_id, problem_id, "A", &admin)
        .await;
    app.register_for_contest(contest_id, &alice).await;
    app.register_for_contest(contest_id, &bob).await;
    // Ten minutes long, the last four frozen: it froze at 6, and it is 8 now.
    let start = open_icpc_freeze_window(&app, contest_id, &admin).await;
    let bob_id = user_id_by_username(&app, "icpc_extend_bob").await;
    let solved = seed_current_icpc_submission(
        &app,
        bob_id,
        problem_id,
        contest_id,
        Verdict::Accepted,
        start + Duration::minutes(7),
        1,
    )
    .await;

    let board_path = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/standings");
    let bob_cell = |board: &Value| -> Value {
        board["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["user_id"] == bob_id)
            .map(|row| row["problems"]["A"].clone())
            .unwrap_or(Value::Null)
    };
    let board = app.get_with_token(&board_path, &alice).await;
    assert_eq!(board.status, 200, "{}", board.text);
    assert_eq!(board.body["frozen"], true, "{}", board.text);
    assert_eq!(bob_cell(&board.body)["pending"], 1, "{}", board.text);

    // Twenty more minutes: the window would now open at 26.
    let current = app
        .get_with_token(&format!("/api/v1/contests/{contest_id}"), &admin)
        .await;
    let end: chrono::DateTime<Utc> = current.body["end_time"].as_str().unwrap().parse().unwrap();
    let extended = app
        .patch_with_token(
            &format!("/api/v1/contests/{contest_id}"),
            &json!({"end_time": (end + Duration::minutes(20)).to_rfc3339()}),
            &admin,
        )
        .await;
    assert_eq!(extended.status, 200, "{}", extended.text);

    let board = app.get_with_token(&board_path, &alice).await;
    assert_eq!(board.status, 200, "{}", board.text);
    assert_eq!(board.body["frozen"], true, "{}", board.text);
    assert_eq!(bob_cell(&board.body)["pending"], 1, "{}", board.text);
    assert_ne!(bob_cell(&board.body)["solved"], true, "{}", board.text);
    let peer = app
        .get_with_token(&format!("/api/v1/submissions/{solved}"), &alice)
        .await;
    assert_eq!(peer.status, 200, "{}", peer.text);
    assert_eq!(
        peer.body["withheld"],
        json!({"reason": "hidden"}),
        "{}",
        peer.text
    );
}

/// A cell's tries open to organizers, and, while the contest publishes its
/// results, to a viewer who is no contestant (the external ranklist), signed
/// in or not; never to a contestant. On a frozen board a try made in the
/// freeze is pending, with no verdict, as its cell's "?" is; organizers see
/// it judged and get each try's submission. The board says whether the
/// viewer may open tries, and names each team's members.
#[tokio::test(flavor = "multi_thread")]
async fn a_cells_tries_open_to_organizers_and_the_external_ranklist_only() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_tries_admin", "password", "admin")
        .await;
    let alice = app
        .create_authenticated_user("icpc_tries_a", "password")
        .await;
    let bob = app
        .create_authenticated_user("icpc_tries_b", "password")
        .await;
    let outsider = app
        .create_authenticated_user("icpc_tries_out", "password")
        .await;
    let problem_id = app.create_problem(&admin, "Tries").await;
    app.create_test_case(problem_id, &admin).await;
    let contest_id = app
        .create_typed_contest(&admin, "Tries Contest", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    for user in [&alice, &bob] {
        app.register_for_contest(contest_id, user).await;
    }
    let start = open_icpc_freeze_window(&app, contest_id, &admin).await;
    let alice_id = user_id_by_username(&app, "icpc_tries_a").await;
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest_id}/participants/{alice_id}/members"),
            &json!({ "members": ["Ann", "Bo"] }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    // A wrong try before the freeze (it opens 6 minutes in), a solve inside.
    let wrong = seed_current_icpc_submission(
        &app,
        alice_id,
        problem_id,
        contest_id,
        Verdict::WrongAnswer,
        start + Duration::minutes(2),
        1,
    )
    .await;
    let solve = seed_current_icpc_submission(
        &app,
        alice_id,
        problem_id,
        contest_id,
        Verdict::Accepted,
        start + Duration::minutes(7),
        1,
    )
    .await;
    let base = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}");
    let tries = format!("{base}/attempts/{alice_id}/A");

    // Organizers: every try as judged, with its submission.
    let res = app.get_with_token(&tries, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["members"], json!(["Ann", "Bo"]), "{}", res.text);
    assert_eq!(res.body["frozen"], false, "{}", res.text);
    assert_eq!(
        res.body["attempts"],
        json!([
            { "minute": 2, "result": "rejected", "verdict": "WrongAnswer",
              "counts": true, "submission_id": wrong },
            { "minute": 7, "result": "accepted", "verdict": "Accepted",
              "counts": true, "submission_id": solve },
        ]),
        "{}",
        res.text
    );
    let board = app
        .get_with_token(&format!("{base}/standings"), &admin)
        .await;
    assert_eq!(board.body["tries_shown"], true, "{}", board.text);

    // Without an external ranklist, nobody else; a contestant never.
    for token in [&alice, &bob, &outsider] {
        let res = app.get_with_token(&tries, token).await;
        assert!(res.status == 403 || res.status == 404, "{}", res.text);
    }
    let res = app.get_without_token(&tries).await;
    assert_eq!(res.status, 404, "{}", res.text);
    let board = app.get_with_token(&format!("{base}/standings"), &bob).await;
    assert_eq!(board.body["tries_shown"], false, "{}", board.text);
    let alice_row = board.body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["user_id"] == alice_id)
        .cloned()
        .unwrap();
    assert_eq!(alice_row["members"], json!(["Ann", "Bo"]), "{alice_row}");

    // The external ranklist: the frozen board's tries, the solve pending.
    let frozen = json!([
        { "minute": 2, "result": "rejected", "verdict": "WrongAnswer", "counts": true },
        { "minute": 7, "result": "pending", "counts": false },
    ]);

    // A broadcast key reads the external ranklist before the contest
    // publishes it, frozen, even beside an organizer's token: what goes on
    // air never holds a result from the freeze.
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest_id}/broadcast-keys"),
            &json!({ "label": "OBS" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let key = res.body["key"].as_str().unwrap().to_string();
    for bearer in [None, Some(&admin)] {
        let with_key = |path: &str| {
            let mut req = app
                .client
                .get(format!("{}{path}", app.base_url))
                .header("X-Broadcast-Key", &key);
            if let Some(token) = bearer {
                req = req.header("Authorization", format!("Bearer {token}"));
            }
            req
        };
        let res =
            test_support::TestResponse::from_response(with_key(&tries).send().await.unwrap()).await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["frozen"], true, "{}", res.text);
        assert_eq!(res.body["attempts"], frozen, "{}", res.text);
        let board = test_support::TestResponse::from_response(
            with_key(&format!("{base}/standings")).send().await.unwrap(),
        )
        .await;
        assert_eq!(board.status, 200, "{}", board.text);
        assert_eq!(board.body["frozen"], true, "{}", board.text);
        assert_eq!(board.body["tries_shown"], true, "{}", board.text);
        let row = board.body["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["user_id"] == alice_id)
            .cloned()
            .unwrap();
        assert_eq!(row["solved"], 0, "{row}");
        assert_eq!(row["problems"]["A"]["pending"], 1, "{row}");
    }

    let res = app
        .patch_with_token(
            &format!("/api/v1/contests/{contest_id}"),
            &json!({ "public_results": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    for res in [
        app.get_without_token(&tries).await,
        app.get_with_token(&tries, &outsider).await,
    ] {
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["frozen"], true, "{}", res.text);
        assert_eq!(res.body["attempts"], frozen, "{}", res.text);
    }
    let board = app.get_without_token(&format!("{base}/standings")).await;
    assert_eq!(board.body["tries_shown"], true, "{}", board.text);

    // A contestant still never, on the ranklist or their own board.
    for token in [&alice, &bob] {
        let res = app.get_with_token(&tries, token).await;
        assert_eq!(res.status, 403, "{}", res.text);
        assert_eq!(res.body["code"], "icpc.TRIES_HIDDEN", "{}", res.text);
    }
    let board = app.get_with_token(&format!("{base}/standings"), &bob).await;
    assert_eq!(board.body["tries_shown"], false, "{}", board.text);

    // A team or problem not on the board.
    let res = app
        .get_with_token(&format!("{base}/attempts/{alice_id}/Z"), &admin)
        .await;
    assert_eq!(res.status, 404, "{}", res.text);
    assert_eq!(res.body["code"], "icpc.NOT_ON_BOARD", "{}", res.text);
}

/// A disqualified team stays on the board, last, marked and unranked: the
/// teams below it move up, the first solve and each problem's counts pass it
/// by, and only organizers read why.
#[tokio::test(flavor = "multi_thread")]
async fn a_disqualified_team_is_shown_unranked_and_counted_nowhere() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_dq_admin", "password", "admin")
        .await;
    let copier = app
        .create_authenticated_user("icpc_dq_copier", "password")
        .await;
    let honest = app
        .create_authenticated_user("icpc_dq_honest", "password")
        .await;
    let problem_id = app.create_problem(&admin, "ICPC DQ Problem").await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC DQ Contest", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &copier).await;
    app.register_for_contest(contest_id, &honest).await;
    let copier_id = user_id_by_username(&app, "icpc_dq_copier").await;
    let honest_id = user_id_by_username(&app, "icpc_dq_honest").await;

    let start = Utc.with_ymd_and_hms(2020, 1, 1, 0, 0, 0).unwrap();
    // The copier solves first; the honest team solves later.
    seed_current_icpc_submission(
        &app,
        copier_id,
        problem_id,
        contest_id,
        Verdict::Accepted,
        start + Duration::minutes(5),
        1,
    )
    .await;
    seed_current_icpc_submission(
        &app,
        honest_id,
        problem_id,
        contest_id,
        Verdict::Accepted,
        start + Duration::minutes(20),
        1,
    )
    .await;

    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest_id}/participants/disqualification"),
            &json!({
                "user_ids": [copier_id],
                "disqualified": true,
                "reason": "Copied code on A",
            }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    let standings_path = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/standings");
    let res = app.get_with_token(&standings_path, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let rows = res.body["rows"].as_array().expect("rows");
    let names: Vec<&str> = rows
        .iter()
        .map(|r| r["username"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["icpc_dq_honest", "icpc_dq_copier"], "{}", res.text);
    let (honest_row, copier_row) = (&rows[0], &rows[1]);
    assert_eq!(honest_row["rank"], 1, "{}", res.text);
    assert_eq!(honest_row["problems"]["A"]["first_solve"], true);
    assert!(honest_row.get("disqualified").is_none(), "{}", res.text);
    assert!(copier_row["rank"].is_null(), "{}", res.text);
    assert_eq!(copier_row["disqualified"], true);
    assert_eq!(copier_row["disqualified_reason"], "Copied code on A");
    assert_eq!(copier_row["solved"], 1, "its results stay on its row");
    assert!(copier_row["problems"]["A"].get("first_solve").is_none());
    assert_eq!(res.body["problem_stats"]["A"]["solved"], 1, "{}", res.text);
    assert_eq!(res.body["problem_stats"]["A"]["attempted"], 1);

    // A contestant sees the mark but not the reason.
    let res = app.get_with_token(&standings_path, &honest).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let copier_row = res.body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["username"] == "icpc_dq_copier")
        .expect("the copier's row");
    assert_eq!(copier_row["disqualified"], true);
    assert!(
        copier_row.get("disqualified_reason").is_none(),
        "{}",
        res.text
    );

    // The run feed keeps the copier's run, marked, and leaves the honest
    // team's unmarked.
    let res = app
        .get_with_token(
            &format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/runs"),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let runs = res.body["runs"].as_array().expect("runs");
    let run_of = |name: &str| {
        runs.iter()
            .find(|r| r["username"] == name)
            .unwrap_or_else(|| panic!("{name}'s run: {}", res.text))
    };
    assert_eq!(
        run_of("icpc_dq_copier")["disqualified"],
        true,
        "{}",
        res.text
    );
    assert!(
        run_of("icpc_dq_honest").get("disqualified").is_none(),
        "{}",
        res.text
    );
    assert_eq!(
        run_of("icpc_dq_honest")["first_solve"],
        true,
        "{}",
        res.text
    );

    // Reinstated, the copier ranks first again.
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest_id}/participants/disqualification"),
            &json!({
                "user_ids": [copier_id],
                "disqualified": false,
                "reason": "Appeal upheld",
            }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app.get_with_token(&standings_path, &admin).await;
    let first = &res.body["rows"][0];
    assert_eq!(first["username"], "icpc_dq_copier", "{}", res.text);
    assert_eq!(first["rank"], 1);
    assert_eq!(res.body["problem_stats"]["A"]["solved"], 2);
}

/// What a broadcast key reads of `path`, with no token beside it.
async fn read_on_air(app: &E2eTestApp, key: &str, path: &str) -> test_support::TestResponse {
    let res = app
        .client
        .get(format!("{}{path}", app.base_url))
        .header("X-Broadcast-Key", key)
        .send()
        .await
        .expect("GET with a broadcast key");
    test_support::TestResponse::from_response(res).await
}

/// Each run of a run feed as `(team, label, status, verdict)`, latest first.
fn feed(body: &Value) -> Vec<(String, String, String, Value)> {
    body["runs"]
        .as_array()
        .unwrap_or_else(|| panic!("a run feed: {body}"))
        .iter()
        .map(|run| {
            (
                run["username"].as_str().unwrap().to_owned(),
                run["label"].as_str().unwrap().to_owned(),
                run["status"].as_str().unwrap().to_owned(),
                run["verdict"].clone(),
            )
        })
        .collect()
}

/// Freeze safety on air: nothing a broadcast key reads (the board, the run
/// feed, a team's tries) shows a result made in the freeze before the
/// reveal, on a freeze a pause before it moved later and a pause in it kept
/// open, after one of its runs is rejudged, and after the contest is paused
/// again. Organizers read the same runs judged; a contestant reads no feed.
/// A board can be public while the problem list is not: the board feed
/// titles its problems only for a reader who may read the problem list
/// anyway (staff, a participant, a broadcast key), and labels them for an
/// anonymous spectator or a signed-in outsider.
#[tokio::test]
async fn the_board_titles_problems_only_for_who_may_read_the_problem_list() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_names_admin", "password", "admin")
        .await;
    let ana = app
        .create_authenticated_user("icpc_names_ana", "password")
        .await;
    let outsider = app
        .create_authenticated_user("icpc_names_out", "password")
        .await;
    let problem = app.create_problem(&admin, "Secret Title").await;
    let contest_id = app
        .create_typed_contest(&admin, "Names Contest", "icpc", true, false)
        .await;
    app.add_problem_to_contest_with_label(contest_id, problem, "A", &admin)
        .await;
    app.register_for_contest(contest_id, &ana).await;
    let config_path = format!("/api/v1/contests/{contest_id}/config/icpc/contest");
    let put = app
        .put_with_token(
            &config_path,
            &json!({"config": {"public_standings": true}}),
            &admin,
        )
        .await;
    assert_eq!(put.status, 200, "{}", put.text);
    app.set_enablement(&config_path, Some(true), &admin).await;
    schedule_with_pauses(
        &app,
        contest_id,
        whole_second_now() - Duration::minutes(10),
        60,
        &[],
    )
    .await;
    let res = app
        .patch_with_token(
            &format!("/api/v1/contests/{contest_id}"),
            &json!({ "public_results": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest_id}/broadcast-keys"),
            &json!({ "label": "OBS" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let key = res.body["key"].as_str().unwrap().to_string();
    let board = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/board");
    let name = |res: &test_support::TestResponse| {
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["problems"][0]["label"], "A", "{}", res.text);
        res.body["problems"][0].get("name").cloned()
    };
    for (who, res) in [
        ("anonymous", app.get_without_token(&board).await),
        ("outsider", app.get_with_token(&board, &outsider).await),
    ] {
        assert_eq!(name(&res), None, "{who}: {}", res.text);
    }
    let titled = json!("Secret Title");
    for (who, res) in [
        ("participant", app.get_with_token(&board, &ana).await),
        ("staff", app.get_with_token(&board, &admin).await),
        ("key", read_on_air(&app, &key, &board).await),
    ] {
        assert_eq!(name(&res), Some(titled.clone()), "{who}: {}", res.text);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_on_air_shows_a_result_from_the_freeze() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_air_admin", "password", "admin")
        .await;
    let ana = app
        .create_authenticated_user("icpc_air_ana", "password")
        .await;
    let ben = app
        .create_authenticated_user("icpc_air_ben", "password")
        .await;
    let problem_a = app.create_problem(&admin, "On Air A").await;
    let problem_b = app.create_problem(&admin, "On Air B").await;
    app.create_test_case(problem_b, &admin).await;
    let contest_id = app
        .create_typed_contest(&admin, "On Air Contest", "icpc", true, false)
        .await;
    for (problem_id, label) in [(problem_a, "A"), (problem_b, "B")] {
        app.add_problem_to_contest_with_label(contest_id, problem_id, label, &admin)
            .await;
    }
    app.register_for_contest(contest_id, &ana).await;
    app.register_for_contest(contest_id, &ben).await;
    let config_path = format!("/api/v1/contests/{contest_id}/config/icpc/contest");
    let put = app
        .put_with_token(
            &config_path,
            &json!({"config": {"public_standings": true, "freeze_minutes": 60}}),
            &admin,
        )
        .await;
    assert_eq!(put.status, 200, "{}", put.text);
    app.set_enablement(&config_path, Some(true), &admin).await;

    // 300 minutes, freeze from contest minute 240. Paused from wall minute
    // 100 to 130 (before the freeze: it opens at wall minute 270) and from
    // 280 to 290 (in it: the end moves 10 minutes later). Now is wall
    // minute 300, contest minute 260.
    let now = whole_second_now();
    let start = now - Duration::minutes(300);
    schedule_with_pauses(
        &app,
        contest_id,
        start,
        300,
        &[(100, Some(130)), (280, Some(290))],
    )
    .await;
    let at = |m: i64| start + Duration::minutes(m);
    let ana_id = user_id_by_username(&app, "icpc_air_ana").await;
    let ben_id = user_id_by_username(&app, "icpc_air_ben").await;
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest_id}/participants/{ana_id}/profile"),
            &json!({ "organization": "Tsinghua University", "short_name": "THU" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .set_team_image(
            contest_id,
            "logo",
            &[ana_id],
            &test_support::pictures::png(256, 256, "thu"),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let logo = res.body["hash"].as_str().expect("hash").to_string();
    // The board is searched by a team's school too, whole or short.
    for school in ["tsinghua", "thu"] {
        let found = app
            .get_with_token(
                &format!(
                    "/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/standings?search={school}"
                ),
                &admin,
            )
            .await;
        assert_eq!(found.body["pagination"]["total"], 1, "{}", found.text);
        assert_eq!(found.body["rows"][0]["username"], "icpc_air_ana");
    }
    // Before the freeze (contest minutes 220 and 230): on air as judged.
    for (user_id, problem_id, verdict, wall) in [
        (ben_id, problem_b, Verdict::WrongAnswer, 250),
        (ana_id, problem_a, Verdict::Accepted, 260),
    ] {
        seed_current_icpc_submission(&app, user_id, problem_id, contest_id, verdict, at(wall), 1)
            .await;
    }
    // In the freeze: contest minute 245, which a wall clock blind to the
    // pause in the freeze (its end less 60 minutes: wall minute 280) would
    // show; and contest minute 255, the one rejudged below.
    seed_current_icpc_submission(
        &app,
        ana_id,
        problem_b,
        contest_id,
        Verdict::Accepted,
        at(275),
        1,
    )
    .await;
    let rejudged = seed_current_icpc_submission(
        &app,
        ben_id,
        problem_b,
        contest_id,
        Verdict::WrongAnswer,
        at(295),
        1,
    )
    .await;

    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest_id}/broadcast-keys"),
            &json!({ "label": "OBS" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let key = res.body["key"].as_str().unwrap().to_string();
    let base = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}");
    let s = |v: &str| v.to_owned();
    let pending = || s("pending");

    let on_air_is_frozen = |when: &'static str| {
        let (app, key, base, logo) = (&app, &key, &base, &logo);
        async move {
            let board = read_on_air(app, key, &format!("{base}/standings")).await;
            assert_eq!(board.status, 200, "{when}: {}", board.text);
            assert_eq!(board.body["frozen"], true, "{when}: {}", board.text);
            let ana_row = standings_row(&board.body, "icpc_air_ana");
            assert_eq!(ana_row["solved"], 1, "{when}: {}", board.text);
            assert_eq!(
                ana_row["problems"]["B"]["pending"], 1,
                "{when}: {}",
                board.text
            );
            let ben_row = standings_row(&board.body, "icpc_air_ben");
            assert_eq!(
                ben_row["problems"]["B"]["pending"], 1,
                "{when}: {}",
                board.text
            );
            assert_eq!(
                ben_row["problems"]["B"]["attempts"], 1,
                "{when}: {}",
                board.text
            );

            // The neutral board says the same, cell for cell.
            let neutral = read_on_air(app, key, &format!("{base}/board")).await;
            assert_eq!(neutral.status, 200, "{when}: {}", neutral.text);
            assert_eq!(neutral.body["held_back"], true, "{when}: {}", neutral.text);
            assert_eq!(
                neutral.body["holds_from_seconds"],
                240 * 60,
                "{when}: {}",
                neutral.text
            );
            assert_eq!(
                neutral.body["problems"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|p| p["label"].as_str().unwrap())
                    .collect::<Vec<_>>(),
                ["A", "B"],
                "{when}: {}",
                neutral.text
            );
            // A started contest titles its problems, and says what a
            // rejected try costs, for a reader that ranks the runs itself.
            assert_eq!(
                neutral.body["problems"][0]["name"], "On Air A",
                "{when}: {}",
                neutral.text
            );
            assert_eq!(
                neutral.body["penalty"],
                json!({ "minutes_per_try": 20, "compile_error_counts": false }),
                "{when}: {}",
                neutral.text
            );
            let neutral_row = |name: &str| {
                neutral.body["rows"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|r| r["username"] == name)
                    .unwrap_or_else(|| panic!("{when}: {name}'s row: {}", neutral.text))
                    .clone()
            };
            let ana = neutral_row("icpc_air_ana");
            assert_eq!(ana["rank"], ana_row["rank"], "{when}: {}", neutral.text);
            assert_eq!(ana["organization"], "Tsinghua University", "{when}");
            assert_eq!(ana["short_name"], "THU", "{when}");
            assert_eq!(ana["logo_hash"], *logo, "{when}");
            assert_eq!(ana_row["logo_hash"], *logo, "{when}");
            assert_eq!(ana_row["organization"], "Tsinghua University", "{when}");
            assert_eq!(ana["solved"], 1, "{when}: {}", neutral.text);
            assert_eq!(
                ana["cells"],
                json!([
                    { "status": "solved", "first_solve": true, "solved_minute": 230 },
                    { "status": "pending", "pending": 1 },
                ]),
                "{when}: {}",
                neutral.text
            );
            assert_eq!(
                neutral_row("icpc_air_ben")["cells"],
                json!([
                    { "status": "untried" },
                    { "status": "pending", "rejected": 1, "pending": 1 },
                ]),
                "{when}: {}",
                neutral.text
            );

            let runs = read_on_air(app, key, &format!("{base}/runs")).await;
            assert_eq!(runs.status, 200, "{when}: {}", runs.text);
            assert_eq!(runs.body["held_back"], true, "{when}: {}", runs.text);
            assert_eq!(
                feed(&runs.body),
                vec![
                    (s("icpc_air_ben"), s("B"), pending(), Value::Null),
                    (s("icpc_air_ana"), s("B"), pending(), Value::Null),
                    (s("icpc_air_ana"), s("A"), s("judged"), json!("Accepted")),
                    (s("icpc_air_ben"), s("B"), s("judged"), json!("WrongAnswer")),
                ],
                "{when}: {}",
                runs.text
            );
            assert_eq!(
                runs.body["runs"][2]["first_solve"], true,
                "{when}: {}",
                runs.text
            );
            assert_eq!(
                runs.body["runs"][2]["language"], "cpp",
                "{when}: {}",
                runs.text
            );
            assert_eq!(
                runs.body["runs"][2]["contest_seconds"],
                230 * 60,
                "{when}: {}",
                runs.text
            );
            assert_eq!(
                runs.body["runs"][2]["at_seconds"],
                230 * 60,
                "{when}: {}",
                runs.text
            );
            assert_eq!(
                runs.body["runs"][2]["accepted"], true,
                "{when}: {}",
                runs.text
            );
            assert_eq!(
                runs.body["runs"][3]["accepted"], false,
                "{when}: {}",
                runs.text
            );
            assert!(
                runs.body["runs"][2]["judged_at_ms"].is_i64(),
                "{when}: {}",
                runs.text
            );
            for pending in [0, 1] {
                let run = &runs.body["runs"][pending];
                assert!(run["submitted_at_ms"].is_i64(), "{when}: {}", runs.text);
                for hidden in [
                    "accepted",
                    "verdict",
                    "first_solve",
                    "score",
                    "judged_at_ms",
                ] {
                    assert!(run.get(hidden).is_none(), "{when}: {}", runs.text);
                }
            }

            for (user_id, label) in [(ana_id, "B"), (ben_id, "B")] {
                let tries =
                    read_on_air(app, key, &format!("{base}/attempts/{user_id}/{label}")).await;
                assert_eq!(tries.status, 200, "{when}: {}", tries.text);
                let last = tries.body["attempts"]
                    .as_array()
                    .and_then(|all| all.last().cloned())
                    .unwrap();
                assert_eq!(last["result"], "pending", "{when}: {}", tries.text);
                assert!(last.get("verdict").is_none(), "{when}: {}", tries.text);
            }
        }
    };
    on_air_is_frozen("frozen").await;

    // One team's runs alone, under the same freeze: ben's held run stays
    // pending. A team that is no user id is refused.
    let ben_runs = read_on_air(&app, &key, &format!("{base}/runs?user_id={ben_id}")).await;
    assert_eq!(ben_runs.status, 200, "{}", ben_runs.text);
    assert_eq!(ben_runs.body["held_back"], true, "{}", ben_runs.text);
    assert_eq!(
        feed(&ben_runs.body),
        vec![
            (s("icpc_air_ben"), s("B"), pending(), Value::Null),
            (s("icpc_air_ben"), s("B"), s("judged"), json!("WrongAnswer")),
        ],
        "{}",
        ben_runs.text
    );
    assert!(
        ben_runs.body["runs"][0].get("judged_at_ms").is_none(),
        "{}",
        ben_runs.text
    );
    // Read at once after ben's, inside the shared answer's 2 s: the host
    // keeps one answer per team, so ana's read never gets ben's runs.
    let ana_runs = read_on_air(&app, &key, &format!("{base}/runs?user_id={ana_id}")).await;
    assert_eq!(ana_runs.status, 200, "{}", ana_runs.text);
    let names: Vec<String> = feed(&ana_runs.body).into_iter().map(|run| run.0).collect();
    assert!(!names.is_empty(), "{}", ana_runs.text);
    assert!(
        names.iter().all(|name| name == "icpc_air_ana"),
        "{}",
        ana_runs.text
    );
    let ben_again = read_on_air(&app, &key, &format!("{base}/runs?user_id={ben_id}")).await;
    assert_eq!(
        feed(&ben_again.body),
        feed(&ben_runs.body),
        "{}",
        ben_again.text
    );
    let bad = read_on_air(&app, &key, &format!("{base}/runs?user_id=ben")).await;
    assert_eq!(bad.status, 400, "{}", bad.text);
    assert_eq!(bad.body["code"], "icpc.BAD_TEAM", "{}", bad.text);

    // The feed paged by run id, lowest first: each run shows on a page as
    // it does on the latest-first feed, so a frozen run stays pending.
    let latest = read_on_air(&app, &key, &format!("{base}/runs")).await;
    let page = read_on_air(&app, &key, &format!("{base}/runs?after=0")).await;
    assert_eq!(page.status, 200, "{}", page.text);
    assert_eq!(page.body["held_back"], true, "{}", page.text);
    assert!(page.body.get("more").is_none(), "{}", page.text);
    let mut ids: Vec<i64> = latest.body["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|run| run["id"].as_i64().unwrap())
        .collect();
    ids.sort_unstable();
    let paged: Vec<i64> = page.body["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|run| run["id"].as_i64().unwrap())
        .collect();
    assert_eq!(paged, ids, "{}", page.text);
    for run in page.body["runs"].as_array().unwrap() {
        let same = latest.body["runs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|other| other["id"] == run["id"])
            .unwrap();
        assert_eq!(run, same, "{}", page.text);
    }
    let rest = read_on_air(&app, &key, &format!("{base}/runs?after={}", ids[1])).await;
    let rest_ids: Vec<i64> = rest.body["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|run| run["id"].as_i64().unwrap())
        .collect();
    assert_eq!(rest_ids, ids[2..], "{}", rest.text);
    let bad = read_on_air(&app, &key, &format!("{base}/runs?after=-1")).await;
    assert_eq!(bad.status, 400, "{}", bad.text);
    assert_eq!(bad.body["code"], "icpc.BAD_CURSOR", "{}", bad.text);

    // Organizers read the same feed judged; a contestant reads none.
    let res = app.get_with_token(&format!("{base}/runs"), &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["held_back"], false, "{}", res.text);
    assert_eq!(res.body["runs"][1]["verdict"], "Accepted", "{}", res.text);
    assert!(res.body["runs"][1]["judged_at_ms"].is_i64(), "{}", res.text);
    assert!(res.body["runs"][0]["id"].is_number(), "{}", res.text);
    let page = app
        .get_with_token(&format!("{base}/runs?after=0"), &admin)
        .await;
    assert_eq!(page.status, 200, "{}", page.text);
    assert_eq!(page.body["held_back"], false, "{}", page.text);
    assert!(
        page.body["runs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|run| run["status"] == "judged"),
        "{}",
        page.text
    );
    let res = app
        .get_with_token(&format!("{base}/runs?after=0"), &ana)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app.get_with_token(&format!("{base}/runs"), &ana).await;
    assert_eq!(res.status, 403, "{}", res.text);
    assert_eq!(res.body["code"], "icpc.RUNS_HIDDEN", "{}", res.text);
    let res = app.get_without_token(&format!("{base}/runs")).await;
    assert_eq!(res.status, 404, "{}", res.text);

    // A rejudge of a run in the freeze, while it waits and once it is
    // judged again.
    let res = app
        .post_with_token(
            &format!("/api/v1/submissions/{rejudged}/rejudge"),
            &json!({}),
            &admin,
        )
        .await;
    assert!(res.status == 200 || res.status == 202, "{}", res.text);
    on_air_is_frozen("rejudging").await;
    app.wait_for_rejudge_applied(rejudged, &admin, 60).await;
    on_air_is_frozen("rejudged").await;

    // The contest paused again now: the end moves later, the freeze stays.
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest_id}/pause"),
            &json!({}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    on_air_is_frozen("paused").await;
}

/// The cells a ceremony feed shows opened (solved or rejected), and its rows
/// with a final place.
fn ceremony_counts(feed: &Value) -> (usize, usize) {
    let rows = feed["rows"]
        .as_array()
        .unwrap_or_else(|| panic!("rows: {feed}"));
    let opened = rows
        .iter()
        .flat_map(|r| r["cells"].as_array().unwrap())
        .filter(|c| c["status"] == "solved" || c["status"] == "rejected")
        .count();
    let placed = rows.iter().filter(|r| r.get("rank").is_some()).count();
    (opened, placed)
}

/// The ceremony on air: a broadcast key reads the board the presenter's last
/// press shows and nothing past it. Before a start it is the frozen board;
/// an arm opens no cell, each resolve one; no row has a place or an award
/// before its own step. A step back lands, a late write does not, and a
/// second presenter moves it only by taking over. A rejudge after the start
/// changes nothing on air, and the presenter is told the board changed.
#[tokio::test(flavor = "multi_thread")]
async fn the_ceremony_on_air_shows_only_what_the_presenter_revealed() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_cer_admin", "password", "admin")
        .await;
    let ana = app
        .create_authenticated_user("icpc_cer_ana", "password")
        .await;
    let ben = app
        .create_authenticated_user("icpc_cer_ben", "password")
        .await;
    let problem_a = app.create_problem(&admin, "Ceremony A").await;
    let problem_b = app.create_problem(&admin, "Ceremony B").await;
    let contest_id = app
        .create_typed_contest(&admin, "Ceremony Contest", "icpc", true, false)
        .await;
    for (problem_id, label) in [(problem_a, "A"), (problem_b, "B")] {
        app.add_problem_to_contest_with_label(contest_id, problem_id, label, &admin)
            .await;
    }
    app.register_for_contest(contest_id, &ana).await;
    app.register_for_contest(contest_id, &ben).await;
    let config_path = format!("/api/v1/contests/{contest_id}/config/icpc/contest");
    let put = app
        .put_with_token(
            &config_path,
            &json!({"config": {"public_standings": true, "freeze_minutes": 60}}),
            &admin,
        )
        .await;
    assert_eq!(put.status, 200, "{}", put.text);
    app.set_enablement(&config_path, Some(true), &admin).await;

    // 300 minutes, freeze from minute 240, ended 10 minutes ago.
    let now = whole_second_now();
    let start = now - Duration::minutes(310);
    schedule_with_pauses(&app, contest_id, start, 300, &[]).await;
    let at = |m: i64| start + Duration::minutes(m);
    let ana_id = user_id_by_username(&app, "icpc_cer_ana").await;
    let ben_id = user_id_by_username(&app, "icpc_cer_ben").await;
    // Before the freeze: ana solves A. In it: ben solves A and B, ana
    // fails B.
    for (user_id, problem_id, verdict, minute) in [
        (ana_id, problem_a, Verdict::Accepted, 30),
        (ben_id, problem_a, Verdict::Accepted, 250),
        (ben_id, problem_b, Verdict::Accepted, 260),
        (ana_id, problem_b, Verdict::WrongAnswer, 270),
    ] {
        seed_current_icpc_submission(
            &app,
            user_id,
            problem_id,
            contest_id,
            verdict,
            at(minute),
            1,
        )
        .await;
    }

    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest_id}/broadcast-keys"),
            &json!({ "label": "OBS" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let key = res.body["key"].as_str().unwrap().to_string();
    let base = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}");
    let on_air = || async {
        let res = read_on_air(&app, &key, &format!("{base}/ceremony")).await;
        assert_eq!(res.status, 200, "{}", res.text);
        res.body
    };
    let write = |body: Value| {
        let (app, admin, base) = (&app, &admin, &base);
        async move {
            app.post_with_token(&format!("{base}/ceremony"), &body, admin)
                .await
        }
    };

    // Before a start: the frozen board, only the solve before the freeze
    // opened, no place.
    let before = on_air().await;
    assert_eq!(before["started"], json!(false), "{before}");
    assert_eq!(ceremony_counts(&before), (1, 0), "{before}");

    // Only organizers drive it.
    let team = app
        .post_with_token(
            &format!("{base}/ceremony"),
            &json!({"action": "stop", "presenter": "x"}),
            &ana,
        )
        .await;
    assert_eq!(team.status, 403, "{}", team.text);

    let resolver = app
        .get_with_token(&format!("{base}/resolver"), &admin)
        .await;
    assert_eq!(resolver.status, 200, "{}", resolver.text);
    assert_eq!(resolver.body["ceremony"], Value::Null, "{}", resolver.text);
    let steps = resolver.body["steps"].as_array().unwrap().clone();
    let reveals: Vec<usize> = steps
        .iter()
        .enumerate()
        .filter(|(_, s)| s["kind"] == "reveal")
        .map(|(i, _)| i)
        .collect();
    assert_eq!(reveals.len(), 3, "{}", resolver.text);

    let medals = json!({"gold": 1, "silver": 0, "bronze": 0});
    let res = write(json!({
        "action": "start", "presenter": "p1", "seq": 1,
        "spot": {"at": "start"}, "medals": medals,
    }))
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let started = on_air().await;
    assert_eq!(started["started"], json!(true), "{started}");
    assert_eq!(ceremony_counts(&started), (1, 0), "{started}");

    // Each arm opens nothing, each resolve one cell; no place yet.
    let mut seq = 1;
    for (k, &step) in reveals.iter().enumerate() {
        for (beat, opened) in [("arm", 1 + k), ("resolve", 2 + k)] {
            seq += 1;
            let res = write(json!({
                "action": "move", "presenter": "p1", "seq": seq,
                "spot": {"at": "beat", "step": step, "beat": beat},
            }))
            .await;
            assert_eq!(res.status, 200, "{}", res.text);
            let feed = on_air().await;
            let (shown, placed) = ceremony_counts(&feed);
            assert_eq!(shown, opened, "{beat} of step {step}: {feed}");
            let finalized_before = steps[..step]
                .iter()
                .filter(|s| s["kind"] == "finalize")
                .count();
            assert_eq!(placed, finalized_before, "{beat} of step {step}: {feed}");
            assert!(
                feed["rows"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|r| r.get("award").is_none()),
                "{feed}"
            );
            assert_eq!(
                feed["focus"]["moment"],
                json!(if beat == "arm" { "armed" } else { "revealed" })
            );
        }
    }

    // A step back lands; a late write of an earlier number does not.
    seq += 1;
    let back = write(json!({
        "action": "move", "presenter": "p1", "seq": seq, "spot": {"at": "start"},
    }))
    .await;
    assert_eq!(back.status, 200, "{}", back.text);
    let late = write(json!({
        "action": "move", "presenter": "p1", "seq": seq - 1,
        "spot": {"at": "end"},
    }))
    .await;
    assert_eq!(late.status, 200, "{}", late.text);
    assert_eq!(
        late.body["ceremony"]["spot"],
        json!({"at": "start"}),
        "{}",
        late.text
    );
    assert_eq!(ceremony_counts(&on_air().await), (1, 0));

    // A second presenter is refused until it takes over.
    let other = write(json!({
        "action": "move", "presenter": "p2", "seq": 1, "spot": {"at": "end"},
    }))
    .await;
    assert_eq!(other.status, 409, "{}", other.text);
    assert_eq!(
        other.body["code"],
        json!("icpc.CEREMONY_TAKEN"),
        "{}",
        other.text
    );
    let taken = write(json!({
        "action": "move", "presenter": "p2", "seq": 1, "spot": {"at": "end"},
        "take_over": true,
    }))
    .await;
    assert_eq!(taken.status, 200, "{}", taken.text);
    let end = on_air().await;
    assert_eq!(end["ended"], json!(true), "{end}");
    assert_eq!(ceremony_counts(&end), (4, 2), "{end}");
    assert_eq!(end["rows"][0]["award"]["id"], json!("gold"), "{end}");
    assert_eq!(end["rows"][1].get("award"), None, "{end}");

    // A rejudge after the start: on air keeps the pinned board, and the
    // presenter reads the pinned steps with word that the board changed.
    seed_current_icpc_submission(
        &app,
        ana_id,
        problem_b,
        contest_id,
        Verdict::Accepted,
        at(280),
        1,
    )
    .await;
    let pinned = app
        .get_with_token(&format!("{base}/resolver"), &admin)
        .await;
    assert_eq!(pinned.body["steps"], json!(steps), "{}", pinned.text);
    assert_eq!(
        pinned.body["ceremony"]["board_changed"],
        json!(true),
        "{}",
        pinned.text
    );
    assert_eq!(ceremony_counts(&on_air().await), (4, 2));

    // A start sent again late (a retry after a timeout) neither re-pins nor
    // puts the cursor back; a later start moves the ceremony on its pin.
    let resent = write(json!({
        "action": "start", "presenter": "p2", "seq": 1,
        "spot": {"at": "start"}, "medals": medals,
    }))
    .await;
    assert_eq!(resent.status, 200, "{}", resent.text);
    assert_eq!(resent.body["ceremony"]["spot"], json!({"at": "end"}));
    assert_eq!(ceremony_counts(&on_air().await), (4, 2));
    let again = write(json!({
        "action": "start", "presenter": "p2", "seq": 2,
        "spot": {"at": "start"}, "medals": medals,
    }))
    .await;
    assert_eq!(again.status, 200, "{}", again.text);
    let kept = app
        .get_with_token(&format!("{base}/resolver"), &admin)
        .await;
    assert_eq!(kept.body["steps"], json!(steps), "{}", kept.text);
    assert_eq!(kept.body["ceremony"]["board_changed"], json!(true));
    assert_eq!(ceremony_counts(&on_air().await), (1, 0));

    // Only an explicit restart pins the board as it stands now.
    let restart = write(json!({
        "action": "start", "presenter": "p2", "seq": 3, "restart": true,
        "spot": {"at": "start"}, "medals": medals,
    }))
    .await;
    assert_eq!(restart.status, 200, "{}", restart.text);
    let repinned = app
        .get_with_token(&format!("{base}/resolver"), &admin)
        .await;
    assert_eq!(repinned.body["ceremony"]["board_changed"], json!(false));
    assert_ne!(repinned.body["steps"], json!(steps), "{}", repinned.text);

    // Stopped, the board on air is the viewer's own board again.
    let stop = write(json!({"action": "stop", "presenter": "p2"})).await;
    assert_eq!(stop.status, 200, "{}", stop.text);
    assert_eq!(on_air().await["started"], json!(false));

    // A start that died before its cursor landed leaves its pin behind: the
    // next start goes on air all the same, even under the very same id.
    plugin_storage::ActiveModel {
        plugin_id: Set("icpc".into()),
        collection: Set("default".into()),
        revision: Set(0),
        key: Set(format!("ceremony_pin:{contest_id}:1-p9-1")),
        data: Set(json!("{}")),
        created_at: Set(now),
    }
    .insert(&app.db)
    .await
    .expect("plant an orphan pin");
    let fresh = write(json!({
        "action": "start", "presenter": "p9", "seq": 1,
        "spot": {"at": "start"}, "medals": medals,
    }))
    .await;
    assert_eq!(fresh.status, 200, "{}", fresh.text);
    assert_eq!(on_air().await["started"], json!(true));

    // A presenter names a storage key: only a plain id is taken.
    let odd = write(json!({
        "action": "move", "presenter": "p9:x", "seq": 2, "spot": {"at": "end"},
    }))
    .await;
    assert_eq!(odd.status, 400, "{}", odd.text);
}

/// Whether a contest's results are held, as a route that asks reads it: the
/// rule icpc declares follows its board. Held inside the window, still held
/// after an end moved later with no board read first (the query records
/// where the window opened), held after the end, and open once revealed.
#[tokio::test]
async fn the_results_hold_follows_the_freeze_through_an_extension_and_the_reveal() {
    use broccoli_server_sdk::types::ResultsHeld;
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_hold_admin", "password", "admin")
        .await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC Hold Contest", "icpc", true, true)
        .await;
    open_icpc_freeze_window(&app, contest_id, &admin).await;
    let held = || server::services::results_hold::results_held(app.state(), contest_id);
    assert_eq!(held().await, ResultsHeld::Held, "inside the window");
    let cut = plugin_storage::Entity::find()
        .filter(plugin_storage::Column::PluginId.eq("icpc"))
        .filter(plugin_storage::Column::Key.eq(format!("freeze_cut:{contest_id}")))
        .one(&app.db)
        .await
        .expect("query the freeze cut");
    assert!(cut.is_some(), "the query records where the window opened");

    let contest_path = format!("/api/v1/contests/{contest_id}");
    let current = app.get_with_token(&contest_path, &admin).await;
    let end: chrono::DateTime<Utc> = current.body["end_time"].as_str().unwrap().parse().unwrap();
    let extended = app
        .patch_with_token(
            &contest_path,
            &json!({"end_time": (end + Duration::minutes(20)).to_rfc3339()}),
            &admin,
        )
        .await;
    assert_eq!(extended.status, 200, "{}", extended.text);
    assert_eq!(held().await, ResultsHeld::Held, "an end moved later");

    let ended = app
        .patch_with_token(
            &contest_path,
            &json!({"end_time": (Utc::now() - Duration::minutes(1)).to_rfc3339()}),
            &admin,
        )
        .await;
    assert_eq!(ended.status, 200, "{}", ended.text);
    assert_eq!(
        held().await,
        ResultsHeld::Held,
        "after the end, before the reveal"
    );

    let base = format!("/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}");
    let revealed = app
        .post_with_token(&format!("{base}/reveal"), &json!({}), &admin)
        .await;
    assert_eq!(revealed.status, 200, "{}", revealed.text);
    assert_eq!(held().await, ResultsHeld::Open, "revealed");
}

/// Private standings keep every other team's results from contestants while
/// the contest runs, so the results hold follows them: held while it runs,
/// open the moment public standings are saved, held again once they are
/// saved private, and open after the end.
#[tokio::test]
async fn the_results_hold_follows_private_standings() {
    use broccoli_server_sdk::types::ResultsHeld;
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("icpc_private_hold_admin", "password", "admin")
        .await;
    let contest_id = app
        .create_typed_contest(&admin, "ICPC Private Hold", "icpc", true, true)
        .await;
    let config_path = format!("/api/v1/contests/{contest_id}/config/icpc/contest");
    let save = |public: bool| {
        let (app, admin, path) = (&app, &admin, &config_path);
        async move {
            let res = app
                .put_with_token(
                    path,
                    &json!({ "config": { "public_standings": public, "freeze_minutes": 0 } }),
                    admin,
                )
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            app.set_enablement(path, Some(true), admin).await;
        }
    };
    let held = || server::services::results_hold::results_held(app.state(), contest_id);

    save(false).await;
    assert_eq!(held().await, ResultsHeld::Held, "private, running");
    // Each save drops the rule every server keeps: the next read has it.
    save(true).await;
    assert_eq!(held().await, ResultsHeld::Open, "public, running");
    save(false).await;
    assert_eq!(held().await, ResultsHeld::Held, "private again");

    let ended = app
        .patch_with_token(
            &format!("/api/v1/contests/{contest_id}"),
            &json!({ "end_time": (Utc::now() - Duration::minutes(1)).to_rfc3339() }),
            &admin,
        )
        .await;
    assert_eq!(ended.status, 200, "{}", ended.text);
    assert_eq!(held().await, ResultsHeld::Open, "private, after the end");
}
