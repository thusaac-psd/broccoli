use chrono::Utc;
use common::SubmissionStatus;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;

use server::entity::{dead_letter_message, submission, submission_judgement};

use crate::common::{SpawnOptions, TestApp, routes};

async fn create_dlq_entry(
    app: &TestApp,
    submission_id: i32,
    message_type: &str,
    resolved: bool,
) -> i32 {
    let now = Utc::now();
    let model = dead_letter_message::ActiveModel {
        message_id: Set(format!("test-msg-{}-{}", message_type, submission_id)),
        message_type: Set(message_type.to_string()),
        submission_id: Set(Some(submission_id)),
        payload: Set(json!({
            "submission_id": submission_id,
            "job_id": format!("test-job-{}", submission_id),
        })),
        error_code: Set("MAX_RETRIES_EXCEEDED".to_string()),
        error_message: Set("Test error message".to_string()),
        retry_count: Set(3),
        retry_history: Set(json!([
            {"attempt": 1, "error": "Error 1", "timestamp": now.to_rfc3339()},
            {"attempt": 2, "error": "Error 2", "timestamp": now.to_rfc3339()},
            {"attempt": 3, "error": "Error 3", "timestamp": now.to_rfc3339()},
        ])),
        first_failed_at: Set(now),
        created_at: Set(now),
        resolved: Set(resolved),
        resolved_at: Set(if resolved { Some(now) } else { None }),
        ..Default::default()
    };

    let result = model
        .insert(&app.db)
        .await
        .expect("Failed to create DLQ entry");
    result.id
}

async fn insert_submission(
    app: &TestApp,
    user_id: i32,
    problem_id: i32,
    status: SubmissionStatus,
) -> i32 {
    let files = json!([{"filename": "main.cpp", "content": "int main() {}"}]);
    let sub = submission::ActiveModel {
        contest_type: Set("standard".into()),
        problem_id: Set(problem_id),
        user_id: Set(user_id),
        language: Set("cpp".into()),
        files: Set(files),
        status: Set(status),
        error_code: Set(Some("STUCK_JOB".into())),
        error_message: Set(Some("Job stuck".into())),
        created_at: Set(Utc::now()),
        ..Default::default()
    };
    let result = sub.insert(&app.db).await.expect("insert submission");
    result.id
}

mod dlq_listing {
    use super::*;

    #[tokio::test]
    async fn admin_can_list_dlq_messages() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin1", "password123", "admin")
            .await;

        create_dlq_entry(&app, 1, "operation_task", false).await;
        create_dlq_entry(&app, 2, "stuck_submission", false).await;
        create_dlq_entry(&app, 3, "operation_task", true).await;

        let res = app.get_with_token(routes::DLQ, &admin_token).await;
        assert_eq!(res.status, 200);

        let data = res.body["data"].as_array().expect("data should be array");
        assert_eq!(data.len(), 3);
        assert!(res.body["pagination"]["total"].as_u64().unwrap() >= 3);
    }

    #[tokio::test]
    async fn can_filter_by_message_type() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin2", "password123", "admin")
            .await;

        create_dlq_entry(&app, 10, "operation_task", false).await;
        create_dlq_entry(&app, 11, "stuck_submission", false).await;

        let res = app
            .get_with_token(
                &format!("{}?message_type=operation_task", routes::DLQ),
                &admin_token,
            )
            .await;
        assert_eq!(res.status, 200);

        let data = res.body["data"].as_array().expect("data should be array");
        assert_eq!(data.len(), 1);
        assert_eq!(data[0]["message_type"], "operation_task");
    }

    #[tokio::test]
    async fn can_filter_by_resolved_status() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin3", "password123", "admin")
            .await;

        create_dlq_entry(&app, 20, "operation_task", false).await;
        create_dlq_entry(&app, 21, "operation_task", true).await;

        let res = app
            .get_with_token(&format!("{}?resolved=false", routes::DLQ), &admin_token)
            .await;
        assert_eq!(res.status, 200);
        let data = res.body["data"].as_array().unwrap();
        assert_eq!(data.len(), 1);
        assert_eq!(data[0]["resolved"], false);

        let res = app
            .get_with_token(&format!("{}?resolved=true", routes::DLQ), &admin_token)
            .await;
        assert_eq!(res.status, 200);
        let data = res.body["data"].as_array().unwrap();
        assert_eq!(data.len(), 1);
        assert_eq!(data[0]["resolved"], true);
    }

    #[tokio::test]
    async fn returns_pagination_info() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin4", "password123", "admin")
            .await;

        for i in 0..25 {
            create_dlq_entry(&app, 100 + i, "operation_task", false).await;
        }

        let res = app
            .get_with_token(&format!("{}?per_page=10&page=1", routes::DLQ), &admin_token)
            .await;
        assert_eq!(res.status, 200);

        let data = res.body["data"].as_array().unwrap();
        assert_eq!(data.len(), 10);
        assert_eq!(res.body["pagination"]["page"], 1);
        assert_eq!(res.body["pagination"]["per_page"], 10);
        assert!(res.body["pagination"]["total"].as_u64().unwrap() >= 25);
        assert!(res.body["pagination"]["total_pages"].as_u64().unwrap() >= 3);
    }

    /// Letters dead-lettered together share one failure instant: every
    /// page still holds its own rows, newest letter first.
    #[tokio::test]
    async fn letters_failed_at_one_instant_page_without_repeats() {
        use sea_orm::{ColumnTrait, QueryFilter, sea_query::Expr};
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_ties", "password123", "admin")
            .await;
        let mut ids = Vec::new();
        for i in 0..5 {
            ids.push(create_dlq_entry(&app, 300 + i, "operation_task", false).await);
        }
        let instant = Utc::now();
        dead_letter_message::Entity::update_many()
            .col_expr(
                dead_letter_message::Column::LastFailedAt,
                Expr::value(instant),
            )
            .filter(dead_letter_message::Column::Id.is_in(ids.clone()))
            .exec(&app.db)
            .await
            .unwrap();

        let mut listed = Vec::new();
        for page in 1..=3 {
            let res = app
                .get_with_token(
                    &format!("{}?per_page=2&page={page}", routes::DLQ),
                    &admin_token,
                )
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            for row in res.body["data"].as_array().unwrap() {
                listed.push(row["id"].as_i64().unwrap() as i32);
            }
        }
        ids.sort_unstable_by(|a, b| b.cmp(a));
        assert_eq!(listed, ids);
    }

    #[tokio::test]
    async fn unauthenticated_user_cannot_list_dlq() {
        let app = TestApp::spawn().await;

        let res = app.get_without_token(routes::DLQ).await;
        assert_eq!(res.status, 401);
        assert_eq!(res.body["code"], "TOKEN_MISSING");
    }

    #[tokio::test]
    async fn contestant_cannot_list_dlq() {
        let app = TestApp::spawn().await;
        let contestant_token = app
            .create_authenticated_user("contestant1", "password123")
            .await;

        let res = app.get_with_token(routes::DLQ, &contestant_token).await;
        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }

    #[tokio::test]
    async fn rejects_invalid_message_type_parameter() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_dir", "password123", "admin")
            .await;

        let res = app
            .get_with_token(
                &format!("{}?message_type=invalid", routes::DLQ),
                &admin_token,
            )
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
        assert!(
            res.body["message"]
                .as_str()
                .unwrap()
                .contains("Invalid message_type")
        );
    }
}

mod dlq_stats {
    use super::*;

    #[tokio::test]
    async fn admin_can_get_dlq_stats() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin5", "password123", "admin")
            .await;

        create_dlq_entry(&app, 200, "operation_task", false).await;
        create_dlq_entry(&app, 201, "stuck_submission", false).await;
        create_dlq_entry(&app, 202, "operation_task", true).await;
        create_dlq_entry(&app, 203, "operation_task", false).await;

        let res = app.get_with_token(routes::DLQ_STATS, &admin_token).await;
        assert_eq!(res.status, 200);

        assert_eq!(res.body["total_unresolved"], 3);
        assert_eq!(res.body["total_resolved"], 1);

        let by_type = &res.body["unresolved_by_message_type"];
        assert_eq!(by_type["operation_task"], 2);
        assert_eq!(by_type["stuck_submission"], 1);
        assert_eq!(
            res.body["unresolved_by_error_code"],
            json!({"MAX_RETRIES_EXCEEDED": 3})
        );
    }

    #[tokio::test]
    async fn unauthenticated_user_cannot_get_stats() {
        let app = TestApp::spawn().await;

        let res = app.get_without_token(routes::DLQ_STATS).await;
        assert_eq!(res.status, 401);
    }

    #[tokio::test]
    async fn contestant_cannot_get_stats() {
        let app = TestApp::spawn().await;
        let contestant_token = app
            .create_authenticated_user("contestant2", "password123")
            .await;

        let res = app
            .get_with_token(routes::DLQ_STATS, &contestant_token)
            .await;
        assert_eq!(res.status, 403);
    }
}

mod dlq_detail {
    use super::*;

    #[tokio::test]
    async fn admin_can_get_dlq_message_detail() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin6", "password123", "admin")
            .await;

        let dlq_id = create_dlq_entry(&app, 300, "operation_task", false).await;

        let res = app
            .get_with_token(&routes::dlq_message(dlq_id), &admin_token)
            .await;
        assert_eq!(res.status, 200);

        assert_eq!(res.body["id"], dlq_id);
        assert_eq!(res.body["submission_id"], 300);
        assert_eq!(res.body["message_type"], "operation_task");
        assert!(res.body["payload"].is_object());
        assert!(res.body["retry_history"].is_array());
    }

    #[tokio::test]
    async fn returns_404_for_nonexistent_message() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin7", "password123", "admin")
            .await;

        let res = app
            .get_with_token(&routes::dlq_message(99999), &admin_token)
            .await;
        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    #[tokio::test]
    async fn contestant_cannot_get_dlq_detail() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin8", "password123", "admin")
            .await;
        let contestant_token = app
            .create_authenticated_user("contestant3", "password123")
            .await;

        let dlq_id = create_dlq_entry(&app, 301, "operation_task", false).await;

        let res = app
            .get_with_token(&routes::dlq_message(dlq_id), &admin_token)
            .await;
        assert_eq!(res.status, 200);

        let res = app
            .get_with_token(&routes::dlq_message(dlq_id), &contestant_token)
            .await;
        assert_eq!(res.status, 403);
    }
}

mod dlq_resolve {
    use super::*;

    #[tokio::test]
    async fn admin_can_resolve_dlq_message() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin9", "password123", "admin")
            .await;

        let dlq_id = create_dlq_entry(&app, 400, "operation_task", false).await;

        let res = app
            .delete_with_token(&routes::dlq_message(dlq_id), &admin_token)
            .await;
        assert_eq!(res.status, 204);

        let msg = dead_letter_message::Entity::find_by_id(dlq_id)
            .one(&app.db)
            .await
            .expect("DB query failed")
            .expect("Message should exist");
        assert!(msg.resolved);
        assert!(msg.resolved_at.is_some());
    }

    #[tokio::test]
    async fn resolving_already_resolved_message_is_idempotent() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin10", "password123", "admin")
            .await;

        let dlq_id = create_dlq_entry(&app, 401, "operation_task", true).await;

        let res = app
            .delete_with_token(&routes::dlq_message(dlq_id), &admin_token)
            .await;
        assert_eq!(res.status, 204);
    }

    #[tokio::test]
    async fn returns_404_for_nonexistent_message() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin11", "password123", "admin")
            .await;

        let res = app
            .delete_with_token(&routes::dlq_message(99998), &admin_token)
            .await;
        assert_eq!(res.status, 404);
    }

    #[tokio::test]
    async fn contestant_cannot_resolve_dlq_message() {
        let app = TestApp::spawn().await;
        let contestant_token = app
            .create_authenticated_user("contestant4", "password123")
            .await;

        let dlq_id = create_dlq_entry(&app, 402, "operation_task", false).await;

        let res = app
            .delete_with_token(&routes::dlq_message(dlq_id), &contestant_token)
            .await;
        assert_eq!(res.status, 403);
    }
}

mod dlq_retry {
    use super::*;

    #[tokio::test]
    async fn admin_can_retry_stuck_submission() {
        let app = TestApp::spawn_with_options(SpawnOptions {
            disable_claim_fiber: true,
            ..Default::default()
        })
        .await;
        let admin_token = app
            .create_user_with_role("admin_retry1", "password123", "admin")
            .await;

        let problem_id = app.create_problem(&admin_token, "Retry Test Problem").await;

        let sub_id = insert_submission(&app, 1, problem_id, SubmissionStatus::SystemError).await;
        // Its system-error retries are spent, so the SystemError stands.
        submission::ActiveModel {
            contest_type: Set("standard".into()),
            id: Set(sub_id),
            system_error_retries: Set(6),
            ..Default::default()
        }
        .update(&app.db)
        .await
        .expect("spend retry budget");

        let dlq_id = create_dlq_entry(&app, sub_id, "stuck_submission", false).await;

        let res = app
            .post_with_token(&routes::dlq_retry(dlq_id), &json!({}), &admin_token)
            .await;
        assert_eq!(res.status, 200);

        let sub = submission::Entity::find_by_id(sub_id)
            .one(&app.db)
            .await
            .expect("DB query failed")
            .expect("Submission should exist");
        assert_eq!(sub.status, SubmissionStatus::Queued);
        assert!(sub.error_code.is_none());
        assert!(sub.error_message.is_none());
        assert_eq!(
            sub.system_error_retries, 0,
            "a DLQ retry starts a new judging attempt with a fresh retry budget"
        );
        let judgement = app.current_judgement(sub_id).await;
        assert_eq!(judgement.status, SubmissionStatus::Queued);
        assert_eq!(judgement.dispatch_retries, 0);

        let msg = dead_letter_message::Entity::find_by_id(dlq_id)
            .one(&app.db)
            .await
            .expect("DB query failed")
            .expect("DLQ message should exist");
        assert!(
            !msg.resolved,
            "the message stays open until the rejudge ends with a verdict that stands"
        );
        assert_eq!(msg.retry_count, 4, "the retry is recorded in its history");
    }

    /// Retrying a dead hook event gives it a fresh run: its attempts start
    /// over and it is due at once. Retrying it again, while it is no longer
    /// dead, is refused.
    /// Retrying the letter of a failed rejudge rejudges its submission, which
    /// keeps its earlier result meanwhile, and settles every such letter of
    /// the submission: the new rejudge reports its own failure.
    #[tokio::test]
    async fn retrying_a_failed_rejudge_opens_a_new_one_and_resolves_its_letters() {
        let app = TestApp::spawn_with_options(SpawnOptions {
            disable_claim_fiber: true,
            ..Default::default()
        })
        .await;
        let admin = app
            .create_user_with_role("admin_retry_rj", "password123", "admin")
            .await;
        let problem_id = app.create_problem(&admin, "Failed rejudge").await;
        let sub_id = insert_submission(&app, 1, problem_id, SubmissionStatus::Judged).await;
        let mut letters = Vec::new();
        for judgement_id in [1, 2] {
            let id = create_dlq_entry(
                &app,
                sub_id + judgement_id,
                "stuck_submission_judgement",
                false,
            )
            .await;
            dead_letter_message::ActiveModel {
                id: Set(id),
                submission_id: Set(Some(sub_id)),
                error_code: Set("REJUDGE_FAILED".into()),
                ..Default::default()
            }
            .update(&app.db)
            .await
            .unwrap();
            letters.push(id);
        }
        let deferred = create_dlq_entry(&app, sub_id, "stuck_submission_judgement", false).await;

        let res = app
            .post_with_token(&routes::dlq_retry(letters[0]), &json!({}), &admin)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let judgements = submission_judgement::Entity::find()
            .filter(submission_judgement::Column::SubmissionId.eq(sub_id))
            .filter(submission_judgement::Column::Status.eq(SubmissionStatus::Queued))
            .all(&app.db)
            .await
            .unwrap();
        assert_eq!(judgements.len(), 1, "one new rejudge");
        for id in letters {
            let letter = dead_letter_message::Entity::find_by_id(id)
                .one(&app.db)
                .await
                .unwrap()
                .unwrap();
            assert!(letter.resolved);
        }

        let res = app
            .post_with_token(&routes::dlq_retry(deferred), &json!({}), &admin)
            .await;
        assert_eq!(res.status, 400, "{}", res.text);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn admin_can_retry_a_dead_hook_event() {
        use sea_orm::ConnectionTrait;
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_retry_hook", "password123", "admin")
            .await;
        app.db
            .execute_unprepared(
                "INSERT INTO hook_event (event_id, topic, payload, attempts, dead_at, last_error) \
                 VALUES ('after_judging:9:1', 'after_judging', '{}', 12, NOW(), 'down'); \
                 INSERT INTO hook_event_delivery (event_id, plugin_id, delivered_at) \
                 VALUES ('after_judging:9:1', 'delivered-plugin', NOW())",
            )
            .await
            .unwrap();
        let now = Utc::now();
        let dlq_id = dead_letter_message::ActiveModel {
            message_id: Set("hook_event:after_judging:9:1".into()),
            message_type: Set("hook_event".into()),
            submission_id: Set(None),
            payload: Set(json!({"event_id": "after_judging:9:1"})),
            error_code: Set("MAX_RETRIES_EXCEEDED".into()),
            error_message: Set("not yet delivered to down".into()),
            retry_count: Set(0),
            retry_history: Set(json!([])),
            first_failed_at: Set(now),
            created_at: Set(now),
            resolved: Set(false),
            ..Default::default()
        }
        .insert(&app.db)
        .await
        .unwrap()
        .id;

        let res = app
            .post_with_token(&routes::dlq_retry(dlq_id), &json!({}), &admin_token)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let row = app
            .db
            .query_one_raw(sea_orm::Statement::from_string(
                sea_orm::DbBackend::Postgres,
                "SELECT attempts, dead_at IS NULL AS alive, next_attempt_at <= NOW() AS due, \
                        (SELECT COUNT(*) FROM hook_event_delivery \
                          WHERE delivered_at IS NOT NULL)::bigint AS delivered \
                   FROM hook_event",
            ))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.try_get::<i32>("", "attempts").unwrap(), 0);
        assert!(row.try_get::<bool>("", "alive").unwrap());
        assert!(row.try_get::<bool>("", "due").unwrap());
        assert_eq!(
            row.try_get::<i64>("", "delivered").unwrap(),
            1,
            "a delivered plugin stays delivered"
        );
        let msg = dead_letter_message::Entity::find_by_id(dlq_id)
            .one(&app.db)
            .await
            .unwrap()
            .unwrap();
        assert!(!msg.resolved, "open until the event completes");
        assert_eq!(msg.retry_count, 1);

        let again = app
            .post_with_token(&routes::dlq_retry(dlq_id), &json!({}), &admin_token)
            .await;
        assert_eq!(again.status, 409, "{}", again.text);
    }

    #[tokio::test]
    async fn cannot_retry_already_resolved_message() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin12", "password123", "admin")
            .await;

        let dlq_id = create_dlq_entry(&app, 500, "stuck_submission", true).await;

        let res = app
            .post_with_token(&routes::dlq_retry(dlq_id), &json!({}), &admin_token)
            .await;
        assert_eq!(res.status, 409);
        assert_eq!(res.body["code"], "CONFLICT");
    }

    #[tokio::test]
    async fn cannot_retry_operation_task_messages() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin13", "password123", "admin")
            .await;

        let dlq_id = create_dlq_entry(&app, 501, "operation_task", false).await;

        let res = app
            .post_with_token(&routes::dlq_retry(dlq_id), &json!({}), &admin_token)
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
        assert!(
            res.body["message"]
                .as_str()
                .unwrap()
                .contains("stuck_submission")
        );
    }

    #[tokio::test]
    async fn cannot_retry_submission_in_judged_state() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_retry2", "password123", "admin")
            .await;

        let problem_id = app
            .create_problem(&admin_token, "Retry State Problem")
            .await;

        let sub_id = insert_submission(&app, 1, problem_id, SubmissionStatus::Judged).await;
        let dlq_id = create_dlq_entry(&app, sub_id, "stuck_submission", false).await;

        let res = app
            .post_with_token(&routes::dlq_retry(dlq_id), &json!({}), &admin_token)
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
        assert!(
            res.body["message"]
                .as_str()
                .unwrap()
                .contains("cannot be retried")
        );
    }

    #[tokio::test]
    async fn returns_404_for_nonexistent_message() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin14", "password123", "admin")
            .await;

        let res = app
            .post_with_token(&routes::dlq_retry(99997), &json!({}), &admin_token)
            .await;
        assert_eq!(res.status, 404);
    }

    #[tokio::test]
    async fn contestant_cannot_retry_dlq_message() {
        let app = TestApp::spawn().await;
        let contestant_token = app
            .create_authenticated_user("contestant5", "password123")
            .await;

        let dlq_id = create_dlq_entry(&app, 502, "stuck_submission", false).await;

        let res = app
            .post_with_token(&routes::dlq_retry(dlq_id), &json!({}), &contestant_token)
            .await;
        assert_eq!(res.status, 403);
    }

    #[tokio::test]
    async fn retry_returns_404_when_submission_not_found() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin15", "password123", "admin")
            .await;

        let dlq_id = create_dlq_entry(&app, 99999, "stuck_submission", false).await;

        let res = app
            .post_with_token(&routes::dlq_retry(dlq_id), &json!({}), &admin_token)
            .await;
        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }
}

mod bulk_retry_dlq {
    use super::*;

    #[tokio::test]
    async fn admin_can_bulk_retry_stuck_submissions() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_br1", "password123", "admin")
            .await;

        let problem_id = app.create_problem(&admin_token, "Bulk Retry Problem").await;

        let sub1 = insert_submission(&app, 1, problem_id, SubmissionStatus::SystemError).await;
        let sub2 = insert_submission(&app, 1, problem_id, SubmissionStatus::SystemError).await;

        let dlq1 = create_dlq_entry(&app, sub1, "stuck_submission", false).await;
        let dlq2 = create_dlq_entry(&app, sub2, "stuck_submission", false).await;

        let res = app
            .post_with_token(
                routes::DLQ_BULK_RETRY,
                &json!({"message_ids": [dlq1, dlq2]}),
                &admin_token,
            )
            .await;

        assert_eq!(res.status, 200);
        assert_eq!(res.body["retried"], 2);
        assert_eq!(res.body["skipped"], 0);

        // The claim fiber may already be dispatching the rejudge, so the
        // stable observables are the cleared error code and the retry
        // recorded on each still-open message.
        let s1 = submission::Entity::find_by_id(sub1)
            .one(&app.db)
            .await
            .unwrap()
            .unwrap();
        assert_ne!(s1.error_code.as_deref(), Some("STUCK_JOB"));

        let s2 = submission::Entity::find_by_id(sub2)
            .one(&app.db)
            .await
            .unwrap()
            .unwrap();
        assert_ne!(s2.error_code.as_deref(), Some("STUCK_JOB"));

        let m1 = dead_letter_message::Entity::find_by_id(dlq1)
            .one(&app.db)
            .await
            .unwrap()
            .unwrap();
        assert!(!m1.resolved);
        assert_eq!(m1.retry_count, 4);
        let m2 = dead_letter_message::Entity::find_by_id(dlq2)
            .one(&app.db)
            .await
            .unwrap()
            .unwrap();
        assert!(!m2.resolved);
        assert_eq!(m2.retry_count, 4);
    }

    /// A message the bulk retry refuses is named with the code and message
    /// retrying it alone answers.
    #[tokio::test]
    async fn a_refused_message_carries_a_code_and_a_message() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_br_err", "password123", "admin")
            .await;
        let gone = create_dlq_entry(&app, 4242, "stuck_submission", false).await;

        let res = app
            .post_with_token(
                routes::DLQ_BULK_RETRY,
                &json!({"message_ids": [gone]}),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(
            res.body["errors"],
            json!([{"id": gone, "code": "NOT_FOUND", "message": "Submission 4242 not found"}])
        );
    }

    #[tokio::test]
    async fn bulk_retry_skips_operation_task_messages() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_br1b", "password123", "admin")
            .await;

        let dlq1 = create_dlq_entry(&app, 600, "operation_task", false).await;
        let dlq2 = create_dlq_entry(&app, 601, "operation_task", false).await;

        let res = app
            .post_with_token(
                routes::DLQ_BULK_RETRY,
                &json!({"message_ids": [dlq1, dlq2]}),
                &admin_token,
            )
            .await;

        assert_eq!(res.status, 200);
        assert_eq!(res.body["retried"], 0);
        assert_eq!(res.body["skipped"], 2);
    }

    #[tokio::test]
    async fn returns_validation_error_for_empty_ids() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_br2", "password123", "admin")
            .await;

        let res = app
            .post_with_token(
                routes::DLQ_BULK_RETRY,
                &json!({"message_ids": []}),
                &admin_token,
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn returns_validation_error_for_duplicate_ids() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_br3", "password123", "admin")
            .await;

        let res = app
            .post_with_token(
                routes::DLQ_BULK_RETRY,
                &json!({"message_ids": [1, 1]}),
                &admin_token,
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn returns_validation_error_when_both_modes_provided() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_br4", "password123", "admin")
            .await;

        let res = app
            .post_with_token(
                routes::DLQ_BULK_RETRY,
                &json!({"message_ids": [1], "filter": {"message_type": "stuck_submission"}}),
                &admin_token,
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn returns_validation_error_when_neither_mode_provided() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_br5", "password123", "admin")
            .await;

        let res = app
            .post_with_token(routes::DLQ_BULK_RETRY, &json!({}), &admin_token)
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn contestant_cannot_bulk_retry() {
        let app = TestApp::spawn().await;
        let contestant_token = app
            .create_authenticated_user("contestant_br6", "password123")
            .await;

        let res = app
            .post_with_token(
                routes::DLQ_BULK_RETRY,
                &json!({"message_ids": [1]}),
                &contestant_token,
            )
            .await;

        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }

    #[tokio::test]
    async fn filter_mode_retries_matching_stuck_submissions() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_br7", "password123", "admin")
            .await;

        let problem_id = app
            .create_problem(&admin_token, "Filter Retry Problem")
            .await;

        let sub1 = insert_submission(&app, 1, problem_id, SubmissionStatus::SystemError).await;
        create_dlq_entry(&app, sub1, "stuck_submission", false).await;

        create_dlq_entry(&app, 9999, "operation_task", false).await;

        let res = app
            .post_with_token(
                routes::DLQ_BULK_RETRY,
                &json!({"filter": {"message_type": "stuck_submission"}}),
                &admin_token,
            )
            .await;

        assert_eq!(res.status, 200);
        assert!(res.body["retried"].as_u64().unwrap() >= 1);
    }
}

mod bulk_delete_dlq {
    use super::*;

    #[tokio::test]
    async fn admin_can_bulk_delete_dlq_messages() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_bd1", "password123", "admin")
            .await;

        let dlq1 = create_dlq_entry(&app, 700, "operation_task", false).await;
        let dlq2 = create_dlq_entry(&app, 701, "stuck_submission", false).await;
        let dlq3 = create_dlq_entry(&app, 702, "operation_task", false).await;

        let res = app
            .delete_with_body_and_token(
                routes::DLQ_BULK,
                &json!({"message_ids": [dlq1, dlq2]}),
                &admin_token,
            )
            .await;

        assert_eq!(res.status, 200);
        assert_eq!(res.body["deleted"], 2);

        let msg1 = dead_letter_message::Entity::find_by_id(dlq1)
            .one(&app.db)
            .await
            .expect("DB query failed")
            .expect("msg1 should exist");
        assert!(msg1.resolved);

        let msg2 = dead_letter_message::Entity::find_by_id(dlq2)
            .one(&app.db)
            .await
            .expect("DB query failed")
            .expect("msg2 should exist");
        assert!(msg2.resolved);

        let msg3 = dead_letter_message::Entity::find_by_id(dlq3)
            .one(&app.db)
            .await
            .expect("DB query failed")
            .expect("msg3 should exist");
        assert!(!msg3.resolved);
    }

    #[tokio::test]
    async fn skips_already_resolved_messages() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_bd2", "password123", "admin")
            .await;

        let resolved_id = create_dlq_entry(&app, 710, "operation_task", true).await;
        let unresolved_id = create_dlq_entry(&app, 711, "operation_task", false).await;

        let res = app
            .delete_with_body_and_token(
                routes::DLQ_BULK,
                &json!({"message_ids": [resolved_id, unresolved_id]}),
                &admin_token,
            )
            .await;

        assert_eq!(res.status, 200);
        assert_eq!(res.body["deleted"], 1);
    }

    #[tokio::test]
    async fn returns_validation_error_for_empty_ids() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_bd3", "password123", "admin")
            .await;

        let res = app
            .delete_with_body_and_token(routes::DLQ_BULK, &json!({"message_ids": []}), &admin_token)
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn returns_validation_error_for_duplicate_ids() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_bd4", "password123", "admin")
            .await;

        let res = app
            .delete_with_body_and_token(
                routes::DLQ_BULK,
                &json!({"message_ids": [1, 1]}),
                &admin_token,
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn returns_zero_for_nonexistent_ids() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_bd5", "password123", "admin")
            .await;

        let res = app
            .delete_with_body_and_token(
                routes::DLQ_BULK,
                &json!({"message_ids": [99998, 99999]}),
                &admin_token,
            )
            .await;

        assert_eq!(res.status, 200);
        assert_eq!(res.body["deleted"], 0);
    }

    #[tokio::test]
    async fn contestant_cannot_bulk_delete() {
        let app = TestApp::spawn().await;
        let contestant_token = app
            .create_authenticated_user("contestant_bd6", "password123")
            .await;

        let res = app
            .delete_with_body_and_token(
                routes::DLQ_BULK,
                &json!({"message_ids": [1]}),
                &contestant_token,
            )
            .await;

        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }
}

/// One filter selects what the list shows and what a bulk action acts on, so
/// "everything matching" acts on exactly the messages the operator sees.
mod dlq_filters {
    use super::*;
    use sea_orm::{ConnectionTrait, DbBackend, Statement};

    async fn exec(app: &TestApp, sql: String) {
        app.db
            .execute_raw(Statement::from_string(DbBackend::Postgres, sql))
            .await
            .unwrap();
    }

    fn listed_ids(body: &serde_json::Value) -> Vec<i64> {
        let mut ids: Vec<i64> = body["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_i64().unwrap())
            .collect();
        ids.sort_unstable();
        ids
    }

    struct Fixture {
        admin: String,
        contest_id: i32,
        problem_id: i32,
        /// A stuck submission of the contest's problem in the contest.
        in_contest: i32,
        /// A stuck submission of the same problem outside the contest.
        practice: i32,
        /// Another problem's stuck submission, failing with another code.
        other_problem: i32,
        /// A message with no submission.
        operation: i32,
    }

    async fn fixture(app: &TestApp) -> Fixture {
        let admin = app
            .create_user_with_role("admin_filters", "password123", "admin")
            .await;
        let problem_id = app.create_problem(&admin, "Filtered").await;
        let other = app.create_problem(&admin, "Other").await;
        let contest_id = app.create_contest(&admin, "Round", true, false).await;

        let sub_contest =
            insert_submission(app, 1, problem_id, SubmissionStatus::SystemError).await;
        exec(
            app,
            format!("UPDATE submission SET contest_id = {contest_id} WHERE id = {sub_contest}"),
        )
        .await;
        let sub_practice =
            insert_submission(app, 1, problem_id, SubmissionStatus::SystemError).await;
        let sub_other = insert_submission(app, 1, other, SubmissionStatus::SystemError).await;

        let in_contest = create_dlq_entry(app, sub_contest, "stuck_submission", false).await;
        let practice = create_dlq_entry(app, sub_practice, "stuck_submission", false).await;
        let other_problem = create_dlq_entry(app, sub_other, "stuck_submission", false).await;
        let operation = create_dlq_entry(app, 8800, "operation_task", false).await;
        exec(
            app,
            format!(
                "UPDATE dead_letter_message SET error_code = 'PLUGIN_TRAP', \
                 last_failed_at = '2026-01-02T00:00:00Z' WHERE id = {other_problem}"
            ),
        )
        .await;
        exec(
            app,
            format!(
                "UPDATE dead_letter_message SET last_failed_at = '2026-01-01T00:00:00Z' \
                 WHERE id <> {other_problem}"
            ),
        )
        .await;
        Fixture {
            admin,
            contest_id,
            problem_id,
            in_contest,
            practice,
            other_problem,
            operation,
        }
    }

    async fn list(app: &TestApp, fx: &Fixture, query: &str) -> Vec<i64> {
        let res = app
            .get_with_token(&format!("{}?{query}", routes::DLQ), &fx.admin)
            .await;
        assert_eq!(res.status, 200, "{query}: {}", res.text);
        listed_ids(&res.body)
    }

    #[tokio::test]
    async fn the_list_filters_by_error_code_contest_problem_and_time() {
        let app = TestApp::spawn().await;
        let fx = fixture(&app).await;
        let ids = |v: &[i32]| {
            let mut v: Vec<i64> = v.iter().map(|&i| i64::from(i)).collect();
            v.sort_unstable();
            v
        };

        assert_eq!(
            list(&app, &fx, "error_code=PLUGIN_TRAP").await,
            ids(&[fx.other_problem])
        );
        assert_eq!(
            list(&app, &fx, &format!("contest_id={}", fx.contest_id)).await,
            ids(&[fx.in_contest])
        );
        assert_eq!(
            list(&app, &fx, &format!("problem_id={}", fx.problem_id)).await,
            ids(&[fx.in_contest, fx.practice])
        );
        assert_eq!(
            list(&app, &fx, "failed_since=2026-01-01T12:00:00Z").await,
            ids(&[fx.other_problem])
        );
        assert_eq!(
            list(&app, &fx, "failed_until=2026-01-01T12:00:00Z").await,
            ids(&[fx.in_contest, fx.practice, fx.operation])
        );
        assert_eq!(
            list(
                &app,
                &fx,
                &format!("message_type=stuck_submission&problem_id={}", fx.problem_id)
            )
            .await,
            ids(&[fx.in_contest, fx.practice])
        );
    }

    #[tokio::test]
    async fn resolving_by_filter_resolves_exactly_the_matching_open_messages() {
        let app = TestApp::spawn().await;
        let fx = fixture(&app).await;

        let res = app
            .delete_with_body_and_token(
                routes::DLQ_BULK,
                &json!({"filter": {"problem_id": fx.problem_id}}),
                &fx.admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["deleted"], 2, "{}", res.text);

        let open = list(&app, &fx, "resolved=false").await;
        assert_eq!(open, {
            let mut v = vec![i64::from(fx.other_problem), i64::from(fx.operation)];
            v.sort_unstable();
            v
        });
    }

    #[tokio::test]
    async fn retrying_by_filter_retries_only_the_matching_messages() {
        let app = TestApp::spawn().await;
        let fx = fixture(&app).await;

        let res = app
            .post_with_token(
                routes::DLQ_BULK_RETRY,
                &json!({"filter": {"contest_id": fx.contest_id}}),
                &fx.admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["retried"], 1, "{}", res.text);
        assert_eq!(res.body["skipped"], 0, "{}", res.text);
    }

    #[tokio::test]
    async fn a_bulk_action_takes_ids_or_a_filter_and_never_none_or_both() {
        let app = TestApp::spawn().await;
        let fx = fixture(&app).await;
        for body in [
            json!({}),
            json!({"filter": {}}),
            json!({"message_ids": [fx.practice], "filter": {"problem_id": fx.problem_id}}),
        ] {
            let res = app
                .delete_with_body_and_token(routes::DLQ_BULK, &body, &fx.admin)
                .await;
            assert_eq!(res.status, 400, "{body}: {}", res.text);
            assert_eq!(res.body["code"], "VALIDATION_ERROR", "{body}");
        }
    }
}
