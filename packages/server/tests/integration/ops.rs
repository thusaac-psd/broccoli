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

        // A judge, who may release it, reads it with their own alerts; staff
        // who may not are told of none.
        let judge = app
            .create_user_with_role("ops_hold_judge", "pass1234", "judge")
            .await;
        let alerts = app.get_with_token("/api/v1/alerts", &judge).await;
        assert_eq!(alerts.status, 200, "{}", alerts.text);
        assert_eq!(alerts.body["holds"][0]["id"], id, "{}", alerts.text);
        let organizer = app
            .create_user_with_permissions("ops_hold_org", "pass1234", &["contest:manage"])
            .await;
        let alerts = app.get_with_token("/api/v1/alerts", &organizer).await;
        assert!(alerts.body["holds"].as_array().unwrap().is_empty());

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

    /// Held work waits on purpose, so it leaves the queue cap to the work
    /// that is actually being judged: a contest keeps submitting through a
    /// hold.
    #[tokio::test]
    async fn held_work_does_not_fill_the_queue_cap() {
        use crate::common::SpawnOptions;
        let app = TestApp::spawn_with_options(SpawnOptions {
            max_queued_submissions: Some(1),
            disable_claim_fiber: true,
            ..Default::default()
        })
        .await;
        let admin = app
            .create_user_with_role("ops_hold_cap_a", "pass1234", "admin")
            .await;
        let contestant = app
            .create_authenticated_user("ops_hold_cap_c", "pass1234")
            .await;
        let admin_id = user_id(&app, &admin).await;
        let held = app.insert_public_problem("Held").await;
        let open = app.insert_public_problem("Open").await;
        queued_submission(&app, admin_id, held).await;
        let res = app
            .post_with_token(
                routes::SYSTEM_HOLDS,
                &json!({"problem_id": held, "reason": "x"}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let body = json!({
            "files": [{"filename": "main.cpp", "content": "int main() {}"}],
            "language": "cpp",
        });

        let res = app
            .post_with_token(&routes::problem_submissions(held), &body, &contestant)
            .await;
        assert_eq!(res.status, 201, "a held queue admits: {}", res.text);
        let res = app
            .post_with_token(&routes::problem_submissions(open), &body, &contestant)
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
        // The open problem's queued submission is judged work: the cap holds.
        let res = app
            .post_with_token(&routes::problem_submissions(open), &body, &contestant)
            .await;
        assert_eq!(res.status, 503, "{}", res.text);
        assert_eq!(res.body["code"], "QUEUE_OVERLOADED");

        // Holding everything holds that one too.
        let res = app
            .post_with_token(routes::SYSTEM_HOLDS, &json!({"reason": "x"}), &admin)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let res = app
            .post_with_token(&routes::problem_submissions(open), &body, &contestant)
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
    }
}

mod backlog {
    use super::*;

    /// Parked work (no enabled plugin judges it) has its own alert; it never
    /// makes the oldest wait look like judging fell behind.
    #[tokio::test]
    async fn parked_work_is_not_the_oldest_waiting() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("ops_bl_a", "pass1234", "admin")
            .await;
        let admin_id = user_id(&app, &admin).await;
        let problem = app.insert_public_problem("Parked").await;
        exec(
            &app,
            "INSERT INTO plugin (id, is_enabled, governs) VALUES \
             ('ops-parked', false, '{\"visibility\": false, \"contest_types\": [\"ops-parked-x\"], \"problem_types\": [], \"checker_formats\": [], \"languages\": [], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \"config_namespaces\": [], \"outside_contest\": []}')"
                .into(),
        )
        .await;
        let id = queued_submission(&app, admin_id, problem).await;
        exec(
            &app,
            format!("UPDATE submission SET contest_type = 'ops-parked-x' WHERE id = {id}"),
        )
        .await;
        exec(
            &app,
            format!(
                "UPDATE submission_judgement SET queued_at = NOW() - interval '1 hour' \
                 WHERE submission_id = {id}"
            ),
        )
        .await;

        let res = app.get_with_token(routes::SYSTEM_OVERVIEW, &admin).await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["submissions_parked"], 1, "{}", res.text);
        assert_eq!(
            res.body["judging"]["oldest_waiting_secs"],
            serde_json::Value::Null,
            "nothing judgeable waits"
        );
        assert!(
            res.body["alerts"]
                .as_array()
                .unwrap()
                .iter()
                .all(|a| a["kind"] != "oldest_waiting"),
            "{}",
            res.text
        );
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
    #[tokio::test]
    async fn system_errors_page_on_the_server_and_count_every_code() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("ops_sp_a", "pass1234", "admin")
            .await;
        let contestant = app
            .create_user_with_role("ops_sp_c", "pass1234", "contestant")
            .await;
        let contestant_id = user_id(&app, &contestant).await;
        let problem = app.insert_public_problem("Paged").await;
        for code in ["CHECKER_FAILED", "CHECKER_FAILED", "NULL"] {
            let submission = queued_submission(&app, contestant_id, problem).await;
            let code = if code == "NULL" {
                "NULL".to_string()
            } else {
                format!("'{code}'")
            };
            exec(
                &app,
                format!(
                    "UPDATE submission_judgement SET status = 'SystemError', is_finalized = TRUE, \
                         finalized_at = NOW(), error_stands = TRUE, error_code = {code} \
                     WHERE submission_id = {submission}"
                ),
            )
            .await;
        }

        let res = app
            .get_with_token(&format!("{}?per_page=2", routes::SYSTEM_ERRORS), &admin)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["errors"].as_array().unwrap().len(), 2);
        assert_eq!(res.body["pagination"]["total"], 3);
        assert_eq!(res.body["pagination"]["total_pages"], 2);
        let page2 = app
            .get_with_token(
                &format!("{}?per_page=2&page=2", routes::SYSTEM_ERRORS),
                &admin,
            )
            .await;
        let first: Vec<_> = res.body["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["judgement_id"].clone())
            .collect();
        let second = page2.body["errors"].as_array().unwrap();
        assert_eq!(second.len(), 1);
        assert!(
            !first.contains(&second[0]["judgement_id"]),
            "pages do not overlap"
        );

        // The codes count the whole window, whatever code is picked, so the
        // chips keep their figures while one filters.
        let res = app
            .get_with_token(&format!("{}?code=UNKNOWN", routes::SYSTEM_ERRORS), &admin)
            .await;
        assert_eq!(res.body["errors"].as_array().unwrap().len(), 1);
        assert_eq!(res.body["pagination"]["total"], 1);
        assert_eq!(
            res.body["codes"],
            json!([{"code": "CHECKER_FAILED", "count": 2}, {"code": "UNKNOWN", "count": 1}])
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
            "detail": {"steps": [
                {"kind": "navigate", "label": "/problems/1", "secs_ago": 9},
                {"kind": "click", "label": "Submit", "secs_ago": 5},
                {"kind": "request_failed", "label": "POST /problems/:id/submissions", "status": 502, "times": 2, "secs_ago": 4},
            ]},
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
        let steps = &report["detail"]["steps"];
        assert_eq!(steps[0]["kind"], "navigate");
        assert_eq!(steps[1]["label"], "Submit");
        assert_eq!(steps[2]["status"], 502);
        assert_eq!(steps[2]["times"], 2);
        assert_eq!(report["has_screenshot"], false);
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

    /// The bytes of a PNG as far as the server reads them: its signature.
    fn png() -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend((0..200u8).collect::<Vec<_>>());
        png
    }

    fn base64(bytes: &[u8]) -> String {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    fn screenshot_url(id: i64) -> String {
        format!("{}/{id}/screenshot", routes::SYSTEM_CLIENT_ISSUES)
    }

    #[tokio::test]
    async fn a_report_carries_a_screenshot_only_staff_see() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("ops_shot_a", "pass1234", "admin")
            .await;
        let contestant = app
            .create_user_with_role("ops_shot_c", "pass1234", "contestant")
            .await;
        for (summary, screenshot) in [
            ("With a picture", json!(base64(&png()))),
            ("Without one", json!(null)),
        ] {
            let res = app
                .post_with_token(
                    routes::TELEMETRY_ISSUES,
                    &json!({"kind": "report", "summary": summary, "screenshot": screenshot}),
                    &contestant,
                )
                .await;
            assert_eq!(res.status, 204, "{}", res.text);
        }
        let res = app
            .get_with_token(routes::SYSTEM_CLIENT_ISSUES, &admin)
            .await;
        let issues = res.body["issues"].as_array().unwrap();
        let id_of = |summary: &str| {
            let issue = issues.iter().find(|i| i["summary"] == summary).unwrap();
            (
                issue["id"].as_i64().unwrap(),
                issue["has_screenshot"].clone(),
            )
        };
        let (with, has) = id_of("With a picture");
        assert_eq!(has, true);
        let (without, has) = id_of("Without one");
        assert_eq!(has, false);

        let res = app
            .client
            .get(app.url(&screenshot_url(with)))
            .header("Authorization", format!("Bearer {admin}"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 200);
        assert_eq!(res.headers()["content-type"], "image/png");
        assert_eq!(res.headers()["x-content-type-options"], "nosniff");
        assert_eq!(res.bytes().await.unwrap().as_ref(), png().as_slice());

        let res = app.get_with_token(&screenshot_url(without), &admin).await;
        assert_eq!(res.status, 404, "{}", res.text);
        let res = app.get_with_token(&screenshot_url(with), &contestant).await;
        assert_eq!(res.status, 403, "{}", res.text);
    }

    #[tokio::test]
    async fn only_a_report_attaches_a_screenshot_and_only_a_small_image() {
        let app = TestApp::spawn().await;
        let contestant = app
            .create_user_with_role("ops_shot_x", "pass1234", "contestant")
            .await;
        let mut too_big = png();
        too_big.resize(1024 * 1024 + 1, 0);
        for (why, body) in [
            (
                "not base64",
                json!({"kind": "report", "summary": "x", "screenshot": "not base64!"}),
            ),
            (
                "not an image",
                json!({"kind": "report", "summary": "x", "screenshot": base64(b"<svg onload=alert(1)>")}),
            ),
            (
                "over 1 MiB",
                json!({"kind": "report", "summary": "x", "screenshot": base64(&too_big)}),
            ),
            (
                "not a report",
                json!({"kind": "crash", "summary": "x", "screenshot": base64(&png())}),
            ),
        ] {
            let res = app
                .post_with_token(routes::TELEMETRY_ISSUES, &body, &contestant)
                .await;
            assert_eq!(res.status, 400, "{why}: {}", res.text);
        }
    }

    #[tokio::test]
    async fn client_issues_page_on_the_server_and_count_every_kind() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("ops_cp_a", "pass1234", "admin")
            .await;
        for (i, kind) in ["crash", "crash", "report"].iter().enumerate() {
            let user = app
                .create_user_with_role(&format!("ops_cp_{i}"), "pass1234", "contestant")
                .await;
            let res = app
                .post_with_token(
                    routes::TELEMETRY_ISSUES,
                    &json!({"kind": kind, "summary": format!("issue {i}")}),
                    &user,
                )
                .await;
            assert_eq!(res.status, 204, "{}", res.text);
            if *kind == "report" {
                // The reporter also lost the connection: counted once, apart
                // from the two who crashed.
                let res = app
                    .post_with_token(
                        routes::TELEMETRY_ISSUES,
                        &json!({"kind": "connection_lost", "summary": "offline", "detail": {"offline_secs": 30}}),
                        &user,
                    )
                    .await;
                assert_eq!(res.status, 204, "{}", res.text);
            }
        }
        let overview = app.get_with_token(routes::SYSTEM_OVERVIEW, &admin).await;
        assert_eq!(
            overview.body["client_issues"]["users"], 3,
            "every affected user once, reports aside: {}",
            overview.text
        );

        let res = app
            .get_with_token(
                &format!("{}?per_page=2", routes::SYSTEM_CLIENT_ISSUES),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["issues"].as_array().unwrap().len(), 2);
        assert_eq!(res.body["pagination"]["total"], 4);
        let page2 = app
            .get_with_token(
                &format!("{}?per_page=2&page=2", routes::SYSTEM_CLIENT_ISSUES),
                &admin,
            )
            .await;
        assert_eq!(page2.body["issues"].as_array().unwrap().len(), 2);

        let res = app
            .get_with_token(
                &format!("{}?kind=report", routes::SYSTEM_CLIENT_ISSUES),
                &admin,
            )
            .await;
        assert_eq!(res.body["pagination"]["total"], 1);
        assert_eq!(
            res.body["kinds"],
            json!([
                {"kind": "crash", "users": 2, "issues": 2},
                {"kind": "connection_lost", "users": 1, "issues": 1},
                {"kind": "report", "users": 1, "issues": 1},
            ])
        );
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

    async fn count_issues(app: &TestApp, kind: &str) -> i64 {
        app.db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                format!("SELECT COUNT(*)::bigint AS n FROM client_issue WHERE kind = '{kind}'"),
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get::<i64>("", "n")
            .unwrap()
    }

    #[tokio::test]
    async fn issues_older_than_the_retention_are_pruned() {
        let app = TestApp::spawn().await;
        let contestant = app
            .create_user_with_role("ops_ci_pr", "pass1234", "contestant")
            .await;
        for summary in ["old", "new"] {
            let res = app
                .post_with_token(
                    routes::TELEMETRY_ISSUES,
                    &json!({"kind": "crash", "summary": summary}),
                    &contestant,
                )
                .await;
            assert_eq!(res.status, 204, "{}", res.text);
        }
        let days = server::services::client_issues::RETAIN_DAYS + 1;
        exec(
            &app,
            format!(
                "UPDATE client_issue SET first_at = NOW() - interval '{days} days', \
                     last_at = NOW() - interval '{days} days' WHERE summary = 'old'"
            ),
        )
        .await;
        let pruned = server::services::client_issues::prune(&app.db)
            .await
            .unwrap();
        assert_eq!(pruned, 1);
        assert_eq!(count_issues(&app, "crash").await, 1);
    }

    /// A broken page that fills a user's quota with crashes leaves their own
    /// report standing: a report is never dropped in silence.
    #[tokio::test]
    async fn a_report_is_kept_when_crashes_fill_the_quota() {
        let app = TestApp::spawn().await;
        let contestant = app
            .create_user_with_role("ops_ci_r", "pass1234", "contestant")
            .await;
        let quota = server::services::client_issues::USER_QUOTA;
        for n in 0..quota {
            let res = app
                .post_with_token(
                    routes::TELEMETRY_ISSUES,
                    &json!({"kind": "crash", "summary": format!("crash {n}")}),
                    &contestant,
                )
                .await;
            assert_eq!(res.status, 204, "{}", res.text);
        }
        let res = app
            .post_with_token(
                routes::TELEMETRY_ISSUES,
                &json!({"kind": "report", "summary": "The page keeps crashing"}),
                &contestant,
            )
            .await;
        assert_eq!(res.status, 204, "{}", res.text);
        assert_eq!(count_issues(&app, "report").await, 1);
    }

    /// Reports past a few a minute are refused out loud, so the user knows.
    #[tokio::test]
    async fn reports_past_the_rate_are_refused() {
        let app = TestApp::spawn().await;
        let contestant = app
            .create_user_with_role("ops_ci_rr", "pass1234", "contestant")
            .await;
        let rate = server::utils::rate_limit::REPORTS_PER_MINUTE;
        for n in 0..rate {
            let res = app
                .post_with_token(
                    routes::TELEMETRY_ISSUES,
                    &json!({"kind": "report", "summary": format!("report {n}")}),
                    &contestant,
                )
                .await;
            assert_eq!(res.status, 204, "{}", res.text);
        }
        let res = app
            .post_with_token(
                routes::TELEMETRY_ISSUES,
                &json!({"kind": "report", "summary": "one more"}),
                &contestant,
            )
            .await;
        assert_eq!(res.status, 429, "{}", res.text);
        assert_eq!(res.body["code"], "RATE_LIMITED");
    }

    /// Every request counts against a per-user rate, repeats that only fold
    /// included, so no browser loop drives unbounded writes.
    #[tokio::test]
    async fn repeats_past_the_rate_are_refused() {
        let app = TestApp::spawn().await;
        let contestant = app
            .create_user_with_role("ops_ci_rp", "pass1234", "contestant")
            .await;
        let rate = server::utils::rate_limit::CLIENT_ISSUES_PER_MINUTE;
        let body = json!({"kind": "crash", "summary": "same crash"});
        for _ in 0..rate {
            let res = app
                .post_with_token(routes::TELEMETRY_ISSUES, &body, &contestant)
                .await;
            assert_eq!(res.status, 204, "{}", res.text);
        }
        let res = app
            .post_with_token(routes::TELEMETRY_ISSUES, &body, &contestant)
            .await;
        assert_eq!(res.status, 429, "{}", res.text);
    }

    /// The row quota holds when a browser sends its issues all at once.
    #[tokio::test]
    async fn the_quota_holds_under_parallel_reports() {
        let app = TestApp::spawn().await;
        let contestant = app
            .create_user_with_role("ops_ci_par", "pass1234", "contestant")
            .await;
        let quota = server::services::client_issues::USER_QUOTA;
        let sends = (0..quota + 10).map(|n| {
            let app = &app;
            let contestant = &contestant;
            async move {
                app.post_with_token(
                    routes::TELEMETRY_ISSUES,
                    &json!({"kind": "crash", "summary": format!("parallel {n}")}),
                    contestant,
                )
                .await
                .status
            }
        });
        let statuses = futures::future::join_all(sends).await;
        assert!(statuses.iter().all(|s| *s == 204), "{statuses:?}");
        assert_eq!(count_issues(&app, "crash").await, quota);
    }

    /// `system:view` reads the issues but not a user's submissions, which
    /// `submission:view_all` governs; marking one handled is a write.
    #[tokio::test]
    async fn system_view_alone_sees_no_submission_and_handles_nothing() {
        let app = TestApp::spawn().await;
        let viewer = app
            .create_user_with_permissions("ops_ci_sv", "pass1234", &["system:view"])
            .await;
        let admin = app
            .create_user_with_role("ops_ci_sva", "pass1234", "admin")
            .await;
        let contestant = app
            .create_user_with_role("ops_ci_svc", "pass1234", "contestant")
            .await;
        let contestant_id = user_id(&app, &contestant).await;
        let problem = app.insert_public_problem("Seen").await;
        queued_submission(&app, contestant_id, problem).await;
        let res = app
            .post_with_token(
                routes::TELEMETRY_ISSUES,
                &json!({"kind": "report", "summary": "help"}),
                &contestant,
            )
            .await;
        assert_eq!(res.status, 204, "{}", res.text);

        let res = app
            .get_with_token(routes::SYSTEM_CLIENT_ISSUES, &viewer)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(
            res.body["issues"][0]["last_submission"],
            serde_json::Value::Null
        );
        let id = res.body["issues"][0]["id"].as_i64().unwrap();
        let res = app
            .get_with_token(routes::SYSTEM_CLIENT_ISSUES, &admin)
            .await;
        assert_eq!(res.body["issues"][0]["last_submission"]["status"], "Queued");

        let res = app
            .post_with_token(
                &routes::system_client_issue_resolve(id),
                &json!({}),
                &viewer,
            )
            .await;
        assert_eq!(res.status, 403, "{}", res.text);
        let res = app.get_with_token(routes::SYSTEM_ERRORS, &viewer).await;
        assert_eq!(res.status, 403, "{}", res.text);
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
        assert_eq!(overview.body["offline_workers"], 1, "{}", overview.text);
        let fleet = app.get_with_token(routes::SYSTEM_FLEET, &admin).await;
        assert_eq!(fleet.status, 200, "{}", fleet.text);
        let entries = fleet.body["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 1, "{}", fleet.text);
        assert_eq!(entries[0]["id"], "lab-pc-17");
        assert_eq!(entries[0]["state"], "offline");
        assert_eq!(entries[0]["ip_addresses"], json!(["10.0.3.17"]));
        assert_eq!(fleet.body["counts"]["offline"], 1);
        assert_eq!(fleet.body["pagination"]["total"], 1);
        let res = app
            .get_with_token(&format!("{}?q=10.0.3", routes::SYSTEM_FLEET), &admin)
            .await;
        assert_eq!(
            res.body["entries"].as_array().unwrap().len(),
            1,
            "found by address"
        );
        let res = app
            .get_with_token(&format!("{}?q=nothing", routes::SYSTEM_FLEET), &admin)
            .await;
        assert!(res.body["entries"].as_array().unwrap().is_empty());
        assert_eq!(res.body["counts"]["offline"], 1, "counts ignore the search");
        assert!(
            overview.body["alerts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["kind"] == "workers_offline"
                    && a["count"] == 1
                    && a["newest_at"].is_string())
        );

        let forget = "/api/v1/admin/system/workers/lab-pc-17/sighting";
        let res = app.delete_with_token(forget, &admin).await;
        assert_eq!(res.status, 204, "{}", res.text);
        let res = app.delete_with_token(forget, &admin).await;
        assert_eq!(res.status, 404);
        let overview = app.get_with_token(routes::SYSTEM_OVERVIEW, &admin).await;
        assert_eq!(overview.body["offline_workers"], 0);
    }
}

mod queue {
    use super::*;

    fn queue(params: &str) -> String {
        format!("{}?{params}", routes::SYSTEM_QUEUE)
    }

    #[tokio::test]
    async fn staff_see_what_waits_and_why_and_what_is_being_judged_where() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("ops_q_a", "pass1234", "admin")
            .await;
        let contestant = app
            .create_user_with_role("ops_q_c", "pass1234", "contestant")
            .await;
        let contestant_id = user_id(&app, &contestant).await;
        let older = app.insert_public_problem("Older").await;
        let held = app.insert_public_problem("Held back").await;
        let running = app.insert_public_problem("Running").await;
        let first = queued_submission(&app, contestant_id, older).await;
        let second = queued_submission(&app, contestant_id, held).await;
        let third = queued_submission(&app, contestant_id, running).await;
        exec(
            &app,
            format!(
                "UPDATE submission_judgement SET queued_at = NOW() - interval '10 minutes' \
                 WHERE submission_id = {first}"
            ),
        )
        .await;
        exec(
            &app,
            format!(
                "UPDATE submission_judgement SET status = 'Running', owner_server_id = 'srv-x', \
                     leased_at = NOW() - interval '2 minutes', lease_heartbeat_at = NOW() \
                 WHERE submission_id = {third}"
            ),
        )
        .await;
        let res = app
            .post_with_token(
                routes::SYSTEM_HOLDS,
                &json!({"problem_id": held, "reason": "bad data"}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);

        let res = app.get_with_token(routes::SYSTEM_QUEUE, &contestant).await;
        assert_eq!(res.status, 403, "contestants see no one's queue");

        let res = app.get_with_token(routes::SYSTEM_QUEUE, &admin).await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["phase"], "waiting");
        assert_eq!(res.body["waiting"], 2, "{}", res.text);
        assert_eq!(res.body["running"], 1, "{}", res.text);
        let entries = res.body["entries"].as_array().unwrap();
        assert_eq!(
            entries
                .iter()
                .map(|e| e["submission_id"].as_i64().unwrap())
                .collect::<Vec<_>>(),
            vec![i64::from(first), i64::from(second)],
            "the longest waiting first"
        );
        assert_eq!(entries[0]["kind"], "judgement");
        assert_eq!(entries[0]["user"]["username"], "ops_q_c");
        assert_eq!(entries[0]["problem_title"], "Older");
        assert_eq!(entries[0]["held"], false);
        assert_eq!(entries[0]["parked"], false);
        assert!(entries[0]["waiting_secs"].as_f64().unwrap() >= 599.0);
        assert_eq!(entries[0]["running_secs"], serde_json::Value::Null);
        assert_eq!(entries[1]["held"], true, "{}", res.text);

        let res = app.get_with_token(&queue("phase=running"), &admin).await;
        assert_eq!(res.status, 200, "{}", res.text);
        let entries = res.body["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 1, "{}", res.text);
        assert_eq!(entries[0]["submission_id"], third);
        assert_eq!(entries[0]["status"], "Running");
        assert_eq!(entries[0]["owner_server_id"], "srv-x");
        assert!(entries[0]["running_secs"].as_f64().unwrap() >= 119.0);

        let res = app
            .get_with_token(&queue(&format!("q=%23{second}")), &admin)
            .await;
        assert_eq!(res.body["waiting"], 1, "{}", res.text);
        assert_eq!(res.body["entries"][0]["submission_id"], second);
        let res = app.get_with_token(&queue("q=held%20BACK"), &admin).await;
        assert_eq!(res.body["waiting"], 1, "{}", res.text);
        assert_eq!(res.body["running"], 0, "{}", res.text);
        let res = app
            .get_with_token(&queue(&format!("problem_id={held}")), &admin)
            .await;
        assert_eq!(res.body["waiting"], 1, "{}", res.text);
        assert_eq!(res.body["entries"][0]["submission_id"], second);
        let res = app.get_with_token(&queue("q=nobody"), &admin).await;
        assert_eq!(res.body["waiting"], 0);
        assert!(res.body["entries"].as_array().unwrap().is_empty());

        let res = app
            .get_with_token(&queue("per_page=1&page=2"), &admin)
            .await;
        assert_eq!(res.body["entries"][0]["submission_id"], second);
        assert_eq!(res.body["pagination"]["total"], 2);
    }

    #[tokio::test]
    async fn work_no_enabled_plugin_judges_reads_as_parked() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("ops_qp_a", "pass1234", "admin")
            .await;
        let admin_id = user_id(&app, &admin).await;
        let problem = app.insert_public_problem("Parked").await;
        exec(
            &app,
            "INSERT INTO plugin (id, is_enabled, governs) VALUES \
             ('ops-q-parked', false, '{\"visibility\": false, \"contest_types\": [\"ops-q-parked-x\"], \"problem_types\": [], \"checker_formats\": [], \"languages\": [], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \"config_namespaces\": [], \"outside_contest\": []}')"
                .into(),
        )
        .await;
        let id = queued_submission(&app, admin_id, problem).await;
        exec(
            &app,
            format!("UPDATE submission SET contest_type = 'ops-q-parked-x' WHERE id = {id}"),
        )
        .await;

        let res = app.get_with_token(routes::SYSTEM_QUEUE, &admin).await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["entries"][0]["submission_id"], id);
        assert_eq!(res.body["entries"][0]["parked"], true, "{}", res.text);
        assert_eq!(res.body["entries"][0]["held"], false);
    }
}

mod logs {
    use super::*;
    use crate::common::SpawnOptions;

    fn logs(params: &str) -> String {
        format!("{}?{params}", routes::SYSTEM_LOGS)
    }

    #[tokio::test]
    async fn only_administrators_read_logs() {
        let app = TestApp::spawn().await;
        let contestant = app
            .create_user_with_role("ops_l_c", "pass1234", "contestant")
            .await;
        let res = app
            .get_with_token(&logs("role=server&node=x"), &contestant)
            .await;
        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }

    #[tokio::test]
    async fn a_server_reads_its_own_log_and_any_node_that_listens() {
        let (_redis, redis_url) = ::common::test_util::redis().await;
        let app = TestApp::spawn_with_options(SpawnOptions {
            redis_url: Some(redis_url.clone()),
            ..Default::default()
        })
        .await;
        let admin = app
            .create_user_with_role("ops_l_a", "pass1234", "admin")
            .await;
        let ring = ::common::node_logs::ring();
        ring.push(
            ::common::node_logs::LogLevel::Warn,
            "ops-logs-test: box 3 EAGAIN",
        );
        ring.push(::common::node_logs::LogLevel::Info, "ops-logs-test: idle");

        // This server answers for itself.
        let own = app.state.config.server.id.clone();
        let res = app
            .get_with_token(
                &logs(&format!("role=server&node={own}&q=ops-logs-test")),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["answered"], true);
        assert_eq!(
            res.body["lines"].as_array().unwrap().len(),
            2,
            "{}",
            res.text
        );

        // A node nobody runs answers at once that it is not there.
        let res = app
            .get_with_token(&logs("role=worker&node=nobody"), &admin)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["answered"], false);

        // A worker that listens answers through Redis, filtered.
        let client = redis::Client::open(redis_url.as_str()).unwrap();
        let listener = ::common::node_logs::Listener::subscribe(
            &client,
            ::common::liveness::NodeRole::Worker,
            "lab-pc-1",
        )
        .await
        .unwrap();
        let served = tokio::spawn(listener.serve());
        let res = app
            .get_with_token(
                &logs("role=worker&node=lab-pc-1&level=warn&q=ops-logs-test"),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["answered"], true, "{}", res.text);
        let lines = res.body["lines"].as_array().unwrap();
        assert_eq!(lines.len(), 1, "{}", res.text);
        assert_eq!(lines[0]["level"], "warn");
        assert_eq!(lines[0]["text"], "ops-logs-test: box 3 EAGAIN");
        served.abort();
    }
}
