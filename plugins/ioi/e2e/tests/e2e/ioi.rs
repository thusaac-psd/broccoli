use broccoli_server_sdk::permissions as perm;
use chrono::{Duration, TimeZone, Utc};
use common::{SubmissionStatus, Verdict};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::{Value, json};
use server::entity::{plugin_storage, submission, submission_judgement, test_case_result, user};

use crate::common::{CPP_SUM, E2eTestApp, TestResponse};

async fn seed_accepted_ioi_submission(
    app: &E2eTestApp,
    username: &str,
    problem_id: i32,
    contest_id: i32,
    score: f64,
) -> i32 {
    seed_ioi_submission(
        app,
        username,
        problem_id,
        contest_id,
        SubmissionStatus::Judged,
        Verdict::Accepted,
        score,
    )
    .await
}

/// Tokens are spent only in the contestant's own contest time. A late
/// starter keeps the contest's phase running past everyone else's end, and
/// an on-time contestant cannot spend a token then to change their score.
#[tokio::test(flavor = "multi_thread")]
async fn an_on_time_contestant_cannot_spend_a_token_after_their_own_end() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_window_admin", "password", "admin")
        .await;
    let on_time = app
        .create_authenticated_user("ioi_window_on_time", "password")
        .await;
    let late = app
        .create_authenticated_user("ioi_window_late", "password")
        .await;
    let problem_id = app.create_problem(&admin, "IOI Window").await;
    let contest_id = app
        .create_typed_contest(&admin, "IOI Window", "ioi", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &on_time).await;
    app.register_for_contest(contest_id, &late).await;
    set_ioi_contest_config(
        &app,
        contest_id,
        &admin,
        json!({ "tokens": { "mode": "fixed_budget", "initial": 2 } }),
    )
    .await;
    let sub_id =
        seed_accepted_ioi_submission(&app, "ioi_window_on_time", problem_id, contest_id, 40.0)
            .await;
    let late_id = user::Entity::find()
        .filter(user::Column::Username.eq("ioi_window_late"))
        .one(&app.db)
        .await
        .expect("query contestant")
        .expect("contestant exists")
        .id;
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

    // A 60-minute contest that started 70 minutes ago: the on-time
    // contestant ended 10 minutes ago, the late one runs 20 minutes more.
    let start = Utc::now() - Duration::minutes(70);
    let mut row: server::entity::contest::ActiveModel =
        server::entity::contest::Entity::find_by_id(contest_id)
            .one(&app.db)
            .await
            .expect("query contest")
            .expect("contest exists")
            .into();
    row.start_time = Set(start);
    row.end_time = Set(start + Duration::minutes(60));
    row.activate_time = Set(Some(start - Duration::minutes(1)));
    row.deactivate_time = Set(None);
    row.update(&app.db).await.expect("schedule the contest");
    let contest = app
        .get_with_token(&format!("/api/v1/contests/{contest_id}"), &admin)
        .await;
    assert_eq!(contest.body["phase"], "running", "{}", contest.text);

    let res = app
        .post_with_token(
            &format!(
                "/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/submissions/{sub_id}/token"
            ),
            &json!({}),
            &on_time,
        )
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    assert_eq!(res.body["code"], "ioi.CONTEST_NOT_RUNNING", "{}", res.text);
}

/// A submission whose current judgement is finalized as `verdict` and
/// `score`, while the submission itself shows `status`.
pub(crate) async fn seed_ioi_submission(
    app: &E2eTestApp,
    username: &str,
    problem_id: i32,
    contest_id: i32,
    status: SubmissionStatus,
    verdict: Verdict,
    score: f64,
) -> i32 {
    let user_model = user::Entity::find()
        .filter(user::Column::Username.eq(username))
        .one(&app.db)
        .await
        .expect("query contestant")
        .expect("contestant should exist");
    let now = Utc::now();
    let submission = submission::ActiveModel {
        files: Set(json!([{ "filename": "main.cpp", "content": CPP_SUM }])),
        language: Set("cpp".into()),
        user_id: Set(user_model.id),
        problem_id: Set(problem_id),
        contest_id: Set(Some(contest_id)),
        contest_type: Set("ioi".into()),
        status: Set(status),
        verdict: Set(Some(verdict.clone())),
        score: Set(Some(score)),
        time_used: Set(Some(10)),
        memory_used: Set(Some(256)),
        judge_epoch: Set(1),
        max_judge_epoch: Set(1),
        created_at: Set(now),
        judged_at: Set(Some(now)),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert IOI submission");

    submission_judgement::ActiveModel {
        submission_id: Set(submission.id),
        version: Set(1),
        is_current: Set(true),
        is_finalized: Set(true),
        triggered_by_user_id: Set(None),
        status: Set(SubmissionStatus::Judged),
        verdict: Set(Some(verdict)),
        score: Set(Some(score)),
        time_used: Set(Some(10)),
        memory_used: Set(Some(256)),
        judge_epoch: Set(1),
        created_at: Set(now),
        finalized_at: Set(Some(now)),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert IOI judgement");

    submission.id
}

/// Sets the contest's IOI rules to `config`, every other setting taking the
/// schema's default.
pub(crate) async fn set_ioi_contest_config(
    app: &E2eTestApp,
    contest_id: i32,
    admin: &str,
    config: Value,
) {
    let config_path = format!("/api/v1/contests/{contest_id}/config/ioi/contest");
    let res = app
        .put_with_token(&config_path, &json!({ "config": config }), admin)
        .await;
    assert_eq!(res.status, 200, "set the IOI contest config: {}", res.text);
    app.set_enablement(&config_path, Some(true), admin).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ioi_contest_type_registered() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("ioi_admin1", "password", "admin")
        .await;
    let contest_id = app
        .create_typed_contest(&admin, "IOI Contest 1", "ioi", true, true)
        .await;
    assert!(contest_id > 0, "Should successfully create an IOI contest");
}

#[tokio::test(flavor = "multi_thread")]
async fn ioi_scoreboard_reflects_judged_submission() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("ioi_admin3", "password", "admin")
        .await;
    let contestant = app.create_authenticated_user("ioi_user3", "password").await;

    let problem_id = app.create_problem(&admin, "IOI Problem 3").await;

    let contest_id = app
        .create_typed_contest(&admin, "IOI Contest 3", "ioi", true, true)
        .await;
    set_ioi_contest_config(
        &app,
        contest_id,
        &admin,
        json!({ "scoring_mode": "max_submission" }),
    )
    .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant).await;

    seed_accepted_ioi_submission(&app, "ioi_user3", problem_id, contest_id, 100.0).await;

    let scoreboard_path = format!("/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/scoreboard");
    let res = app.get_with_token(&scoreboard_path, &contestant).await;
    assert_eq!(res.status, 200, "Scoreboard request failed: {}", res.text);

    let rows = &res.body["rankings"];
    assert!(rows.is_array(), "rows should be an array");
    let rankings_arr = rows.as_array().unwrap();
    assert!(
        !rankings_arr.is_empty(),
        "Scoreboard should have at least one entry after a judged submission"
    );
    assert!(
        rankings_arr[0]["username"].is_string(),
        "Row should have a username"
    );
}

/// A board reads only what a submission stands at: a newer submission whose
/// current judgement is a system error the retry may still take back (the
/// submission shows it in flight) leaves the cell at the last standing score.
#[tokio::test(flavor = "multi_thread")]
async fn a_retryable_system_error_leaves_the_last_standing_score_on_the_board() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_standing_admin", "password", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("ioi_standing_user", "password")
        .await;
    let problem_id = app.create_problem(&admin, "IOI Standing").await;
    let contest_id = app
        .create_typed_contest(&admin, "IOI Standing", "ioi", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant).await;
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest_id}/config/ioi/contest"),
            &json!({ "config": { "scoring_mode": "best_tokened_or_last" } }),
            &admin,
        )
        .await;
    app.set_enablement(
        &format!("/api/v1/contests/{contest_id}/config/ioi/contest"),
        Some(true),
        &admin,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    seed_accepted_ioi_submission(&app, "ioi_standing_user", problem_id, contest_id, 70.0).await;
    seed_ioi_submission(
        &app,
        "ioi_standing_user",
        problem_id,
        contest_id,
        SubmissionStatus::Running,
        Verdict::SystemError,
        0.0,
    )
    .await;

    let board = app
        .get_with_token(
            &format!("/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/scoreboard"),
            &admin,
        )
        .await;
    assert_eq!(board.status, 200, "{}", board.text);
    assert_eq!(
        board.body["rankings"][0]["total_score"].as_f64(),
        Some(70.0),
        "{}",
        board.text
    );
}

/// A board stays live after its contest ends while any submission is still
/// being judged, so a last-minute submission reaches it, and stops once
/// every submission stands.
#[tokio::test(flavor = "multi_thread")]
async fn a_board_stays_live_after_the_end_until_every_submission_stands() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_live_admin", "password", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("ioi_live_user", "password")
        .await;
    let problem_id = app.create_problem(&admin, "IOI Live").await;
    let contest_id = app
        .create_typed_contest(&admin, "IOI Live", "ioi", true, true)
        .await;
    set_ioi_contest_config(
        &app,
        contest_id,
        &admin,
        json!({ "scoring_mode": "max_submission" }),
    )
    .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant).await;
    let sub_id = seed_ioi_submission(
        &app,
        "ioi_live_user",
        problem_id,
        contest_id,
        SubmissionStatus::Running,
        Verdict::Accepted,
        100.0,
    )
    .await;
    let now = Utc::now();
    let mut ended: server::entity::contest::ActiveModel =
        server::entity::contest::Entity::find_by_id(contest_id)
            .one(&app.db)
            .await
            .expect("query contest")
            .expect("contest exists")
            .into();
    ended.start_time = Set(now - Duration::hours(2));
    ended.end_time = Set(now - Duration::minutes(1));
    ended.update(&app.db).await.expect("end the contest");

    let path = format!("/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/scoreboard");
    let board = app.get_with_token(&path, &admin).await;
    assert_eq!(board.status, 200, "{}", board.text);
    assert_eq!(board.body["phase"], "after", "{}", board.text);
    assert_eq!(
        board.body["live"],
        json!(true),
        "judging is pending: {}",
        board.text
    );

    let mut judged: submission::ActiveModel = submission::Entity::find_by_id(sub_id)
        .one(&app.db)
        .await
        .expect("query submission")
        .expect("the submission exists")
        .into();
    judged.status = Set(SubmissionStatus::Judged);
    judged.update(&app.db).await.expect("judge the submission");
    app.forget_shared_reads();
    let board = app.get_with_token(&path, &admin).await;
    assert_eq!(
        board.body["live"],
        json!(false),
        "every submission stands: {}",
        board.text
    );
}

/// At `feedback_level = "none"` a contestant reads no score off the
/// scoreboard, their own row included: no totals, no score times, and no
/// ranks or score order to read them from. Staff still see every score.
#[tokio::test(flavor = "multi_thread")]
async fn ioi_feedback_none_withholds_every_score_on_the_scoreboard() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_none_board_admin", "password", "admin")
        .await;
    let low = app
        .create_authenticated_user("ioi_none_board_a", "password")
        .await;
    let high = app
        .create_authenticated_user("ioi_none_board_b", "password")
        .await;
    let problem_id = app.create_problem(&admin, "IOI None Board").await;
    let contest_id = app
        .create_typed_contest(&admin, "IOI None Board", "ioi", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &low).await;
    app.register_for_contest(contest_id, &high).await;
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest_id}/config/ioi/contest"),
            &json!({
                "config": {
                    "scoring_mode": "max_submission",
                    "feedback_level": "none",
                    "scoreboard_visibility": "all_contest_viewers"
                }
            }),
            &admin,
        )
        .await;
    app.set_enablement(
        &format!("/api/v1/contests/{contest_id}/config/ioi/contest"),
        Some(true),
        &admin,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    seed_accepted_ioi_submission(&app, "ioi_none_board_a", problem_id, contest_id, 10.0).await;
    seed_accepted_ioi_submission(&app, "ioi_none_board_b", problem_id, contest_id, 90.0).await;

    let path = format!("/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/scoreboard");
    let board = app.get_with_token(&path, &low).await;
    assert_eq!(board.status, 200, "{}", board.text);
    let rows = board.body["rankings"].as_array().expect("rankings");
    let names: Vec<&str> = rows
        .iter()
        .map(|r| r["username"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["ioi_none_board_a", "ioi_none_board_b"],
        "{}",
        board.text
    );
    for row in rows {
        for field in ["total_score", "total_time_seconds", "problems"] {
            assert!(
                row.get(field).is_none(),
                "{field} is withheld: {}",
                board.text
            );
        }
        assert_eq!(row["rank"], json!(null), "{}", board.text);
    }

    let staff = app.get_with_token(&path, &admin).await;
    assert_eq!(staff.status, 200, "{}", staff.text);
    let rows = staff.body["rankings"].as_array().expect("rankings");
    assert_eq!(rows[0]["username"], "ioi_none_board_b", "{}", staff.text);
    assert_eq!(
        rows[0]["total_score"].as_f64(),
        Some(90.0),
        "{}",
        staff.text
    );
    assert_eq!(rows[0]["rank"], json!(1), "{}", staff.text);
}

/// At `feedback_level = "none"` a contestant reads a submission's scores
/// nowhere until a token unlocks that one submission or the contest ends:
/// the subtask-scores route and the problem's submission status follow the
/// same rule.
#[tokio::test(flavor = "multi_thread")]
async fn ioi_feedback_none_shows_a_submissions_scores_only_by_token_or_after_the_contest() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_none_scores_admin", "password", "admin")
        .await;
    let tokened = app
        .create_authenticated_user("ioi_none_scores_a", "password")
        .await;
    let plain = app
        .create_authenticated_user("ioi_none_scores_b", "password")
        .await;
    let problem_id = app.create_problem(&admin, "IOI None Scores").await;
    app.create_test_case_with(problem_id, "2\n1 2", "3\n", 100, false, &admin)
        .await;
    let contest_id = app
        .create_typed_contest(&admin, "IOI None Scores", "ioi", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &tokened).await;
    app.register_for_contest(contest_id, &plain).await;
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest_id}/config/ioi/contest"),
            &json!({
                "config": {
                    "scoring_mode": "max_submission",
                    "feedback_level": "none",
                    "tokens": { "mode": "fixed_budget", "initial": 1 }
                }
            }),
            &admin,
        )
        .await;
    app.set_enablement(
        &format!("/api/v1/contests/{contest_id}/config/ioi/contest"),
        Some(true),
        &admin,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);

    let mut subs = Vec::new();
    for who in [&tokened, &plain] {
        let sub_id = app
            .create_contest_submission(contest_id, problem_id, who, "cpp", CPP_SUM)
            .await;
        let judged = app.wait_for_submission_terminal(sub_id, &admin, 60).await;
        assert_eq!(judged.body["status"], "Judged", "{}", judged.text);
        subs.push(sub_id);
    }
    app.judging_idle().await;

    let base = format!("/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}");
    let shown = |who: &str, sub_id: i32| {
        let app = &app;
        let base = &base;
        let who = who.to_string();
        async move {
            let scores = app
                .get_with_token(&format!("{base}/submissions/{sub_id}/subtask-scores"), &who)
                .await;
            assert_eq!(scores.status, 200, "{}", scores.text);
            let status = app
                .get_with_token(
                    &format!("{base}/problems/{problem_id}/submission-status"),
                    &who,
                )
                .await;
            assert_eq!(status.status, 200, "{}", status.text);
            (
                !scores.body["subtasks"].is_null(),
                !status.body["last_submission_score"].is_null(),
            )
        }
    };

    // The level the problem's config names is the one its result pages render.
    let level = || async {
        let config = app
            .get_with_token(&format!("{base}/problems/{problem_id}/config"), &plain)
            .await;
        assert_eq!(config.status, 200, "{}", config.text);
        config.body["feedback_level"].clone()
    };
    assert_eq!(level().await, "none");
    for (who, sub_id) in [(&tokened, subs[0]), (&plain, subs[1])] {
        assert_eq!(shown(who, sub_id).await, (false, false), "withheld");
        // The owner's own submission says it is withheld, never "judged"
        // without a verdict.
        let own = app
            .get_with_token(&format!("/api/v1/submissions/{sub_id}"), who)
            .await;
        assert_eq!(own.status, 200, "{}", own.text);
        assert_eq!(
            own.body["withheld"],
            json!({ "reason": "hidden" }),
            "{}",
            own.text
        );
        assert_eq!(own.body["status"], json!(null), "{}", own.text);
    }
    // The token panel offers a token from what the route says is usable,
    // never from the withheld status: the owner's judged, untokened
    // submissions, each with its problem.
    let usable = |who: &str| {
        let app = &app;
        let base = &base;
        let who = who.to_string();
        async move {
            let res = app
                .get_with_token(&format!("{base}/token-status"), &who)
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            res.body["usable_submissions"].clone()
        }
    };
    assert_eq!(
        usable(&tokened).await,
        json!([{ "submission_id": subs[0], "problem_id": problem_id }])
    );
    let spent = app
        .post_with_token(
            &format!("{base}/submissions/{}/token", subs[0]),
            &json!({}),
            &tokened,
        )
        .await;
    assert_eq!(spent.status, 200, "{}", spent.text);
    assert_eq!(shown(&tokened, subs[0]).await, (true, true), "the token");
    let own = app
        .get_with_token(&format!("/api/v1/submissions/{}", subs[0]), &tokened)
        .await;
    assert_eq!(own.body["withheld"], json!(null), "{}", own.text);
    assert_eq!(own.body["status"], "Judged", "{}", own.text);
    assert_eq!(shown(&plain, subs[1]).await, (false, false), "no token");
    assert_eq!(usable(&tokened).await, json!([]), "the token is spent");

    let now = Utc::now();
    let mut ended: server::entity::contest::ActiveModel =
        server::entity::contest::Entity::find_by_id(contest_id)
            .one(&app.db)
            .await
            .expect("query contest")
            .expect("contest exists")
            .into();
    ended.start_time = Set(now - Duration::hours(2));
    ended.end_time = Set(now - Duration::minutes(1));
    ended.update(&app.db).await.expect("end the contest");
    assert_eq!(
        shown(&plain, subs[1]).await,
        (true, true),
        "after the contest"
    );
    assert_eq!(level().await, "full", "after the contest");
}

/// An IOI contest scored by the sum of best subtasks, with one problem of two
/// cases (40 and 60 points) and one judged correct submission: the admin's
/// token, the contest, the problem and the submission.
async fn judged_sum_best_subtask_submission(
    app: &E2eTestApp,
    name: &str,
) -> (String, i32, i32, i32) {
    let admin = app
        .create_user_with_role(&format!("{name}_admin"), "password", "admin")
        .await;
    let contestant = app
        .create_authenticated_user(&format!("{name}_user"), "password")
        .await;
    let problem_id = app.create_problem(&admin, name).await;
    app.create_test_case_with(problem_id, "2\n1 2", "3\n", 40, false, &admin)
        .await;
    app.create_test_case_with(problem_id, "3\n1 2 3", "6\n", 60, false, &admin)
        .await;
    let contest_id = app
        .create_typed_contest(&admin, name, "ioi", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant).await;
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest_id}/config/ioi/contest"),
            &json!({ "config": { "scoring_mode": "sum_best_subtask" } }),
            &admin,
        )
        .await;
    app.set_enablement(
        &format!("/api/v1/contests/{contest_id}/config/ioi/contest"),
        Some(true),
        &admin,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);

    let sub_id = app
        .create_contest_submission(contest_id, problem_id, &contestant, "cpp", CPP_SUM)
        .await;
    let judged = app.wait_for_submission_terminal(sub_id, &admin, 60).await;
    assert_eq!(judged.body["status"], "Judged", "{}", judged.text);
    app.judging_idle().await;
    (admin, contest_id, problem_id, sub_id)
}

/// A judged submission's subtask scores, read back by the subtask-scores
/// route and by the sum-best-subtask scoreboard, are the ones judging gave it.
#[tokio::test(flavor = "multi_thread")]
async fn a_judged_ioi_submission_reads_back_the_subtask_scores_it_was_judged_with() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest_id, _, sub_id) =
        judged_sum_best_subtask_submission(&app, "ioi_readback").await;

    let scores = app
        .get_with_token(
            &format!(
                "/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/submissions/{sub_id}/subtask-scores"
            ),
            &admin,
        )
        .await;
    assert_eq!(scores.status, 200, "{}", scores.text);
    assert_eq!(
        scores.body["subtasks"][0]["score"].as_f64(),
        Some(100.0),
        "{}",
        scores.text
    );

    let board = app
        .get_with_token(
            &format!("/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/scoreboard"),
            &admin,
        )
        .await;
    assert_eq!(board.status, 200, "{}", board.text);
    assert_eq!(
        board.body["rankings"][0]["total_score"].as_f64(),
        Some(100.0),
        "{}",
        board.text
    );
}

/// On a new install, test case ids count from 1 as labels do, so a case's
/// label is another case's id. Every case is still judged and scored, by the
/// default subtask and by one whose members are written as labels.
#[tokio::test(flavor = "multi_thread")]
async fn a_case_whose_label_is_another_cases_id_is_judged_and_scored() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_label_admin", "password", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("ioi_label_user", "password")
        .await;
    let problem_id = app.create_problem(&admin, "IOI Labels").await;
    // The sample takes the first id, so each label is the id of the case
    // before. The solution fails the case labelled "2" alone.
    let mut ids = Vec::new();
    for (label, expected, is_sample) in [
        ("sample", "3\n", true),
        ("1", "3\n", false),
        ("2", "4\n", false),
        ("3", "3\n", false),
    ] {
        let res = app
            .post_with_token(
                &format!("/api/v1/problems/{problem_id}/test-cases"),
                &json!({
                    "input": "2\n1 2",
                    "expected_output": expected,
                    "score": if is_sample { 0 } else { 10 },
                    "is_sample": is_sample,
                    "label": label,
                }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
        ids.push(res.id());
    }
    assert_eq!(ids, [1, 2, 3, 4], "a new install's ids count from 1");
    let contest_id = app
        .create_typed_contest(&admin, "IOI Labels Contest", "ioi", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant).await;

    let by_labels = json!([{
        "name": "All",
        "scoring_method": "sum",
        "max_score": 30,
        "test_cases": ["1", "2", "3"],
    }]);
    for configured in [None, Some(by_labels)] {
        if let Some(subtasks) = &configured {
            let res = app
                .put_with_token(
                    &format!("/api/v1/contests/{contest_id}/problems/{problem_id}/config/ioi/task"),
                    &json!({ "config": { "subtasks": subtasks } }),
                    &admin,
                )
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            let issues = app
                .get_with_token(
                    &format!("/api/v1/problems/{problem_id}/config/issues"),
                    &admin,
                )
                .await;
            assert!(
                task_issue_keys(&issues.body, contest_id, problem_id).is_empty(),
                "{}",
                issues.text
            );
        }
        let sub_id = app
            .create_contest_submission(contest_id, problem_id, &contestant, "cpp", CPP_SUM)
            .await;
        let judged = app.wait_for_submission_terminal(sub_id, &admin, 60).await;
        assert_eq!(judged.body["status"], "Judged", "{}", judged.text);
        app.judging_idle().await;
        let scores = app
            .get_with_token(
                &format!(
                    "/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/submissions/{sub_id}/subtask-scores"
                ),
                &admin,
            )
            .await;
        assert_eq!(scores.status, 200, "{}", scores.text);
        assert_eq!(
            scores.body["subtasks"][0]["score"].as_f64(),
            Some(20.0),
            "configured: {configured:?}, {}",
            scores.text
        );
    }
}

/// Applying an earlier judgement makes its result the submission's again,
/// with everything it was scored with: its results stay keyed by the epoch
/// they were judged at, so the subtask-scores route and the scoreboard read
/// the applied judgement's 100 points, not nothing.
#[tokio::test(flavor = "multi_thread")]
async fn an_applied_earlier_judgement_scores_what_it_was_judged_with() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest_id, _, sub_id) =
        judged_sum_best_subtask_submission(&app, "ioi_applied").await;
    let first = current_judgement(&app, sub_id).await;

    let res = app
        .post_with_token(
            &format!("/api/v1/submissions/{sub_id}/rejudge"),
            &json!({ "apply_immediately": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let judged = app.wait_for_rejudge_applied(sub_id, &admin, 60).await;
    assert_eq!(judged.body["status"], "Judged", "{}", judged.text);
    app.judging_idle().await;
    assert_ne!(current_judgement(&app, sub_id).await.id, first.id);

    let res = app
        .post_with_token(
            &format!("/api/v1/submissions/{sub_id}/judgements/{}/apply", first.id),
            &json!({}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    app.judging_idle().await;
    assert_eq!(current_judgement(&app, sub_id).await.id, first.id);

    let scores = app
        .get_with_token(
            &format!(
                "/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/submissions/{sub_id}/subtask-scores"
            ),
            &admin,
        )
        .await;
    assert_eq!(scores.status, 200, "{}", scores.text);
    assert_eq!(
        scores.body["subtasks"][0]["score"].as_f64(),
        Some(100.0),
        "{}",
        scores.text
    );
    let board = app
        .get_with_token(
            &format!("/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/scoreboard"),
            &admin,
        )
        .await;
    assert_eq!(board.status, 200, "{}", board.text);
    assert_eq!(
        board.body["rankings"][0]["total_score"].as_f64(),
        Some(100.0),
        "{}",
        board.text
    );
}

/// A judgement's subtask scores read back as it was scored, after the
/// problem's subtasks changed: the result panel shows what the judgement's
/// total was made of, never the stored total beside a rescoring.
#[tokio::test(flavor = "multi_thread")]
async fn a_judgements_subtask_scores_are_the_ones_it_was_scored_with_after_the_config_changes() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest_id, problem_id, sub_id) =
        judged_sum_best_subtask_submission(&app, "ioi_config_changed").await;

    let mut first: server::entity::test_case::ActiveModel =
        server::entity::test_case::Entity::find()
            .filter(server::entity::test_case::Column::ProblemId.eq(problem_id))
            .one(&app.db)
            .await
            .expect("query test cases")
            .expect("the problem has test cases")
            .into();
    first.label = Set("first".into());
    first.update(&app.db).await.expect("label the first case");
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest_id}/problems/{problem_id}/config/ioi/task"),
            &json!({ "config": { "subtasks": [
                { "name": "S1", "max_score": 30, "test_cases": ["first"] },
            ]}}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    let scores = app
        .get_with_token(
            &format!(
                "/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/submissions/{sub_id}/subtask-scores"
            ),
            &admin,
        )
        .await;
    assert_eq!(scores.status, 200, "{}", scores.text);
    assert_eq!(
        scores.body["subtasks"],
        // The default subtask is stored nameless: each viewer's language names it.
        json!([{ "name": "", "scoring_method": "sum", "score": 100.0, "max_score": 100.0, "gated": false }]),
        "{}",
        scores.text
    );
    assert_eq!(
        scores.body["max_score"].as_f64(),
        Some(100.0),
        "the judged total reads against the maximum it was scored with: {}",
        scores.text
    );

    // A board cell shows its score against the maximum it was scored
    // against: summed from the best subtasks, the cell is scored now under
    // the current subtasks; holding one submission's result, it reads
    // against the maximum that result was judged with.
    let cell = || {
        let app = &app;
        let admin = admin.clone();
        async move {
            let board = app
                .get_with_token(
                    &format!("/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/scoreboard"),
                    &admin,
                )
                .await;
            assert_eq!(board.status, 200, "{}", board.text);
            let cell = &board.body["rankings"][0]["problems"][0];
            (cell["score"].as_f64(), cell["max_score"].as_f64())
        }
    };
    assert_eq!(
        cell().await,
        (Some(30.0), Some(30.0)),
        "sum of best subtasks"
    );
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest_id}/config/ioi/contest"),
            &json!({ "config": { "scoring_mode": "max_submission" } }),
            &admin,
        )
        .await;
    app.set_enablement(
        &format!("/api/v1/contests/{contest_id}/config/ioi/contest"),
        Some(true),
        &admin,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        cell().await,
        (Some(100.0), Some(100.0)),
        "the best submission"
    );
}

/// A judgement whose later attempt stands as a system error scores nothing
/// in any view: the ratios an earlier attempt the platform lost stored are
/// never credited to it.
#[tokio::test(flavor = "multi_thread")]
async fn ratios_a_lost_attempt_stored_are_not_credited_to_the_judgement_that_stands() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, contest_id, _, sub_id) =
        judged_sum_best_subtask_submission(&app, "ioi_lost_attempt").await;

    // The judgement's next attempt stands as a system error, storing no
    // ratios of its own.
    let mut judgement: submission_judgement::ActiveModel =
        current_judgement(&app, sub_id).await.into();
    judgement.judge_epoch = Set(2);
    judgement.verdict = Set(Some(Verdict::SystemError));
    judgement.score = Set(Some(0.0));
    judgement
        .update(&app.db)
        .await
        .expect("stand the next attempt");
    let mut sub: submission::ActiveModel = submission::Entity::find_by_id(sub_id)
        .one(&app.db)
        .await
        .expect("query submission")
        .expect("the submission exists")
        .into();
    sub.judge_epoch = Set(2);
    sub.max_judge_epoch = Set(2);
    sub.verdict = Set(Some(Verdict::SystemError));
    sub.score = Set(Some(0.0));
    sub.update(&app.db).await.expect("stand the submission");

    let scores = app
        .get_with_token(
            &format!(
                "/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/submissions/{sub_id}/subtask-scores"
            ),
            &admin,
        )
        .await;
    assert_eq!(scores.status, 200, "{}", scores.text);
    assert_eq!(scores.body["subtasks"], json!(null), "{}", scores.text);

    let board = app
        .get_with_token(
            &format!("/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/scoreboard"),
            &admin,
        )
        .await;
    assert_eq!(board.status, 200, "{}", board.text);
    assert_eq!(
        board.body["rankings"][0]["total_score"].as_f64(),
        Some(0.0),
        "{}",
        board.text
    );
}

/// A problem with no subtask config is scored by the default subtask over
/// all tests, which leaves out samples, so its scoreboard maximum is the sum
/// of the non-sample test points and a perfect solution reads as full marks.
#[tokio::test(flavor = "multi_thread")]
async fn ioi_scoreboard_max_score_leaves_out_samples_like_scoring_does() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_max_admin", "password", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "IOI Max Problem").await;
    app.create_test_case_with(problem_id, "1", "1", 10, true, &admin)
        .await;
    app.create_test_case_with(problem_id, "2", "2", 90, false, &admin)
        .await;
    let contest_id = app
        .create_typed_contest(&admin, "IOI Max Contest", "ioi", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;

    let res = app
        .get_with_token(
            &format!("/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/scoreboard"),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body["max_scores"][problem_id.to_string()].as_f64(),
        Some(90.0),
        "{}",
        res.text
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ioi_feedback_filter_redacts_judgement_history() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("ioi_admin_history", "password", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("ioi_history_user", "password")
        .await;

    let problem_id = app.create_problem(&admin, "IOI History Problem").await;
    app.create_test_case(problem_id, &admin).await;

    let contest_id = app
        .create_typed_contest(&admin, "IOI History Contest", "ioi", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant).await;

    let config_path = format!("/api/v1/contests/{contest_id}/config/ioi/contest");
    let put_res = app
        .put_with_token(
            &config_path,
            &json!({
                "config": {
                    "scoring_mode": "max_submission",
                    "feedback_level": "none"
                }
            }),
            &admin,
        )
        .await;
    app.set_enablement(&config_path, Some(true), &admin).await;
    assert_eq!(
        put_res.status, 200,
        "Failed to set IOI feedback config: {}",
        put_res.text
    );

    let contestant_model = user::Entity::find()
        .filter(user::Column::Username.eq("ioi_history_user"))
        .one(&app.db)
        .await;
    let contestant_model = contestant_model
        .expect("query contestant")
        .expect("contestant should exist");
    let now = Utc::now();
    let submission = submission::ActiveModel {
        files: Set(json!([{ "filename": "main.cpp", "content": CPP_SUM }])),
        language: Set("cpp".into()),
        user_id: Set(contestant_model.id),
        problem_id: Set(problem_id),
        contest_id: Set(Some(contest_id)),
        contest_type: Set("ioi".into()),
        status: Set(SubmissionStatus::Judged),
        verdict: Set(Some(Verdict::Accepted)),
        score: Set(Some(100.0)),
        time_used: Set(Some(10)),
        memory_used: Set(Some(256)),
        judge_epoch: Set(1),
        max_judge_epoch: Set(1),
        created_at: Set(now),
        judged_at: Set(Some(now)),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert judged submission");
    let sub_id = submission.id;
    let judgement = submission_judgement::ActiveModel {
        submission_id: Set(submission.id),
        version: Set(1),
        is_current: Set(true),
        is_finalized: Set(true),
        triggered_by_user_id: Set(None),
        status: Set(SubmissionStatus::Judged),
        verdict: Set(Some(Verdict::Accepted)),
        score: Set(Some(100.0)),
        time_used: Set(Some(10)),
        memory_used: Set(Some(256)),
        judge_epoch: Set(1),
        created_at: Set(now),
        finalized_at: Set(Some(now)),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert judged judgement");
    test_case_result::ActiveModel {
        submission_id: Set(submission.id),
        judgement_id: Set(judgement.id),
        judge_epoch: Set(judgement.judge_epoch),
        test_case_id: Set(None),
        run_index: Set(None),
        verdict: Set(Verdict::Accepted),
        score: Set(100.0),
        time_used: Set(Some(10)),
        memory_used: Set(Some(256)),
        created_at: Set(now),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert judgement result");

    let admin_res = app
        .get_with_token(&format!("/api/v1/submissions/{sub_id}/judgements"), &admin)
        .await;
    assert_eq!(
        admin_res.status, 200,
        "Admin judgement history failed: {}",
        admin_res.text
    );
    assert!(
        admin_res.body[0]["score"].is_number(),
        "Admin history should retain the raw score: {}",
        admin_res.text
    );

    let contestant_res = app
        .get_with_token(
            &format!("/api/v1/submissions/{sub_id}/judgements"),
            &contestant,
        )
        .await;
    assert_eq!(
        contestant_res.status, 200,
        "Contestant judgement history failed: {}",
        contestant_res.text
    );
    assert_eq!(contestant_res.body[0]["score"], serde_json::Value::Null);
    assert_eq!(
        contestant_res.body[0]["test_case_results"]
            .as_array()
            .map(Vec::len),
        Some(0),
        "Contestant history should hide per-test-case rows: {}",
        contestant_res.text
    );
}

// Mirrors `icpc_scoreboard_freeze_redacts_peer_submission_but_not_owner_or_
// organizer`'s use of a `contest:manage`-only viewer to isolate the
// `CONTEST_MANAGE` branch of `decide_visibility_decisions` from the
// `SUBMISSION_VIEW_ALL` one. `decide_visibility_decisions` honors
// `CONTEST_MANAGE` like `can_view_privileged_submission_feedback` (used
// elsewhere in this plugin) and `api.rs`'s scoreboard ranking do, so a
// viewer holding `contest:manage` without `submission:view_all` -- a
// plausible problem-setter or judge role -- sees the judgement unredacted.
#[tokio::test(flavor = "multi_thread")]
async fn ioi_feedback_organiser_without_submission_view_all_sees_unredacted_judgement() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("ioi_manage_admin", "password", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("ioi_manage_contestant", "password")
        .await;
    // Holds `contest:manage` WITHOUT `submission:view_all` - unlike `admin`
    // above, which holds BOTH and so cannot isolate which permission a
    // bypass actually checks.
    let manage_only = app
        .create_user_with_permissions("ioi_manage_only", "password", &[perm::CONTEST_MANAGE])
        .await;

    let problem_id = app.create_problem(&admin, "IOI Manage Problem").await;
    app.create_test_case(problem_id, &admin).await;

    let contest_id = app
        .create_typed_contest(&admin, "IOI Manage Contest", "ioi", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant).await;
    // Host-level reachability for a non-owner, non-`submission:view_all`
    // viewer requires contest participation (see
    // `visibility::host_rules::decide_submission`) - `contest:manage` alone
    // does not grant it. Without this, the request 404s before the plugin's
    // decision is ever consulted, and the assertions below would not
    // exercise the plugin's `CONTEST_MANAGE` branch.
    app.register_for_contest(contest_id, &manage_only).await;

    let config_path = format!("/api/v1/contests/{contest_id}/config/ioi/contest");
    let put_res = app
        .put_with_token(
            &config_path,
            &json!({
                "config": {
                    "scoring_mode": "max_submission",
                    "feedback_level": "none"
                }
            }),
            &admin,
        )
        .await;
    app.set_enablement(&config_path, Some(true), &admin).await;
    assert_eq!(
        put_res.status, 200,
        "Failed to set IOI feedback config: {}",
        put_res.text
    );

    let sub_id =
        seed_accepted_ioi_submission(&app, "ioi_manage_contestant", problem_id, contest_id, 100.0)
            .await;

    // `seed_accepted_ioi_submission` does not insert a `test_case_result`
    // row, so add one directly - otherwise the `test_case_results`
    // assertions below would pass trivially (empty either way) rather than
    // exercising the mask.
    let judgement_model = submission_judgement::Entity::find()
        .filter(submission_judgement::Column::SubmissionId.eq(sub_id))
        .one(&app.db)
        .await
        .expect("query judgement")
        .expect("judgement should exist");
    test_case_result::ActiveModel {
        submission_id: Set(sub_id),
        judgement_id: Set(judgement_model.id),
        judge_epoch: Set(judgement_model.judge_epoch),
        test_case_id: Set(None),
        run_index: Set(None),
        verdict: Set(Verdict::Accepted),
        score: Set(100.0),
        time_used: Set(Some(10)),
        memory_used: Set(Some(256)),
        created_at: Set(Utc::now()),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert judgement test case result");

    let judgements_path = format!("/api/v1/submissions/{sub_id}/judgements");
    let detail_path = format!("{judgements_path}/{}", judgement_model.id);

    // History is a lightweight summary for every viewer. The pagination
    // metadata still follows the IOI feedback policy.
    let contestant_history = app.get_with_token(&judgements_path, &contestant).await;
    assert_eq!(
        contestant_history.status, 200,
        "{}",
        contestant_history.text
    );
    assert_eq!(contestant_history.body[0]["score"], serde_json::Value::Null);
    assert_eq!(
        contestant_history.body[0]["test_case_pagination"],
        serde_json::Value::Null
    );
    let manager_history = app.get_with_token(&judgements_path, &manage_only).await;
    assert_eq!(manager_history.status, 200, "{}", manager_history.text);
    assert_eq!(manager_history.body[0]["score"], json!(100.0));
    assert_eq!(manager_history.body[0]["test_case_results"], json!([]));
    assert_eq!(
        manager_history.body[0]["test_case_pagination"]["total"],
        json!(1)
    );

    // Expanding a version loads one page and must preserve the same policy.
    let contestant_res = app.get_with_token(&detail_path, &contestant).await;
    assert_eq!(contestant_res.status, 200, "{}", contestant_res.text);
    assert_eq!(contestant_res.body["score"], serde_json::Value::Null);
    assert_eq!(contestant_res.body["test_case_results"], json!([]));
    assert_eq!(
        contestant_res.body["test_case_pagination"],
        serde_json::Value::Null
    );
    let manage_only_res = app.get_with_token(&detail_path, &manage_only).await;
    assert_eq!(manage_only_res.status, 200, "{}", manage_only_res.text);
    assert_eq!(manage_only_res.body["score"], json!(100.0));
    assert_eq!(
        manage_only_res.body["test_case_results"]
            .as_array()
            .map(Vec::len),
        Some(1),
        "a viewer with contest:manage must see testcase rows on expansion: {}",
        manage_only_res.text
    );
    assert_eq!(
        manage_only_res.body["test_case_pagination"]["total"],
        json!(1)
    );
}

// Covers the `subtask_scores` sibling of `per_test_case_mask_fields`'s
// wildcard fan-out (`result.test_case_results.*.verdict`, etc.) through the
// real HTTP + serialization pipeline, rather than a mocked-JSON unit test.
// Unlike `none` (which blanks the whole array to `[]`), `subtask_scores`
// keeps the array but nulls per-test-case fields. A masked `null` verdict is
// indistinguishable on the wire from a genuinely not-yet-judged test case;
// the web client's `getVerdictKey` (`verdict-key.ts`) disambiguates using
// the judgement's terminal `status`.
#[tokio::test(flavor = "multi_thread")]
async fn ioi_feedback_filter_subtask_scores_redacts_per_test_case_verdict() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("ioi_admin_history2", "password", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("ioi_history_user2", "password")
        .await;

    let problem_id = app.create_problem(&admin, "IOI History Problem 2").await;
    app.create_test_case(problem_id, &admin).await;

    let contest_id = app
        .create_typed_contest(&admin, "IOI History Contest 2", "ioi", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant).await;

    let config_path = format!("/api/v1/contests/{contest_id}/config/ioi/contest");
    let put_res = app
        .put_with_token(
            &config_path,
            &json!({
                "config": {
                    "scoring_mode": "max_submission",
                    "feedback_level": "subtask_scores"
                }
            }),
            &admin,
        )
        .await;
    app.set_enablement(&config_path, Some(true), &admin).await;
    assert_eq!(
        put_res.status, 200,
        "Failed to set IOI feedback config: {}",
        put_res.text
    );

    let contestant_model = user::Entity::find()
        .filter(user::Column::Username.eq("ioi_history_user2"))
        .one(&app.db)
        .await;
    let contestant_model = contestant_model
        .expect("query contestant")
        .expect("contestant should exist");
    let now = Utc::now();
    let submission = submission::ActiveModel {
        files: Set(json!([{ "filename": "main.cpp", "content": CPP_SUM }])),
        language: Set("cpp".into()),
        user_id: Set(contestant_model.id),
        problem_id: Set(problem_id),
        contest_id: Set(Some(contest_id)),
        contest_type: Set("ioi".into()),
        status: Set(SubmissionStatus::Judged),
        verdict: Set(Some(Verdict::Accepted)),
        score: Set(Some(100.0)),
        time_used: Set(Some(10)),
        memory_used: Set(Some(256)),
        judge_epoch: Set(1),
        max_judge_epoch: Set(1),
        created_at: Set(now),
        judged_at: Set(Some(now)),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert judged submission");
    let sub_id = submission.id;
    let judgement = submission_judgement::ActiveModel {
        submission_id: Set(submission.id),
        version: Set(1),
        is_current: Set(true),
        is_finalized: Set(true),
        triggered_by_user_id: Set(None),
        status: Set(SubmissionStatus::Judged),
        verdict: Set(Some(Verdict::Accepted)),
        score: Set(Some(100.0)),
        time_used: Set(Some(10)),
        memory_used: Set(Some(256)),
        judge_epoch: Set(1),
        created_at: Set(now),
        finalized_at: Set(Some(now)),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert judged judgement");
    test_case_result::ActiveModel {
        submission_id: Set(submission.id),
        judgement_id: Set(judgement.id),
        judge_epoch: Set(judgement.judge_epoch),
        test_case_id: Set(None),
        run_index: Set(None),
        verdict: Set(Verdict::Accepted),
        score: Set(100.0),
        time_used: Set(Some(10)),
        memory_used: Set(Some(256)),
        created_at: Set(now),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert judgement result");

    let history_path = format!("/api/v1/submissions/{sub_id}/judgements");
    for token in [&admin, &contestant] {
        let history = app.get_with_token(&history_path, token).await;
        assert_eq!(history.status, 200, "{}", history.text);
        assert_eq!(history.body[0]["test_case_results"], json!([]));
        assert_eq!(history.body[0]["test_case_pagination"]["total"], json!(1));
    }
    let detail_path = format!("{history_path}/{}", judgement.id);
    let admin_res = app.get_with_token(&detail_path, &admin).await;
    assert_eq!(admin_res.status, 200, "{}", admin_res.text);
    assert_eq!(
        admin_res.body["test_case_results"][0]["verdict"],
        json!("Accepted"),
        "Admin version details should retain the raw testcase verdict: {}",
        admin_res.text
    );
    let contestant_res = app.get_with_token(&detail_path, &contestant).await;
    assert_eq!(contestant_res.status, 200, "{}", contestant_res.text);

    let test_case_results = contestant_res.body["test_case_results"]
        .as_array()
        .expect("test_case_results should be an array");
    assert!(
        !test_case_results.is_empty(),
        "subtask_scores should keep the per-test-case rows (unlike `none`), just with fields blanked: {}",
        contestant_res.text
    );
    for (i, tc) in test_case_results.iter().enumerate() {
        assert_eq!(
            tc["verdict"],
            serde_json::Value::Null,
            "test_case_results[{i}] verdict should be masked to null under subtask_scores, \
             not authored as a string, and must not be misrendered client-side as still \
             pending (see verdict-key.ts's getVerdictKey): {}",
            contestant_res.text
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ioi_contest_config_scoring_mode() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("ioi_admin5", "password", "admin")
        .await;

    let contest_id = app
        .create_typed_contest(&admin, "IOI Contest 5", "ioi", true, true)
        .await;

    let config_path = format!("/api/v1/contests/{contest_id}/config/ioi/contest");
    let put_res = app
        .put_with_token(
            &config_path,
            &json!({
                "config": {
                    "scoring_mode": "sum_best_subtask",
                    "feedback_level": "subtask_scores"
                }
            }),
            &admin,
        )
        .await;
    app.set_enablement(&config_path, Some(true), &admin).await;
    assert_eq!(
        put_res.status, 200,
        "Failed to set IOI contest config: {}",
        put_res.text
    );

    let get_res = app.get_with_token(&config_path, &admin).await;
    assert_eq!(
        get_res.status, 200,
        "Failed to get IOI contest config: {}",
        get_res.text
    );
    assert_eq!(
        get_res.body["config"]["scoring_mode"].as_str(),
        Some("sum_best_subtask")
    );
    assert_eq!(
        get_res.body["config"]["feedback_level"].as_str(),
        Some("subtask_scores")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ioi_scoreboard_visibility_config_can_show_all_viewers_during_contest() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("ioi_admin6", "password", "admin")
        .await;
    let contestant_a = app
        .create_authenticated_user("ioi_user6a", "password")
        .await;
    let contestant_b = app
        .create_authenticated_user("ioi_user6b", "password")
        .await;

    let problem_id = app.create_problem(&admin, "IOI Problem 6").await;
    app.create_test_case(problem_id, &admin).await;

    let contest_id = app
        .create_typed_contest(&admin, "IOI Contest 6", "ioi", true, true)
        .await;
    // The rows below seed the best submission's task score, which only
    // `max_submission` reads; the scoreboard visibility keeps its default.
    set_ioi_contest_config(
        &app,
        contest_id,
        &admin,
        json!({ "scoring_mode": "max_submission" }),
    )
    .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant_a).await;
    app.register_for_contest(contest_id, &contestant_b).await;

    let contestant_a_model = user::Entity::find()
        .filter(user::Column::Username.eq("ioi_user6a"))
        .one(&app.db)
        .await
        .expect("query contestant A")
        .expect("contestant A should exist");
    let contestant_b_model = user::Entity::find()
        .filter(user::Column::Username.eq("ioi_user6b"))
        .one(&app.db)
        .await
        .expect("query contestant B")
        .expect("contestant B should exist");

    let contest_start = Utc.with_ymd_and_hms(2020, 1, 1, 0, 0, 0).unwrap();
    for (user_id, created_at) in [
        (contestant_a_model.id, contest_start + Duration::minutes(10)),
        (contestant_b_model.id, contest_start + Duration::minutes(20)),
    ] {
        let submission = submission::ActiveModel {
            files: Set(json!([{ "filename": "main.cpp", "content": CPP_SUM }])),
            language: Set("cpp".into()),
            user_id: Set(user_id),
            problem_id: Set(problem_id),
            contest_id: Set(Some(contest_id)),
            contest_type: Set("ioi".into()),
            status: Set(SubmissionStatus::Judged),
            verdict: Set(Some(Verdict::Accepted)),
            score: Set(Some(10.0)),
            time_used: Set(Some(10)),
            memory_used: Set(Some(256)),
            judge_epoch: Set(1),
            max_judge_epoch: Set(1),
            created_at: Set(created_at),
            judged_at: Set(Some(created_at)),
            ..Default::default()
        }
        .insert(&app.db)
        .await
        .expect("insert judged submission");

        submission_judgement::ActiveModel {
            submission_id: Set(submission.id),
            version: Set(1),
            is_current: Set(true),
            is_finalized: Set(true),
            triggered_by_user_id: Set(None),
            status: Set(SubmissionStatus::Judged),
            verdict: Set(Some(Verdict::Accepted)),
            score: Set(Some(10.0)),
            time_used: Set(Some(10)),
            memory_used: Set(Some(256)),
            judge_epoch: Set(1),
            created_at: Set(created_at),
            finalized_at: Set(Some(created_at)),
            ..Default::default()
        }
        .insert(&app.db)
        .await
        .expect("insert judged judgement");

        plugin_storage::ActiveModel {
            plugin_id: Set("ioi".into()),
            collection: Set("default".into()),
            revision: Set(0),
            key: Set(format!("task_score:{contest_id}:{problem_id}:{user_id}")),
            data: Set(json!("10")),
            created_at: Set(created_at),
        }
        .insert(&app.db)
        .await
        .expect("insert task score");
    }

    let scoreboard_path = format!("/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/scoreboard");
    let default_res = app.get_with_token(&scoreboard_path, &contestant_a).await;
    assert_eq!(
        default_res.status, 200,
        "Default scoreboard request failed: {}",
        default_res.text
    );
    assert_eq!(
        default_res.body["scoreboard_visibility"].as_str(),
        Some("admins_only")
    );
    assert_eq!(
        default_res.body["rankings"].as_array().map(Vec::len),
        Some(1),
        "Default live scoreboard should only show the viewer row: {}",
        default_res.text
    );
    let default_rows = default_res.body["rankings"].as_array().unwrap();
    assert_eq!(
        default_rows[0]["username"].as_str(),
        Some("ioi_user6a"),
        "Default live scoreboard should show only the viewer row: {}",
        default_res.text
    );
    assert_eq!(
        default_rows[0]["total_score"].as_f64(),
        Some(10.0),
        "Viewer score should be visible in the default live scoreboard: {}",
        default_res.text
    );
    assert_eq!(
        default_res.body["full_board"], false,
        "{}",
        default_res.text
    );
    assert!(
        default_rows[0]["rank"].is_null(),
        "a scoreboard showing only the viewer's row carries no rank: {}",
        default_res.text
    );
    assert!(
        default_rows
            .iter()
            .all(|row| row["username"].as_str() != Some("ioi_user6b")),
        "Default live scoreboard should not expose another contestant row: {}",
        default_res.text
    );

    let config_path = format!("/api/v1/contests/{contest_id}/config/ioi/contest");
    let put_res = app
        .put_with_token(
            &config_path,
            &json!({
                "config": {
                    "scoring_mode": "max_submission",
                    "scoreboard_visibility": "all_contest_viewers"
                }
            }),
            &admin,
        )
        .await;
    app.set_enablement(&config_path, Some(true), &admin).await;
    assert_eq!(
        put_res.status, 200,
        "Failed to set IOI scoreboard visibility config: {}",
        put_res.text
    );

    let visible_res = app.get_with_token(&scoreboard_path, &contestant_a).await;
    assert_eq!(
        visible_res.status, 200,
        "Configured scoreboard request failed: {}",
        visible_res.text
    );
    assert_eq!(
        visible_res.body["scoreboard_visibility"].as_str(),
        Some("all_contest_viewers")
    );
    assert_eq!(
        visible_res.body["rankings"].as_array().map(Vec::len),
        Some(2),
        "Configured live scoreboard should show all contest viewers: {}",
        visible_res.text
    );
    let visible_rows = visible_res.body["rankings"].as_array().unwrap();
    let contestant_b_row = visible_rows
        .iter()
        .find(|row| row["username"].as_str() == Some("ioi_user6b"))
        .unwrap_or_else(|| {
            panic!(
                "Configured scoreboard should include contestant B: {}",
                visible_res.text
            )
        });
    assert_eq!(
        contestant_b_row["total_score"].as_f64(),
        Some(10.0),
        "Configured live scoreboard should expose contestant B's total score: {}",
        visible_res.text
    );
    assert_eq!(
        contestant_b_row["problems"][0]["score"].as_f64(),
        Some(10.0),
        "Configured live scoreboard should expose contestant B's per-problem score: {}",
        visible_res.text
    );

    // The restricted board reads only the viewer's participant row, and that
    // row is the one the full board shows for them, rank aside.
    let mut full_row = visible_rows
        .iter()
        .find(|row| row["username"].as_str() == Some("ioi_user6a"))
        .unwrap_or_else(|| panic!("the full board lists contestant A: {}", visible_res.text))
        .clone();
    assert!(full_row["rank"].is_u64(), "{}", visible_res.text);
    full_row["rank"] = serde_json::Value::Null;
    assert_eq!(
        default_rows[0], full_row,
        "a restricted viewer's own row must match their row on the full board"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ioi_scoreboard_uses_time_taken_as_score_tiebreaker() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("ioi_time_admin", "password", "admin")
        .await;
    let slow_token = app
        .create_authenticated_user("ioi_time_a_slow", "password")
        .await;
    let fast_token = app
        .create_authenticated_user("ioi_time_z_fast", "password")
        .await;

    let problem_id = app.create_problem(&admin, "IOI Time Tie Problem A").await;
    let problem_id_b = app.create_problem(&admin, "IOI Time Tie Problem B").await;
    app.create_test_case(problem_id, &admin).await;
    app.create_test_case(problem_id_b, &admin).await;

    let contest_id = app
        .create_typed_contest(&admin, "IOI Time Tie Contest", "ioi", true, true)
        .await;
    set_ioi_contest_config(
        &app,
        contest_id,
        &admin,
        json!({
            "scoring_mode": "max_submission",
            "scoreboard_tiebreaker": "max_score_time"
        }),
    )
    .await;
    app.add_problem_to_contest_with_label(contest_id, problem_id, "A", &admin)
        .await;
    app.add_problem_to_contest_with_label(contest_id, problem_id_b, "B", &admin)
        .await;
    app.register_for_contest(contest_id, &slow_token).await;
    app.register_for_contest(contest_id, &fast_token).await;

    let slow_user = user::Entity::find()
        .filter(user::Column::Username.eq("ioi_time_a_slow"))
        .one(&app.db)
        .await
        .expect("query slow user")
        .expect("slow user should exist");
    let fast_user = user::Entity::find()
        .filter(user::Column::Username.eq("ioi_time_z_fast"))
        .one(&app.db)
        .await
        .expect("query fast user")
        .expect("fast user should exist");

    let contest_start = Utc.with_ymd_and_hms(2020, 1, 1, 0, 0, 0).unwrap();
    for (user_id, problem_id, created_at) in [
        (
            slow_user.id,
            problem_id,
            contest_start + Duration::minutes(60),
        ),
        (
            slow_user.id,
            problem_id_b,
            contest_start + Duration::minutes(5),
        ),
        (
            fast_user.id,
            problem_id,
            contest_start + Duration::minutes(40),
        ),
        (
            fast_user.id,
            problem_id_b,
            contest_start + Duration::minutes(40),
        ),
    ] {
        let submission = submission::ActiveModel {
            files: Set(json!([{ "filename": "main.cpp", "content": CPP_SUM }])),
            language: Set("cpp".into()),
            user_id: Set(user_id),
            problem_id: Set(problem_id),
            contest_id: Set(Some(contest_id)),
            contest_type: Set("ioi".into()),
            status: Set(SubmissionStatus::Judged),
            verdict: Set(Some(Verdict::Accepted)),
            score: Set(Some(10.0)),
            time_used: Set(Some(10)),
            memory_used: Set(Some(256)),
            judge_epoch: Set(1),
            max_judge_epoch: Set(1),
            created_at: Set(created_at),
            judged_at: Set(Some(created_at)),
            ..Default::default()
        }
        .insert(&app.db)
        .await
        .expect("insert judged submission");

        submission_judgement::ActiveModel {
            submission_id: Set(submission.id),
            version: Set(1),
            is_current: Set(true),
            is_finalized: Set(true),
            triggered_by_user_id: Set(None),
            status: Set(SubmissionStatus::Judged),
            verdict: Set(Some(Verdict::Accepted)),
            score: Set(Some(10.0)),
            time_used: Set(Some(10)),
            memory_used: Set(Some(256)),
            judge_epoch: Set(1),
            created_at: Set(created_at),
            finalized_at: Set(Some(created_at)),
            ..Default::default()
        }
        .insert(&app.db)
        .await
        .expect("insert judged judgement");

        plugin_storage::ActiveModel {
            plugin_id: Set("ioi".into()),
            collection: Set("default".into()),
            revision: Set(0),
            key: Set(format!("task_score:{contest_id}:{problem_id}:{user_id}")),
            data: Set(json!("10")),
            created_at: Set(created_at),
        }
        .insert(&app.db)
        .await
        .expect("insert task score");
    }

    let scoreboard_path = format!("/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/scoreboard");
    let res = app.get_with_token(&scoreboard_path, &admin).await;
    assert_eq!(res.status, 200, "Scoreboard request failed: {}", res.text);

    let rows = res.body["rankings"].as_array().expect("rankings array");
    let first = rows
        .iter()
        .find(|row| row["username"].as_str() == Some("ioi_time_z_fast"))
        .expect("fast row should be present");
    let second = rows
        .iter()
        .find(|row| row["username"].as_str() == Some("ioi_time_a_slow"))
        .expect("slow row should be present");
    assert_eq!(first["rank"].as_u64(), Some(1), "fast row: {first}");
    assert_eq!(second["rank"].as_u64(), Some(2), "slow row: {second}");
    assert_eq!(first["total_time_seconds"].as_i64(), Some(2400), "{first}");
    assert_eq!(
        second["total_time_seconds"].as_i64(),
        Some(3600),
        "{second}"
    );
}

/// Disabling the contest-type plugin while one of its submissions is being
/// judged ends its session at once and hands that judgement back instead of
/// failing it: it waits queued, spending neither retry budget and never
/// showing a `SystemError`, while the contestant sees its outcome withheld
/// for the disabled plugin, and the operator sees why it waits. A new
/// submission to the contest or a code run of the type is refused with
/// `CONTEST_TYPE_DISABLED`, and the problem names the outage; a practice
/// submission is refused as `PRACTICE_NOT_JUDGED`, since IOI judges only
/// contests, which no enable changes. Enabling the
/// plugin again judges the parked submission to its verdict.
#[tokio::test(flavor = "multi_thread")]
async fn a_submission_cut_by_disabling_its_contest_plugin_waits_and_is_judged_once_enabled() {
    cut_by_a_disable(Change::Local).await;
}

/// The same, on the replica judging the submission, when the disable and the
/// enable were published by another replica: this one applies them through
/// its fleet reconcile, as its periodic poll does, and hands the judgement
/// back exactly as the replica that made the change does.
#[tokio::test(flavor = "multi_thread")]
async fn a_submission_cut_by_a_disable_another_replica_published_is_handed_back_the_same_way() {
    cut_by_a_disable(Change::Peer).await;
}

/// A contest plugin the fleet forgets while one of its submissions is being
/// judged unloads like a disabled one: its judging session ends at once,
/// though no result arrives, instead of when the worker's next result does.
#[tokio::test(flavor = "multi_thread")]
async fn a_judging_session_of_a_plugin_the_fleet_forgets_ends_at_once() {
    let HeldJudging {
        app, sub_id, cut, ..
    } = held_judging().await;
    exec(&app, "DELETE FROM plugin WHERE id = 'ioi'").await;
    app.reconcile_plugins().await;
    tokio::time::timeout(std::time::Duration::from_secs(30), app.judging_idle())
        .await
        .expect("forgetting the plugin cut the judging session");
    let ended = current_judgement(&app, sub_id).await;
    assert!(
        ended.status != SubmissionStatus::Compiling || ended.judge_epoch > cut.judge_epoch,
        "the cut judgement left its attempt: {:?}",
        ended.status
    );
    app.resume_worker();
}

/// Where a plugin change comes from.
#[derive(Clone, Copy)]
enum Change {
    /// An admin asks this replica.
    Local,
    /// Another replica published it: its write to the plugin table, which
    /// this replica applies when it reconciles.
    Peer,
}

impl Change {
    async fn set_enabled(self, app: &E2eTestApp, admin: &str, enabled: bool) {
        match self {
            Change::Local => {
                let verb = if enabled { "enable" } else { "disable" };
                let res = app
                    .post_with_token(
                        &format!("/api/v1/admin/plugins/ioi/{verb}"),
                        &json!({}),
                        admin,
                    )
                    .await;
                assert!(res.status < 300, "{verb} failed: {}", res.text);
            }
            Change::Peer => {
                exec(
                    app,
                    &format!(
                        "UPDATE plugin SET is_enabled = {enabled}, generation = generation + 1 \
                         WHERE id = 'ioi'"
                    ),
                )
                .await;
                app.reconcile_plugins().await;
            }
        }
    }
}

async fn exec(app: &E2eTestApp, sql: &str) {
    use sea_orm::ConnectionTrait;
    app.db.execute_unprepared(sql).await.expect(sql);
}

/// An IOI submission whose judging session has started and waits for its
/// first result, which the paused worker never sends.
struct HeldJudging {
    app: E2eTestApp,
    admin: String,
    contestant: String,
    problem_id: i32,
    contest_id: i32,
    sub_id: i32,
    cut: submission_judgement::Model,
}

async fn held_judging() -> HeldJudging {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_disable_admin", "password", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("ioi_disable_user", "password")
        .await;
    let problem_id = app.create_problem(&admin, "IOI Disable").await;
    // A scored test case (IOI leaves samples out of the score) whose output
    // the problem's exact checker accepts.
    app.create_test_case_with(problem_id, "5\n1 2 3 4 5", "15\n", 100, false, &admin)
        .await;
    let contest_id = app
        .create_typed_contest(&admin, "IOI Disable Contest", "ioi", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant).await;
    // The problem's practice work is IOI's too: a default stored before IOI
    // declared it judges no practice (the API refuses to set it now), so its
    // code runs go to IOI and its practice submissions are refused.
    exec(
        &app,
        &format!("UPDATE problem SET default_contest_type = 'ioi' WHERE id = {problem_id}"),
    )
    .await;

    app.log_statuses().await;
    // Hold every operation in the queue, so the judging session is started
    // and waiting for its first result when the plugin goes away.
    app.pause_worker();
    let sub_id = app
        .create_contest_submission(contest_id, problem_id, &contestant, "cpp", CPP_SUM)
        .await;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
    let cut = loop {
        let judgement = current_judgement(&app, sub_id).await;
        if judgement.status == SubmissionStatus::Compiling {
            break judgement;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "judging never started: {:?}",
            judgement.status
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    };

    HeldJudging {
        app,
        admin,
        contestant,
        problem_id,
        contest_id,
        sub_id,
        cut,
    }
}

async fn cut_by_a_disable(change: Change) {
    let HeldJudging {
        app,
        admin,
        contestant,
        problem_id,
        contest_id,
        sub_id,
        cut,
    } = held_judging().await;
    change.set_enabled(&app, &admin, false).await;
    // The disable ends the session at once, on the replica that made it and
    // on one that applied it alike, though no result arrives: the worker
    // still holds every operation.
    tokio::time::timeout(std::time::Duration::from_secs(60), app.judging_idle())
        .await
        .expect("the disable cut the judging session");
    let handed_back = current_judgement(&app, sub_id).await;
    assert_eq!(handed_back.status, SubmissionStatus::Queued);
    assert!(handed_back.judge_epoch > cut.judge_epoch);
    app.resume_worker();

    // The cut judgement goes back to the queue under a fresh epoch and stays
    // there, with its submission, while the plugin is disabled.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let judgement = current_judgement(&app, sub_id).await;
        let shown = submission::Entity::find_by_id(sub_id)
            .one(&app.db)
            .await
            .expect("query submission")
            .expect("the submission");
        if judgement.status == SubmissionStatus::Queued
            && judgement.judge_epoch > cut.judge_epoch
            && shown.status == SubmissionStatus::Queued
        {
            assert_eq!(shown.system_error_retries, 0);
            assert_eq!(judgement.dispatch_retries, cut.dispatch_retries);
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the cut judgement never went back to the queue: {:?} / {:?}",
            judgement.status,
            shown.status
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let res = app
        .get_with_token(&format!("/api/v1/submissions/{sub_id}"), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(res.body["withheld"].is_null(), "{}", res.text);
    assert_eq!(res.body["status"], "Queued", "{}", res.text);
    let outage = json!({"state": "disabled", "plugin_id": "ioi"});
    let parked = json!({"plugin_id": "ioi", "provides": "contest_type", "reason": "disabled"});
    assert_eq!(res.body["parked_by"], parked, "{}", res.text);
    let res = app
        .get_with_token(
            &format!("/api/v1/contests/{contest_id}/submissions"),
            &admin,
        )
        .await;
    assert_eq!(res.body["data"][0]["parked_by"], parked, "{}", res.text);
    // The judgement history names what parks the judgement too, to its
    // submitter as to an administrator: who parks it is the host's to say.
    for viewer in [&admin, &contestant] {
        let res = app
            .get_with_token(&format!("/api/v1/submissions/{sub_id}/judgements"), viewer)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let current = res
            .body
            .as_array()
            .unwrap()
            .iter()
            .find(|j| j["is_current"] == true);
        let current = current.unwrap_or_else(|| panic!("no current judgement: {}", res.text));
        assert_eq!(current["parked_by"], parked, "{}", res.text);
    }
    let res = app
        .get_with_token(&format!("/api/v1/submissions/{sub_id}"), &contestant)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(res.body["status"].is_null(), "{}", res.text);
    assert_eq!(
        res.body["withheld"],
        json!({"reason": "plugin_outage", "outage": {"state": "disabled", "plugin_id": "ioi"}}),
        "{}",
        res.text
    );

    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest_id}/problems/{problem_id}/submissions"),
            &json!({
                "files": [{"filename": "main.cpp", "content": CPP_SUM}],
                "language": "cpp",
            }),
            &contestant,
        )
        .await;
    assert_eq!(res.status, 503, "{}", res.text);
    assert_eq!(res.body["code"], "CONTEST_TYPE_DISABLED", "{}", res.text);
    assert_eq!(res.body["details"]["plugin_id"], "ioi", "{}", res.text);
    assert_eq!(
        res.headers.get("retry-after").map(|v| v.to_str().unwrap()),
        Some(
            server::error::DISABLED_RETRY_AFTER_SECS
                .to_string()
                .as_str()
        ),
        "a disabled contest type's 503 says when to ask again"
    );
    let practice = json!({
        "files": [{"filename": "main.cpp", "content": CPP_SUM}],
        "language": "cpp",
    });
    let res = app
        .post_with_token(
            &format!("/api/v1/problems/{problem_id}/submissions"),
            &practice,
            &admin,
        )
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "PRACTICE_NOT_JUDGED", "{}", res.text);
    let res = app
        .post_with_token(
            &format!("/api/v1/problems/{problem_id}/code-runs"),
            &json!({
                "files": [{"filename": "main.cpp", "content": CPP_SUM}],
                "language": "cpp",
                "custom_test_cases": [{"input": "1\n1"}],
            }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 503, "{}", res.text);
    assert_eq!(res.body["code"], "CONTEST_TYPE_DISABLED", "{}", res.text);
    assert_eq!(res.body["details"]["plugin_id"], "ioi", "{}", res.text);
    let res = app
        .get_with_token(&format!("/api/v1/problems/{problem_id}"), &admin)
        .await;
    assert_eq!(res.body["plugin_outage"], outage, "{}", res.text);
    assert_eq!(res.body["closed_by"], parked, "{}", res.text);

    let cut_statuses = app.logged_statuses().await;
    assert!(
        !cut_statuses
            .iter()
            .any(|(_, status)| status == "SystemError"),
        "the cut judgement showed a SystemError on its way back: {cut_statuses:?}"
    );

    change.set_enabled(&app, &admin, true).await;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
    let shown = loop {
        let shown = submission::Entity::find_by_id(sub_id)
            .one(&app.db)
            .await
            .expect("query submission")
            .expect("the submission");
        if matches!(
            shown.status,
            SubmissionStatus::Judged
                | SubmissionStatus::CompilationError
                | SubmissionStatus::SystemError
        ) {
            break shown;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the parked submission was never judged: {:?}",
            shown.status
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    };
    assert_eq!(shown.status, SubmissionStatus::Judged, "{shown:?}");
    assert_eq!(shown.verdict, Some(Verdict::Accepted), "{shown:?}");
    assert_eq!(shown.system_error_retries, 0);
    assert_eq!(current_judgement(&app, sub_id).await.dispatch_retries, 0);
}

async fn current_judgement(app: &E2eTestApp, sub_id: i32) -> submission_judgement::Model {
    submission_judgement::Entity::find()
        .filter(submission_judgement::Column::SubmissionId.eq(sub_id))
        .filter(submission_judgement::Column::IsCurrent.eq(true))
        .one(&app.db)
        .await
        .expect("query judgement")
        .expect("the submission has a current judgement")
}

async fn create_labelled_test_case(
    app: &E2eTestApp,
    problem_id: i32,
    label: &str,
    token: &str,
) -> i32 {
    let res = post_test_case(app, problem_id, label, 50, "", token).await;
    assert_eq!(res.status, 201, "create test case: {}", res.text);
    res.id()
}

/// Posts a test case worth `score` points; `query` goes on the path as it is.
async fn post_test_case(
    app: &E2eTestApp,
    problem_id: i32,
    label: &str,
    score: i32,
    query: &str,
    token: &str,
) -> TestResponse {
    app.post_with_token(
        &format!("/api/v1/problems/{problem_id}/test-cases{query}"),
        &json!({
            "input": "1 2",
            "expected_output": "3",
            "score": score,
            "is_sample": false,
            "label": label,
        }),
        token,
    )
    .await
}

/// A subtask naming a test case the problem does not have would score 0 for
/// every submission. Whether it names one depends on the test data, so the
/// config is stored and its issue listed for staff to resolve either way; a
/// subtask that is wrong by itself, two with one name, is refused with the
/// field and nothing is stored.
#[tokio::test(flavor = "multi_thread")]
async fn ioi_task_config_naming_a_missing_test_case_is_stored_with_its_issue() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_validate_admin", "password", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "IOI Validate").await;
    create_labelled_test_case(&app, problem_id, "t1", &admin).await;
    let contest_id = app
        .create_typed_contest(&admin, "IOI Validate Contest", "ioi", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    let path = format!("/api/v1/contests/{contest_id}/problems/{problem_id}/config/ioi/task");
    let subtasks = |members: &[&str]| {
        json!({ "config": { "subtasks": [{
            "name": "S",
            "scoring_method": "sum",
            "max_score": 100,
            "test_cases": members,
        }]}})
    };

    let res = app
        .put_with_token(&path, &subtasks(&["nope"]), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let issues = app
        .get_with_token(
            &format!("/api/v1/problems/{problem_id}/config/issues"),
            &admin,
        )
        .await;
    assert_eq!(
        task_issue_keys(&issues.body, contest_id, problem_id),
        vec![
            "ioi.config.task.unknownTestCase".to_string(),
            "ioi.config.task.scoreIgnored".to_string(),
            "ioi.config.task.nothingToScore".to_string(),
        ],
        "the only subtask names no test case, so none can score: {}",
        issues.text
    );
    assert!(app.config_issues_flag(problem_id).await);

    let res = app.put_with_token(&path, &subtasks(&["t1"]), &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(!app.config_issues_flag(problem_id).await);

    let two_named_s = json!({ "config": { "subtasks": [
        { "name": "S", "test_cases": ["t1"] },
        { "name": "S", "test_cases": ["t1"] },
    ]}});
    let res = app.put_with_token(&path, &two_named_s, &admin).await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(res.body["code"], "VALIDATION_ERROR", "{}", res.text);
    assert_eq!(
        res.body["details"]["fields"][0]["path"], "subtasks[1].name",
        "{}",
        res.text
    );
}

/// A subtask scores nothing in a submission whose subtask it depends on
/// fails, even when its own tests pass, and the dependency gates a chain.
/// A config whose dependencies go round in a cycle is refused at the link
/// that closes it.
#[tokio::test(flavor = "multi_thread")]
async fn a_subtask_scores_nothing_when_a_subtask_it_depends_on_fails() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_deps_admin", "password", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("ioi_deps_user", "password")
        .await;
    let problem_id = app.create_problem(&admin, "IOI Deps").await;
    // The checker is byte-exact: an answer ends in the newline a correct
    // solution prints.
    for (label, expected) in [("pass1", "3\n"), ("fail", "4\n"), ("pass2", "3\n")] {
        let res = app
            .post_with_token(
                &format!("/api/v1/problems/{problem_id}/test-cases"),
                &json!({
                    "input": "2\n1 2",
                    "expected_output": expected,
                    "score": 10,
                    "is_sample": false,
                    "label": label,
                }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
    }
    let contest_id = app
        .create_typed_contest(&admin, "IOI Deps Contest", "ioi", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &contestant).await;
    let path = format!("/api/v1/contests/{contest_id}/problems/{problem_id}/config/ioi/task");

    let cycle = json!({ "config": { "subtasks": [
        { "name": "A", "test_cases": ["pass1"], "depends_on": ["B"] },
        { "name": "B", "test_cases": ["pass2"], "depends_on": ["A"] },
    ]}});
    let res = app.put_with_token(&path, &cycle, &admin).await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(
        res.body["details"]["fields"][0]["path"], "subtasks[0].depends_on[0]",
        "{}",
        res.text
    );

    let gated = json!({ "config": { "subtasks": [
        { "name": "Open", "test_cases": ["pass1"] },
        { "name": "Broken", "test_cases": ["fail"] },
        { "name": "After", "test_cases": ["pass2"], "depends_on": ["Broken"] },
        { "name": "Last", "test_cases": ["pass1"], "depends_on": ["After"] },
    ]}});
    let res = app.put_with_token(&path, &gated, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let stored = app.get_with_token(&path, &admin).await;
    assert_eq!(
        stored.body["config"]["subtasks"][2]["depends_on"],
        json!(["Broken"]),
        "{}",
        stored.text
    );

    let sub_id = app
        .create_contest_submission(contest_id, problem_id, &contestant, "cpp", CPP_SUM)
        .await;
    let judged = app.wait_for_submission_terminal(sub_id, &admin, 60).await;
    assert_eq!(judged.body["status"], "Judged", "{}", judged.text);
    app.judging_idle().await;
    let scores = app
        .get_with_token(
            &format!(
                "/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/submissions/{sub_id}/subtask-scores"
            ),
            &admin,
        )
        .await;
    assert_eq!(scores.status, 200, "{}", scores.text);
    let by_subtask: Vec<(String, f64)> = scores.body["subtasks"]
        .as_array()
        .expect("subtasks")
        .iter()
        .map(|s| {
            (
                s["name"].as_str().unwrap_or_default().to_owned(),
                s["score"].as_f64().unwrap_or(-1.0),
            )
        })
        .collect();
    assert_eq!(
        by_subtask,
        [
            ("Open".to_owned(), 100.0),
            ("Broken".to_owned(), 0.0),
            ("After".to_owned(), 0.0),
            ("Last".to_owned(), 0.0),
        ],
        "{}",
        scores.text
    );
    let gated: Vec<bool> = scores.body["subtasks"]
        .as_array()
        .expect("subtasks")
        .iter()
        .map(|s| s["gated"].as_bool().unwrap_or(false))
        .collect();
    assert_eq!(gated, [false, false, true, true], "{}", scores.text);

    let task = app
        .get_with_token(
            &format!(
                "/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/problems/{problem_id}/config"
            ),
            &contestant,
        )
        .await;
    assert_eq!(task.status, 200, "{}", task.text);
    assert_eq!(
        task.body["subtasks"][2]["depends_on"],
        json!(["Broken"]),
        "{}",
        task.text
    );
}

/// An IOI problem whose contest-problem `task` config splits test cases
/// `t1` and `t2` into one subtask each. Returns the problem, the contest, and
/// `t2`'s id.
async fn ioi_problem_with_two_subtasks(app: &E2eTestApp, admin: &str) -> (i32, i32, i32) {
    let problem_id = app.create_problem(admin, "IOI Issues").await;
    create_labelled_test_case(app, problem_id, "t1", admin).await;
    let t2 = create_labelled_test_case(app, problem_id, "t2", admin).await;
    let contest_id = app
        .create_typed_contest(admin, "IOI Issues Contest", "ioi", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, admin)
        .await;
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest_id}/problems/{problem_id}/config/ioi/task"),
            &json!({ "config": { "subtasks": [
                { "name": "S1", "test_cases": ["t1"] },
                { "name": "S2", "test_cases": ["t2"] },
            ]}}),
            admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    (problem_id, contest_id, t2)
}

/// The one issue a broken `S2` subtask makes, as the API lists it.
fn assert_s2_issue(issues: &serde_json::Value, contest_id: i32, problem_id: i32) {
    let issues = issues.as_array().expect("an array");
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert_eq!(issues[0]["plugin_id"], "ioi");
    assert_eq!(issues[0]["scope"], "contest_problem");
    assert_eq!(issues[0]["ref_id"], format!("{contest_id}:{problem_id}"));
    assert_eq!(issues[0]["contest_id"], contest_id, "{issues:?}");
    assert_eq!(issues[0]["problem_id"], problem_id, "{issues:?}");
    assert_eq!(
        issues[0]["label"], "A",
        "a contest problem is named by its label: {issues:?}"
    );
    assert_eq!(issues[0]["namespace"], "task");
    assert_eq!(
        issues[0]["errors"][0]["path"], "subtasks[1].test_cases[0]",
        "{issues:?}"
    );
}

/// Renaming a test case a stored config names would leave that config
/// pointing at nothing, so the edit is refused with the issues it would cause
/// and nothing changes. Confirming with `force` commits it, and the problem's
/// config issues then list the config.
#[tokio::test(flavor = "multi_thread")]
async fn renaming_a_test_case_a_config_names_is_refused_until_confirmed() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_rename_admin", "password", "admin")
        .await;
    let (problem_id, contest_id, t2) = ioi_problem_with_two_subtasks(&app, &admin).await;
    let issues_path = format!("/api/v1/problems/{problem_id}/config/issues");
    let issues = app.get_with_token(&issues_path, &admin).await;
    assert_eq!(issues.body, json!([]), "{}", issues.text);

    let tc_path = format!("/api/v1/problems/{problem_id}/test-cases/{t2}");
    let res = app
        .patch_with_token(&tc_path, &json!({ "label": "t9" }), &admin)
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "CONFIG_WOULD_BREAK", "{}", res.text);
    assert_s2_issue(&res.body["details"]["issues"], contest_id, problem_id);
    let stored = app.get_with_token(&tc_path, &admin).await;
    assert_eq!(stored.body["label"], "t2", "{}", stored.text);
    let issues = app.get_with_token(&issues_path, &admin).await;
    assert_eq!(issues.body, json!([]), "{}", issues.text);

    let res = app
        .patch_with_token(
            &format!("{tc_path}?force=true"),
            &json!({ "label": "t9" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["label"], "t9", "{}", res.text);
    let issues = app.get_with_token(&issues_path, &admin).await;
    assert_eq!(issues.status, 200, "{}", issues.text);
    assert_s2_issue(&issues.body, contest_id, problem_id);
}

/// Deleting a test case a stored config names is refused the same way, and
/// commits once confirmed.
#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_test_case_a_config_names_is_refused_until_confirmed() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_delete_admin", "password", "admin")
        .await;
    let (problem_id, contest_id, t2) = ioi_problem_with_two_subtasks(&app, &admin).await;
    let tc_path = format!("/api/v1/problems/{problem_id}/test-cases/{t2}");

    let res = app.delete_with_token(&tc_path, &admin).await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "CONFIG_WOULD_BREAK", "{}", res.text);
    assert_s2_issue(&res.body["details"]["issues"], contest_id, problem_id);
    let stored = app.get_with_token(&tc_path, &admin).await;
    assert_eq!(stored.status, 200, "{}", stored.text);

    let res = app
        .delete_with_token(&format!("{tc_path}?force=true"), &admin)
        .await;
    assert_eq!(res.status, 204, "{}", res.text);
    let issues = app
        .get_with_token(
            &format!("/api/v1/problems/{problem_id}/config/issues"),
            &admin,
        )
        .await;
    assert_s2_issue(&issues.body, contest_id, problem_id);
}

/// A test-data edit that leaves every config valid needs no confirmation,
/// and one that only keeps an issue the problem already had is not refused
/// for it.
#[tokio::test(flavor = "multi_thread")]
async fn a_test_data_edit_that_breaks_no_config_needs_no_confirmation() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_harmless_admin", "password", "admin")
        .await;
    let (problem_id, _contest_id, t2) = ioi_problem_with_two_subtasks(&app, &admin).await;
    let tc_path = format!("/api/v1/problems/{problem_id}/test-cases/{t2}");
    let res = app
        .patch_with_token(&tc_path, &json!({ "score": 70 }), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    let res = app
        .patch_with_token(
            &format!("{tc_path}?force=true"),
            &json!({ "label": "t9" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = post_test_case(&app, problem_id, "t3", 0, "", &admin).await;
    assert_eq!(
        res.status, 201,
        "a case worth nothing ignores nothing: {}",
        res.text
    );
    let res = app
        .patch_with_token(&tc_path, &json!({ "description": "still broken" }), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
}

/// A new test case worth points that no stored subtask names would score
/// nothing, so adding it asks for confirmation with the issue it causes, and
/// `force` adds it with the issue listed.
#[tokio::test(flavor = "multi_thread")]
async fn adding_a_case_worth_points_no_subtask_names_asks_for_confirmation() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_uncounted_admin", "password", "admin")
        .await;
    let (problem_id, contest_id, _) = ioi_problem_with_two_subtasks(&app, &admin).await;
    let res = post_test_case(&app, problem_id, "t3", 50, "", &admin).await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "CONFIG_WOULD_BREAK", "{}", res.text);
    assert_eq!(
        res.body["details"]["issues"][0]["errors"][0]["key"], "ioi.config.task.scoreIgnored",
        "{}",
        res.text
    );

    let res = post_test_case(&app, problem_id, "t3", 50, "?force=true", &admin).await;
    assert_eq!(res.status, 201, "{}", res.text);
    let issues = app
        .get_with_token(
            &format!("/api/v1/problems/{problem_id}/config/issues"),
            &admin,
        )
        .await;
    assert_eq!(
        task_issue_keys(&issues.body, contest_id, problem_id),
        vec!["ioi.config.task.scoreIgnored".to_string()],
        "{}",
        issues.text
    );
}

/// A submission judged while the problem's stored configs have issues says
/// so on its judgement, for staff, so a score computed from a broken config
/// does not pass unnoticed. Fixing the config clears the mark for the next
/// judging.
#[tokio::test(flavor = "multi_thread")]
async fn a_judgement_made_while_a_config_has_issues_is_marked() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_honest_admin", "password", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("ioi_honest_user", "password")
        .await;
    let (problem_id, contest_id, t2) = ioi_problem_with_two_subtasks(&app, &admin).await;
    app.register_for_contest(contest_id, &contestant).await;
    let judgement_marks = |sub_id: i32| {
        let app = &app;
        let admin = admin.clone();
        async move {
            app.wait_for_submission_terminal(sub_id, &admin, 60).await;
            let res = app
                .get_with_token(&format!("/api/v1/submissions/{sub_id}/judgements"), &admin)
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            res.body["data"]
                .as_array()
                .or_else(|| res.body.as_array())
                .expect("judgements")
                .iter()
                .find(|j| j["is_current"] == true)
                .expect("a current judgement")["config_issues"]
                .clone()
        }
    };

    let clean = app
        .create_contest_submission(contest_id, problem_id, &contestant, "cpp", CPP_SUM)
        .await;
    assert_eq!(judgement_marks(clean).await, json!(false));

    let res = app
        .patch_with_token(
            &format!("/api/v1/problems/{problem_id}/test-cases/{t2}?force=true"),
            &json!({ "label": "t9" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let broken = app
        .create_contest_submission(contest_id, problem_id, &contestant, "cpp", CPP_SUM)
        .await;
    assert_eq!(judgement_marks(broken).await, json!(true));

    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest_id}/problems/{problem_id}/config/ioi/task"),
            &json!({ "config": { "subtasks": [
                { "name": "S1", "test_cases": ["t1"] },
                { "name": "S2", "test_cases": ["t9"] },
            ]}}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let fixed = app
        .create_contest_submission(contest_id, problem_id, &contestant, "cpp", CPP_SUM)
        .await;
    assert_eq!(judgement_marks(fixed).await, json!(false));
}

/// A change to a plugin changes which stored configs are checked, and how,
/// so it rechecks the flag of every problem with a config of that plugin:
/// disabling `ioi` leaves its broken config unchecked, enabling it checks it
/// again, and a reload corrects a flag that went stale.
#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_change_rechecks_the_config_issues_of_the_problems_it_configures() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_lifecycle_issues_admin", "password", "admin")
        .await;
    let (problem_id, _contest_id, t2) = ioi_problem_with_two_subtasks(&app, &admin).await;
    let res = app
        .patch_with_token(
            &format!("/api/v1/problems/{problem_id}/test-cases/{t2}?force=true"),
            &json!({ "label": "t9" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(app.config_issues_flag(problem_id).await);

    let res = app
        .post_with_token("/api/v1/admin/plugins/ioi/disable", &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(
        !app.config_issues_flag(problem_id).await,
        "a disabled plugin's configs are not checked"
    );

    let res = app
        .post_with_token("/api/v1/admin/plugins/ioi/enable", &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(app.config_issues_flag(problem_id).await);

    app.set_config_issues_flag(problem_id, false).await;
    let res = app
        .post_with_token("/api/v1/admin/plugins/ioi/reload", &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(app.config_issues_flag(problem_id).await);
}

/// A write to a contest's own configs can change what its problems' configs
/// are checked against, so it rechecks the flag of every problem in the
/// contest, both ways.
#[tokio::test(flavor = "multi_thread")]
async fn a_contest_config_write_rechecks_the_config_issues_of_its_problems() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_contest_issues_admin", "password", "admin")
        .await;
    let (problem_id, contest_id, t2) = ioi_problem_with_two_subtasks(&app, &admin).await;
    let contest_config = format!("/api/v1/contests/{contest_id}/config/ioi/contest");
    let write_contest_config = |mode: &'static str| {
        let (app, admin, path) = (&app, admin.clone(), contest_config.clone());
        async move {
            let res = app
                .put_with_token(
                    &path,
                    &json!({ "config": { "scoring_mode": mode } }),
                    &admin,
                )
                .await;
            app.set_enablement(&path, Some(true), &admin).await;
            assert_eq!(res.status, 200, "{}", res.text);
        }
    };

    app.set_config_issues_flag(problem_id, true).await;
    write_contest_config("sum_best_subtask").await;
    assert!(
        !app.config_issues_flag(problem_id).await,
        "no config has issues, so the stale flag is cleared"
    );

    let res = app
        .patch_with_token(
            &format!("/api/v1/problems/{problem_id}/test-cases/{t2}?force=true"),
            &json!({ "label": "t9" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    app.set_config_issues_flag(problem_id, false).await;
    write_contest_config("max_submission").await;
    assert!(
        app.config_issues_flag(problem_id).await,
        "the broken subtask config sets the stale flag again"
    );
}

/// An IOI problem whose contest-problem config names a test case that is
/// renamed away, so its `config_issues` flag is set. Returns the problem and
/// the contest.
async fn ioi_problem_with_a_config_issue(app: &E2eTestApp, admin: &str) -> (i32, i32) {
    let (problem_id, contest_id, t2) = ioi_problem_with_two_subtasks(app, admin).await;
    let res = app
        .patch_with_token(
            &format!("/api/v1/problems/{problem_id}/test-cases/{t2}?force=true"),
            &json!({ "label": "t9" }),
            admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(app.config_issues_flag(problem_id).await);
    (problem_id, contest_id)
}

/// Removing a problem from a contest deletes its configs in that contest, so
/// an issue only they had goes with them, and so does the flag.
#[tokio::test(flavor = "multi_thread")]
async fn removing_a_contest_problem_clears_the_config_issues_its_configs_had() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_remove_issues_admin", "password", "admin")
        .await;
    let (problem_id, contest_id) = ioi_problem_with_a_config_issue(&app, &admin).await;

    let res = app
        .delete_with_token(
            &format!("/api/v1/contests/{contest_id}/problems/{problem_id}"),
            &admin,
        )
        .await;
    assert_eq!(res.status, 204, "{}", res.text);
    let issues = app
        .get_with_token(
            &format!("/api/v1/problems/{problem_id}/config/issues"),
            &admin,
        )
        .await;
    assert_eq!(issues.body, json!([]), "{}", issues.text);
    assert!(!app.config_issues_flag(problem_id).await);
}

/// The bulk removal deletes the same configs, and clears the flag the same
/// way.
#[tokio::test(flavor = "multi_thread")]
async fn bulk_removing_contest_problems_clears_the_config_issues_their_configs_had() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_bulk_issues_admin", "password", "admin")
        .await;
    let (problem_id, contest_id) = ioi_problem_with_a_config_issue(&app, &admin).await;

    let res = app
        .delete_with_body_and_token(
            &format!("/api/v1/contests/{contest_id}/problems/bulk"),
            &json!({ "problem_ids": [problem_id] }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(!app.config_issues_flag(problem_id).await);
}

/// Deleting a contest deletes its configs and those of its problems in it,
/// so the flag those configs set clears.
#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_contest_clears_the_config_issues_its_configs_had() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_contest_delete_issues_admin", "password", "admin")
        .await;
    let (problem_id, contest_id) = ioi_problem_with_a_config_issue(&app, &admin).await;

    let res = app
        .delete_with_token(&format!("/api/v1/contests/{contest_id}"), &admin)
        .await;
    assert_eq!(res.status, 204, "{}", res.text);
    assert!(!app.config_issues_flag(problem_id).await);
}

/// A server start loads plugins that may check configs differently than the
/// ones that checked them last, and finds configs no running server checked
/// (a restored bundle's), so it rechecks the flag of every problem with a
/// stored config, both ways.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_start_rechecks_the_config_issues_of_every_configured_problem() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_start_issues_admin", "password", "admin")
        .await;
    let (broken, _) = ioi_problem_with_a_config_issue(&app, &admin).await;
    let (clean, _, _) = ioi_problem_with_two_subtasks(&app, &admin).await;
    app.set_config_issues_flag(broken, false).await;
    app.set_config_issues_flag(clean, true).await;

    app.restart_plugins().await;
    assert!(app.config_issues_flag(broken).await);
    assert!(!app.config_issues_flag(clean).await);
}

/// The keys of every error the issues list for `ioi/task` of
/// `contest_id:problem_id`, in order; empty when it lists none.
fn task_issue_keys(issues: &serde_json::Value, contest_id: i32, problem_id: i32) -> Vec<String> {
    issues
        .as_array()
        .expect("an array")
        .iter()
        .filter(|issue| {
            issue["plugin_id"] == "ioi"
                && issue["namespace"] == "task"
                && issue["ref_id"] == format!("{contest_id}:{problem_id}")
        })
        .flat_map(|issue| issue["errors"].as_array().expect("errors").clone())
        .map(|error| error["key"].as_str().unwrap_or_default().to_string())
        .collect()
}

/// A problem IOI judging would refuse is a config issue as soon as an IOI
/// contest uses it, whether or not a task config is stored: the plugin that
/// provides the contest's type checks its defaults there. The condition is
/// the data's, not the config's, so a task config is stored meanwhile, and
/// the issue clears once the data is ready.
#[tokio::test(flavor = "multi_thread")]
async fn an_ioi_problem_with_nothing_to_judge_is_a_config_issue_with_no_config_stored() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_unready_admin", "password", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "IOI Unready").await;
    let contest_id = app
        .create_typed_contest(&admin, "IOI Unready Contest", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    let problem_issues = format!("/api/v1/problems/{problem_id}/config/issues");
    let contest_issues = format!("/api/v1/contests/{contest_id}/config/issues");
    let keys = |path: &str| {
        let (app, admin, path) = (&app, admin.clone(), path.to_string());
        async move {
            let res = app.get_with_token(&path, &admin).await;
            assert_eq!(res.status, 200, "{}", res.text);
            task_issue_keys(&res.body, contest_id, problem_id)
        }
    };
    assert!(keys(&problem_issues).await.is_empty());
    assert!(!app.config_issues_flag(problem_id).await);

    let res = app
        .patch_with_token(
            &format!("/api/v1/contests/{contest_id}"),
            &json!({ "contest_type": "ioi" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let no_test_cases = vec!["ioi.config.task.problemHasNoTestCases".to_string()];
    assert_eq!(keys(&problem_issues).await, no_test_cases);
    assert_eq!(keys(&contest_issues).await, no_test_cases);
    assert!(
        app.config_issues_flag(problem_id).await,
        "the contest's new type checks the problem"
    );

    // A test case that scores nothing leaves nothing to judge; no config is
    // stored yet, so the change needs no confirmation.
    let res = app
        .post_with_token(
            &format!("/api/v1/problems/{problem_id}/test-cases"),
            &json!({
                "input": "1 2",
                "expected_output": "3",
                "score": 0,
                "is_sample": false,
            }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let weightless = res.id();

    let task = format!("/api/v1/contests/{contest_id}/problems/{problem_id}/config/ioi/task");
    let res = app
        .put_with_token(&task, &json!({ "config": { "subtasks": [] } }), &admin)
        .await;
    assert_eq!(
        res.status, 200,
        "data that is not ready refuses no config: {}",
        res.text
    );
    assert_eq!(
        keys(&problem_issues).await,
        vec!["ioi.config.task.nothingToScore".to_string()]
    );
    assert!(app.config_issues_flag(problem_id).await);

    let res = app
        .patch_with_token(
            &format!("/api/v1/problems/{problem_id}/test-cases/{weightless}"),
            &json!({ "score": 10 }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(keys(&problem_issues).await.is_empty());
    assert!(keys(&contest_issues).await.is_empty());
    assert!(!app.config_issues_flag(problem_id).await);

    let res = app.delete_with_token(&task, &admin).await;
    assert_eq!(res.status, 204, "{}", res.text);
    let other = app.create_problem(&admin, "IOI Unready Too").await;
    app.add_problem_to_contest_with_label(contest_id, other, "B", &admin)
        .await;
    assert!(
        app.config_issues_flag(other).await,
        "joining an IOI contest checks the problem"
    );
    assert!(!app.config_issues_flag(problem_id).await);
}

/// A config write holds the problem's row lock, the lock a test-data change
/// holds, from its check until it commits: a rename that commits while the
/// write waits is what the write is checked against, so a config naming the
/// old label is stored with its issue listed and the problem flagged, never
/// stored as clean.
#[tokio::test(flavor = "multi_thread")]
async fn a_config_write_is_checked_against_test_data_a_concurrent_change_commits() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};

    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_locked_write_admin", "password", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "IOI Locked Write").await;
    create_labelled_test_case(&app, problem_id, "t1", &admin).await;
    let t2 = create_labelled_test_case(&app, problem_id, "t2", &admin).await;
    let contest_id = app
        .create_typed_contest(&admin, "IOI Locked Write Contest", "ioi", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;

    // A test-data change in flight: it holds the problem's row lock and has
    // renamed `t2`, uncommitted.
    let edit = app.db.begin().await.expect("begin");
    edit.execute_unprepared(&format!(
        "SELECT id FROM problem WHERE id = {problem_id} FOR UPDATE"
    ))
    .await
    .expect("lock the problem");
    edit.execute_unprepared(&format!(
        "UPDATE test_case SET label = 't9' WHERE id = {t2}"
    ))
    .await
    .expect("rename t2");

    let path = format!("/api/v1/contests/{contest_id}/problems/{problem_id}/config/ioi/task");
    let body = json!({ "config": { "subtasks": [{ "name": "S", "test_cases": ["t2"] }] } });
    let write = app.put_with_token(&path, &body, &admin);
    tokio::pin!(write);
    let waits_on_a_lock = || async {
        app.db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT count(*) AS n FROM pg_stat_activity \
                 WHERE datname = current_database() AND wait_event_type = 'Lock'",
            ))
            .await
            .expect("pg_stat_activity")
            .expect("a row")
            .try_get::<i64>("", "n")
            .expect("n")
            > 0
    };
    loop {
        tokio::select! {
            res = &mut write => panic!(
                "the write finished while a test-data change held the problem's lock: {}",
                res.text
            ),
            waiting = waits_on_a_lock() => if waiting { break },
        }
    }
    edit.commit().await.expect("commit the rename");

    let res = write.await;
    assert_eq!(res.status, 200, "{}", res.text);
    let issues = app
        .get_with_token(
            &format!("/api/v1/problems/{problem_id}/config/issues"),
            &admin,
        )
        .await;
    assert_eq!(
        task_issue_keys(&issues.body, contest_id, problem_id),
        vec![
            "ioi.config.task.unknownTestCase".to_string(),
            "ioi.config.task.scoreIgnored".to_string(),
            "ioi.config.task.scoreIgnored".to_string(),
            "ioi.config.task.nothingToScore".to_string(),
        ],
        "the write was checked against the renamed test case: {}",
        issues.text
    );
    assert!(app.config_issues_flag(problem_id).await);
}

/// Whether a contest's results are held, as a route that asks reads it: a
/// level that hides the board's per-problem scores holds them while the
/// contest runs, an end moved later holds them again, a level that shows
/// them holds nothing, and a board only staff read holds them until the
/// end. Each saved setting reads at once.
#[tokio::test(flavor = "multi_thread")]
async fn the_results_hold_follows_the_feedback_level_and_the_end() {
    use broccoli_server_sdk::types::ResultsHeld;
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_hold_admin", "password", "admin")
        .await;
    let contest_id = app
        .create_typed_contest(&admin, "IOI Hold", "ioi", true, true)
        .await;
    let held = || server::services::results_hold::results_held(app.state(), contest_id);
    set_ioi_contest_config(
        &app,
        contest_id,
        &admin,
        json!({ "feedback_level": "total_only", "scoreboard_visibility": "all_contest_viewers" }),
    )
    .await;
    assert_eq!(held().await, ResultsHeld::Held, "running");

    let contest_path = format!("/api/v1/contests/{contest_id}");
    let set_end = |end: chrono::DateTime<Utc>| {
        let (app, admin, path) = (&app, &admin, &contest_path);
        async move {
            let res = app
                .patch_with_token(path, &json!({ "end_time": end.to_rfc3339() }), admin)
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
        }
    };
    set_end(Utc::now() - Duration::minutes(1)).await;
    assert_eq!(held().await, ResultsHeld::Open, "ended");
    set_end(Utc::now() + Duration::hours(1)).await;
    assert_eq!(held().await, ResultsHeld::Held, "an end moved later");

    set_ioi_contest_config(
        &app,
        contest_id,
        &admin,
        json!({ "feedback_level": "full", "scoreboard_visibility": "all_contest_viewers" }),
    )
    .await;
    assert_eq!(held().await, ResultsHeld::Open, "full feedback");
    set_ioi_contest_config(
        &app,
        contest_id,
        &admin,
        json!({ "scoreboard_visibility": "admins_only" }),
    )
    .await;
    assert_eq!(held().await, ResultsHeld::Held, "a board only staff read");
    // After the end every viewer reads the full board, whoever read it before.
    set_end(Utc::now() - Duration::minutes(1)).await;
    assert_eq!(
        held().await,
        ResultsHeld::Open,
        "a staff board, after the end"
    );
}

/// A disqualified contestant stays on the board with their scores, last and
/// unranked, so those below them move up; only staff read why. The feeds a
/// broadcast reads mark their row and their runs.
#[tokio::test(flavor = "multi_thread")]
async fn a_disqualified_contestant_is_shown_last_and_unranked() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_dq_admin", "password", "admin")
        .await;
    let copier = app
        .create_authenticated_user("ioi_dq_copier", "password")
        .await;
    let honest = app
        .create_authenticated_user("ioi_dq_honest", "password")
        .await;
    let problem_id = app.create_problem(&admin, "IOI DQ Problem").await;
    app.create_test_case(problem_id, &admin).await;
    let contest_id = app
        .create_typed_contest(&admin, "IOI DQ Contest", "ioi", true, true)
        .await;
    set_ioi_contest_config(
        &app,
        contest_id,
        &admin,
        json!({
            "scoring_mode": "max_submission",
            "scoreboard_visibility": "all_contest_viewers",
        }),
    )
    .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    app.register_for_contest(contest_id, &copier).await;
    app.register_for_contest(contest_id, &honest).await;
    seed_accepted_ioi_submission(&app, "ioi_dq_copier", problem_id, contest_id, 100.0).await;
    seed_accepted_ioi_submission(&app, "ioi_dq_honest", problem_id, contest_id, 40.0).await;
    let copier_id = user::Entity::find()
        .filter(user::Column::Username.eq("ioi_dq_copier"))
        .one(&app.db)
        .await
        .expect("query the copier")
        .expect("the copier exists")
        .id;
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest_id}/participants/disqualification"),
            &json!({
                "user_ids": [copier_id],
                "disqualified": true,
                "reason": "Copied code",
            }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    let ioi = format!("/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}");
    let res = app
        .get_with_token(&format!("{ioi}/scoreboard"), &admin)
        .await;
    let rows = res.body["rankings"].as_array().expect("rankings");
    assert_eq!(rows[0]["username"], "ioi_dq_honest", "{}", res.text);
    assert_eq!(rows[0]["rank"], 1, "{}", res.text);
    assert!(rows[0].get("disqualified").is_none(), "{}", res.text);
    assert_eq!(rows[1]["username"], "ioi_dq_copier", "{}", res.text);
    assert!(rows[1]["rank"].is_null(), "{}", res.text);
    assert_eq!(rows[1]["total_score"], 100.0, "its scores stay on its row");
    assert_eq!(rows[1]["disqualified"], true);
    assert_eq!(rows[1]["disqualified_reason"], "Copied code");

    let res = app
        .get_with_token(&format!("{ioi}/scoreboard"), &honest)
        .await;
    let row = &res.body["rankings"][1];
    assert_eq!(row["disqualified"], true, "{}", res.text);
    assert!(row.get("disqualified_reason").is_none(), "{}", res.text);

    let res = app.get_with_token(&format!("{ioi}/board"), &admin).await;
    assert_eq!(res.body["rows"][1]["disqualified"], true, "{}", res.text);
    let res = app.get_with_token(&format!("{ioi}/runs"), &admin).await;
    let marked: Vec<_> = res.body["runs"]
        .as_array()
        .expect("runs")
        .iter()
        .filter(|run| run["disqualified"] == true)
        .map(|run| run["user_id"].as_i64())
        .collect();
    assert_eq!(marked, [Some(i64::from(copier_id))], "{}", res.text);
}
