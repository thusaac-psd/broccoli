use chrono::Utc;
use common::{SubmissionStatus, Verdict};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;
use server::entity::{submission, user};

use crate::common::E2eTestApp;

async fn seed_contest_submission(
    app: &E2eTestApp,
    username: &str,
    problem_id: i32,
    contest_id: i32,
    contest_type: &str,
) -> i32 {
    let user_model = user::Entity::find()
        .filter(user::Column::Username.eq(username))
        .one(&app.db)
        .await
        .expect("query contestant")
        .expect("contestant should exist");
    let now = Utc::now();
    submission::ActiveModel {
        files: Set(json!([{ "filename": "main.cpp", "content": CPP_SUM }])),
        language: Set("cpp".into()),
        user_id: Set(user_model.id),
        problem_id: Set(problem_id),
        contest_id: Set(Some(contest_id)),
        contest_type: Set(contest_type.into()),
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
    .expect("insert contest submission")
    .id
}

#[tokio::test(flavor = "multi_thread")]
async fn ioi_contest_full_lifecycle() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ioi_lc_admin", "pass1234", "admin")
        .await;
    let user1 = app
        .create_authenticated_user("ioi_lc_user1", "pass1234")
        .await;
    let user2 = app
        .create_authenticated_user("ioi_lc_user2", "pass1234")
        .await;

    let p1 = app.create_problem(&admin, "IOI P1").await;
    app.create_test_case_with(p1, "3\n1 2 3", "6", 50, true, &admin)
        .await;
    app.create_test_case_with(p1, "4\n1 2 3 4", "10", 50, false, &admin)
        .await;

    let p2 = app.create_problem(&admin, "IOI P2").await;
    app.create_test_case_with(p2, "2\n5 5", "10", 100, true, &admin)
        .await;

    let contest_id = app
        .create_typed_contest(&admin, "IOI Lifecycle", "ioi", true, true)
        .await;
    let config_path = format!("/api/v1/contests/{contest_id}/config/ioi/contest");
    let config = app
        .put_with_token(
            &config_path,
            &json!({ "config": { "scoring_mode": "max_submission" } }),
            &admin,
        )
        .await;
    assert_eq!(config.status, 200, "{}", config.text);
    app.set_enablement(&config_path, Some(true), &admin).await;
    app.add_problem_to_contest_with_label(contest_id, p1, "A", &admin)
        .await;
    app.add_problem_to_contest_with_label(contest_id, p2, "B", &admin)
        .await;

    app.register_for_contest(contest_id, &user1).await;
    app.register_for_contest(contest_id, &user2).await;

    seed_contest_submission(&app, "ioi_lc_user1", p1, contest_id, "ioi").await;
    seed_contest_submission(&app, "ioi_lc_user1", p2, contest_id, "ioi").await;
    seed_contest_submission(&app, "ioi_lc_user2", p1, contest_id, "ioi").await;
    seed_contest_submission(&app, "ioi_lc_user2", p2, contest_id, "ioi").await;

    let contest_res = app
        .get_with_token(&format!("/api/v1/contests/{contest_id}"), &admin)
        .await;
    assert_eq!(contest_res.status, 200);
    assert_eq!(
        contest_res.body["contest_type"].as_str().unwrap_or(""),
        "ioi"
    );

    let list = app
        .get_with_token(
            &format!("/api/v1/contests/{contest_id}/submissions"),
            &admin,
        )
        .await;
    assert_eq!(list.status, 200);
    let total = list.body["data"].as_array().unwrap().len() as u64;
    assert!(
        total >= 4,
        "Contest should have at least 4 submissions, got {total}"
    );

    let scoreboard = app
        .get_with_token(
            &format!("/api/v1/p/ioi/api/plugins/ioi/contests/{contest_id}/scoreboard"),
            &admin,
        )
        .await;
    assert_eq!(
        scoreboard.status, 200,
        "Scoreboard endpoint should return 200, got {}",
        scoreboard.status
    );

    let my_info = app
        .get_with_token(&format!("/api/v1/contests/{contest_id}/me"), &user1)
        .await;
    assert_eq!(my_info.status, 200);
    assert!(my_info.body["is_registered"].as_bool().unwrap());
}

use crate::common::CPP_SUM;
