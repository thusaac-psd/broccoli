//! Who has not signed in to a contest: who may ask, and who counts.

use sea_orm::ConnectionTrait;
use serde_json::json;

use crate::common::{TestApp, routes};

fn attendance(contest_id: i32) -> String {
    format!("{}/{contest_id}/attendance", routes::CONTESTS)
}

async fn run(app: &TestApp, sql: &str) {
    app.db.execute_unprepared(sql).await.unwrap();
}

#[tokio::test]
async fn attendance_names_who_has_no_session_in_use_by_seat() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    let contest = app.create_contest(&admin, "C1", true, false).await;
    for name in ["here", "yesterday", "left", "never", "barred"] {
        let token = app.create_authenticated_user(name, "pass1234").await;
        let res = app
            .post_with_token(&routes::contest_register(contest), &json!({}), &token)
            .await;
        assert!(res.status == 200 || res.status == 201, "{}", res.text);
    }
    let user = |name: &str| format!("(SELECT id FROM \"user\" WHERE username = '{name}')");
    run(
        &app,
        &format!(
            "UPDATE contest SET start_time = now(), end_time = now() + interval '5 hours' \
             WHERE id = {contest}; \
             UPDATE refresh_tokens SET created_at = now() - interval '1 day' \
             WHERE user_id = {}; \
             DELETE FROM auth_session WHERE user_id IN ({}, {}, {}); \
             UPDATE contest_user SET disqualified_at = now() WHERE user_id = {}; \
             UPDATE contest_user SET room = 'Lab 1', seat = 'A10' WHERE user_id = {}; \
             UPDATE contest_user SET room = 'Lab 1', seat = 'A9' WHERE user_id = {};",
            user("yesterday"),
            user("left"),
            user("never"),
            user("barred"),
            user("barred"),
            user("yesterday"),
            user("left"),
        ),
    )
    .await;

    let res = app.get_with_token(&attendance(contest), &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["participants"], 4, "{}", res.text);
    assert_eq!(res.body["absent_count"], 3, "{}", res.text);
    let absent: Vec<_> = res.body["absent"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["username"].as_str().unwrap(), p["seat"].as_str()))
        .collect();
    assert_eq!(
        absent,
        [
            ("left", Some("A9")),
            ("yesterday", Some("A10")),
            ("never", None),
        ]
    );
}

#[tokio::test]
async fn only_staff_read_attendance() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    let contest = app.create_contest(&admin, "C1", true, false).await;
    let contestant = app.create_authenticated_user("alice", "pass1234").await;
    let res = app.get_with_token(&attendance(contest), &contestant).await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app.get_with_token(&attendance(999_999), &admin).await;
    assert_eq!(res.status, 404, "{}", res.text);
}
