//! The contest-day operations view: judging holds, the system-error
//! drill-down and what users' browsers report, through the API.

use crate::common::{TestApp, routes};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::json;

async fn user_id(app: &TestApp, token: &str) -> i32 {
    let me = app.get_with_token(routes::ME, token).await;
    assert_eq!(me.status, 200, "{}", me.text);
    me.body["id"].as_i64().expect("user id") as i32
}

async fn exec(app: &TestApp, sql: String) {
    app.db
        .execute_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect("statement");
}

/// A queued submission of `user` to `problem_id`, as the submit handlers
/// insert it.
async fn queued_submission(app: &TestApp, user: i32, problem_id: i32) -> i32 {
    use sea_orm::Set;
    app.insert_submission(server::entity::submission::ActiveModel {
        contest_type: Set("standard".into()),
        files: Set(json!([])),
        language: Set("cpp".into()),
        user_id: Set(user),
        problem_id: Set(problem_id),
        created_at: Set(chrono::Utc::now()),
        ..Default::default()
    })
    .await
    .id
}

mod holds {
    use super::*;

    #[tokio::test]
    async fn only_judging_staff_hold_judging() {
        let app = TestApp::spawn().await;
        let contestant = app
            .create_user_with_role("ops_hold_c", "pass1234", "contestant")
            .await;
        let res = app
            .post_with_token(routes::SYSTEM_HOLDS, &json!({"reason": "x"}), &contestant)
            .await;
        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
        let res = app
            .delete_with_token(&routes::system_hold(1), &contestant)
            .await;
        assert_eq!(res.status, 403);
    }

    #[tokio::test]
    async fn a_hold_shows_on_the_overview_with_what_it_keeps_waiting_until_released() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("ops_hold_a", "pass1234", "admin")
            .await;
        let admin_id = user_id(&app, &admin).await;
        let problem = app.insert_public_problem("Held").await;
        queued_submission(&app, admin_id, problem).await;

        let res = app
            .post_with_token(
                routes::SYSTEM_HOLDS,
                &json!({"problem_id": problem, "reason": "  test 14 is wrong  "}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["problem_id"], problem);
        assert_eq!(res.body["problem_title"], "Held");
        assert_eq!(res.body["reason"], "test 14 is wrong");
        assert_eq!(res.body["held_by"], "ops_hold_a");
        assert_eq!(res.body["waiting"], 1);
        let id = res.body["id"].as_i64().unwrap();

        let overview = app.get_with_token(routes::SYSTEM_OVERVIEW, &admin).await;
        assert_eq!(overview.status, 200, "{}", overview.text);
        assert_eq!(overview.body["holds"].as_array().unwrap().len(), 1);
        assert_eq!(overview.body["submissions_held"], 1);
        assert_eq!(overview.body["submissions_queued"], 0);

        let res = app
            .delete_with_token(&routes::system_hold(id), &admin)
            .await;
        assert_eq!(res.status, 204, "{}", res.text);
        let res = app
            .delete_with_token(&routes::system_hold(id), &admin)
            .await;
        assert_eq!(res.status, 404);
        let overview = app.get_with_token(routes::SYSTEM_OVERVIEW, &admin).await;
        assert!(overview.body["holds"].as_array().unwrap().is_empty());
        assert_eq!(overview.body["submissions_held"], 0);
    }

    #[tokio::test]
    async fn a_hold_needs_a_reason_and_a_problem_that_exists() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("ops_hold_v", "pass1234", "admin")
            .await;
        let res = app
            .post_with_token(routes::SYSTEM_HOLDS, &json!({"reason": "   "}), &admin)
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
        let res = app
            .post_with_token(
                routes::SYSTEM_HOLDS,
                &json!({"problem_id": 987_654, "reason": "x"}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 404);
    }
}

mod system_errors {
    use super::*;

    #[tokio::test]
    async fn staff_drill_into_each_system_error_and_who_it_hit() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("ops_se_a", "pass1234", "admin")
            .await;
        let contestant = app
            .create_user_with_role("ops_se_c", "pass1234", "contestant")
            .await;
        let contestant_id = user_id(&app, &contestant).await;
        let problem = app.insert_public_problem("Broken checker").await;
        let submission = queued_submission(&app, contestant_id, problem).await;
        exec(
            &app,
            format!(
                "UPDATE submission_judgement SET status = 'SystemError', is_finalized = TRUE, \
                     finalized_at = NOW(), error_stands = TRUE, error_code = 'CHECKER_FAILED', \
                     error_message = 'checker exited 3' WHERE submission_id = {submission}"
            ),
        )
        .await;

        let res = app.get_with_token(routes::SYSTEM_ERRORS, &contestant).await;
        assert_eq!(res.status, 403, "contestants see no one's errors");

        let res = app.get_with_token(routes::SYSTEM_ERRORS, &admin).await;
        assert_eq!(res.status, 200, "{}", res.text);
        let errors = res.body["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 1, "{}", res.text);
        assert_eq!(errors[0]["submission_id"], submission);
        assert_eq!(errors[0]["error_code"], "CHECKER_FAILED");
        assert_eq!(errors[0]["error_message"], "checker exited 3");
        assert_eq!(errors[0]["stands"], true);
        assert_eq!(errors[0]["user"]["username"], "ops_se_c");
        assert_eq!(errors[0]["problem_title"], "Broken checker");

        let res = app
            .get_with_token(&format!("{}?q=nobody", routes::SYSTEM_ERRORS), &admin)
            .await;
        assert!(res.body["errors"].as_array().unwrap().is_empty());
        let res = app
            .get_with_token(&format!("{}?q=SE_C", routes::SYSTEM_ERRORS), &admin)
            .await;
        assert_eq!(res.body["errors"].as_array().unwrap().len(), 1);

        let overview = app.get_with_token(routes::SYSTEM_OVERVIEW, &admin).await;
        assert_eq!(
            overview.body["judging"]["system_errors"],
            json!([{"code": "CHECKER_FAILED", "count": 1}])
        );
        let alerts = overview.body["alerts"].as_array().unwrap();
        assert!(
            alerts
                .iter()
                .any(|a| a["kind"] == "system_errors" && a["count"] == 1),
            "{alerts:?}"
        );
    }
}

mod client_issues {
    use super::*;

    #[tokio::test]
    async fn only_a_signed_in_browser_reports_an_issue() {
        let app = TestApp::spawn().await;
        let res = app
            .post_without_token(
                routes::TELEMETRY_ISSUES,
                &json!({"kind": "crash", "summary": "x"}),
            )
            .await;
        assert_eq!(res.status, 401);
    }

    #[tokio::test]
    async fn repeats_fold_reports_stand_alone_and_operators_resolve_them() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("ops_ci_a", "pass1234", "admin")
            .await;
        let contestant = app
            .create_user_with_role("ops_ci_c", "pass1234", "contestant")
            .await;
        let failed = json!({
            "kind": "request_failed",
            "summary": "Submitting failed",
            "detail": {"request": "POST /problems/:id/submissions", "status": 502, "page": "/problems/1"},
        });
        for _ in 0..2 {
            let res = app
                .post_with_token(routes::TELEMETRY_ISSUES, &failed, &contestant)
                .await;
            assert_eq!(res.status, 204, "{}", res.text);
        }
        let report = json!({
            "kind": "report",
            "summary": "My screen froze",
            "contest_id": 424_242,
            "detail": {"recent": [{"kind": "request_failed", "summary": "Submitting failed", "secs_ago": 4}]},
        });
        let res = app
            .post_with_token(routes::TELEMETRY_ISSUES, &report, &contestant)
            .await;
        assert_eq!(
            res.status, 204,
            "a contest that does not exist is left out: {}",
            res.text
        );

        let res = app
            .get_with_token(routes::SYSTEM_CLIENT_ISSUES, &contestant)
            .await;
        assert_eq!(res.status, 403);

        let res = app
            .get_with_token(routes::SYSTEM_CLIENT_ISSUES, &admin)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let issues = res.body["issues"].as_array().unwrap();
        assert_eq!(issues.len(), 2, "{}", res.text);
        let report = issues.iter().find(|i| i["kind"] == "report").unwrap();
        assert_eq!(report["summary"], "My screen froze");
        assert_eq!(report["user"]["username"], "ops_ci_c");
        assert_eq!(report["contest_id"], serde_json::Value::Null);
        assert_eq!(report["detail"]["recent"][0]["secs_ago"], 4);
        let failed = issues
            .iter()
            .find(|i| i["kind"] == "request_failed")
            .unwrap();
        assert_eq!(failed["occurrences"], 2, "the repeat folded");
        assert_eq!(failed["detail"]["status"], 502);

        let overview = app.get_with_token(routes::SYSTEM_OVERVIEW, &admin).await;
        assert_eq!(overview.body["client_issues"]["open_reports"], 1);
        assert_eq!(
            overview.body["client_issues"]["kinds"],
            json!([{"kind": "request_failed", "users": 1, "occurrences": 2}])
        );
        assert!(
            overview.body["alerts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["kind"] == "technical_reports")
        );

        let id = report["id"].as_i64().unwrap();
        let res = app
            .post_with_token(&routes::system_client_issue_resolve(id), &json!({}), &admin)
            .await;
        assert_eq!(res.status, 204, "{}", res.text);
        let res = app
            .get_with_token(
                &format!("{}?open_only=true", routes::SYSTEM_CLIENT_ISSUES),
                &admin,
            )
            .await;
        let open = res.body["issues"].as_array().unwrap();
        assert!(open.iter().all(|i| i["kind"] != "report"), "{open:?}");
    }

    #[tokio::test]
    async fn a_user_opens_only_so_many_issues_per_window() {
        let app = TestApp::spawn().await;
        let contestant = app
            .create_user_with_role("ops_ci_q", "pass1234", "contestant")
            .await;
        let quota = server::services::client_issues::USER_QUOTA;
        for n in 0..quota + 5 {
            let res = app
                .post_with_token(
                    routes::TELEMETRY_ISSUES,
                    &json!({"kind": "crash", "summary": format!("crash {n}")}),
                    &contestant,
                )
                .await;
            assert_eq!(res.status, 204, "{}", res.text);
        }
        let kept = app
            .db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT COUNT(*)::bigint AS n FROM client_issue".to_string(),
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get::<i64>("", "n")
            .unwrap();
        assert_eq!(kept, quota);
    }
}

mod offline_workers {
    use super::*;

    #[tokio::test]
    async fn a_worker_seen_before_and_silent_now_is_offline_until_forgotten() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("ops_ow_a", "pass1234", "admin")
            .await;
        server::services::worker_sightings::record(
            &app.db,
            &[server::services::worker_sightings::Seen {
                worker_id: "lab-pc-17".into(),
                hostname: Some("lab-pc-17.local".into()),
                ip_addresses: vec!["10.0.3.17".into()],
            }],
        )
        .await
        .unwrap();

        let overview = app.get_with_token(routes::SYSTEM_OVERVIEW, &admin).await;
        let offline = overview.body["offline_workers"].as_array().unwrap();
        assert_eq!(offline.len(), 1, "{}", overview.text);
        assert_eq!(offline[0]["id"], "lab-pc-17");
        assert_eq!(offline[0]["ip_addresses"], json!(["10.0.3.17"]));
        assert!(
            overview.body["alerts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["kind"] == "workers_offline" && a["count"] == 1)
        );

        let forget = "/api/v1/admin/system/workers/lab-pc-17/sighting";
        let res = app.delete_with_token(forget, &admin).await;
        assert_eq!(res.status, 204, "{}", res.text);
        let res = app.delete_with_token(forget, &admin).await;
        assert_eq!(res.status, 404);
        let overview = app.get_with_token(routes::SYSTEM_OVERVIEW, &admin).await;
        assert!(
            overview.body["offline_workers"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
}
