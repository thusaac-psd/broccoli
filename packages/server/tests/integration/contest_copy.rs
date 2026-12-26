//! A copied contest: what comes along, what stays behind, and who may copy.

use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use crate::common::{TestApp, routes};

fn copy(contest_id: i32) -> String {
    format!("{}/{contest_id}/copy", routes::CONTESTS)
}

fn request() -> Value {
    json!({ "title": "Round 2", "start_time": "2030-02-01T09:00:00Z" })
}

async fn timed(app: &TestApp, contest_id: i32) {
    app.db
        .execute_unprepared(&format!(
            "UPDATE contest SET activate_time = '2030-01-01T08:00:00Z', \
             start_time = '2030-01-01T09:00:00Z', end_time = '2030-01-01T14:00:00Z', \
             deactivate_time = NULL, show_compile_output = false WHERE id = {contest_id}"
        ))
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_has_the_settings_and_problems_but_no_people_or_secrets() {
    let app = TestApp::spawn_with_plugins().await;
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    let contest = app.create_contest(&admin, "Round 1", true, false).await;
    let kept = app.insert_public_problem("Kept").await;
    let deleted = app.insert_public_problem("Deleted").await;
    for (problem, label) in [(kept, "K"), (deleted, "D")] {
        let res = app
            .post_with_token(
                &routes::contest_problems(contest),
                &json!({ "problem_id": problem, "label": label }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
    }
    let contestant = app.create_authenticated_user("team1", "pass1234").await;
    let res = app
        .post_with_token(&routes::contest_register(contest), &json!({}), &contestant)
        .await;
    assert!(res.status == 200 || res.status == 201, "{}", res.text);

    timed(&app, contest).await;
    let res = app
        .patch_with_token(
            &routes::contest(contest),
            &json!({ "public_results": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    let config = |id| routes::contest_config_ns(id, "server-plugin", "bundled");
    let res = app
        .put_with_token(
            &config(contest),
            &json!({ "config": { "freeze": 60, "token": "hush" } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let switch = |id| routes::contest_problem_enablement(id, kept, "server-plugin");
    let res = app
        .put_with_token(&switch(contest), &json!({ "enabled": false }), &admin)
        .await;
    assert!(res.status < 300, "{}", res.text);
    // Settings of a plugin that is gone: nothing says which are secret.
    app.db
        .execute_unprepared(&format!(
            "INSERT INTO plugin_config (scope, ref_id, namespace, config, position, updated_at) \
             VALUES ('contest', '{contest}', 'gone:keys', '{{\"key\": \"hush\"}}', 0, now()); \
             UPDATE problem SET deleted_at = now() WHERE id = {deleted}"
        ))
        .await
        .unwrap();

    let res = app
        .post_with_token(&copy(contest), &request(), &admin)
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    assert_eq!(res.body["secrets_unset"], json!(["server-plugin"]));
    assert_eq!(res.body["settings_left_out"], json!(["gone"]));
    let made = &res.body["contest"];
    let id = made["id"].as_i64().unwrap() as i32;
    assert_ne!(id, contest);
    assert_eq!(made["title"], "Round 2");
    assert_eq!(made["is_public"], false, "the original is public");
    assert_eq!(made["public_results"], false, "so are its results");
    assert_eq!(made["show_compile_output"], false);
    assert_eq!(made["activate_time"], "2030-02-01T08:00:00Z");
    assert_eq!(made["end_time"], "2030-02-01T14:00:00Z");
    assert_eq!(made["deactivate_time"], Value::Null);

    let problems = app
        .get_with_token(&routes::contest_problems(id), &admin)
        .await;
    let listed: Vec<_> = problems
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["problem_id"].clone(), p["label"].clone()))
        .collect();
    assert_eq!(listed, [(json!(kept), json!("K"))]);

    let read = app.get_with_token(&config(id), &admin).await;
    assert_eq!(read.body["config"]["freeze"], 60, "{}", read.text);
    assert!(read.body["config"]["token"].is_null(), "{}", read.text);
    let stored = app
        .db
        .query_all_raw(sea_orm::Statement::from_string(
            sea_orm::DatabaseBackend::Postgres,
            format!(
                "SELECT config::text AS stored FROM plugin_config \
                 WHERE scope = 'contest' AND ref_id = '{id}'"
            ),
        ))
        .await
        .unwrap();
    assert_eq!(stored.len(), 1);
    let stored: String = stored[0].try_get("", "stored").unwrap();
    assert!(!stored.contains("hush"), "{stored}");

    let counted = app
        .db
        .query_one_raw(sea_orm::Statement::from_string(
            sea_orm::DatabaseBackend::Postgres,
            format!(
                "SELECT (SELECT count(*) FROM contest_user WHERE contest_id = {id}) AS people, \
                 (SELECT count(*) FROM plugin_enablement WHERE scope = 'contest_problem' \
                  AND ref_id = '{id}:{kept}' AND plugin_id = 'server-plugin' AND NOT enabled) \
                 AS switches"
            ),
        ))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(counted.try_get::<i64>("", "people").unwrap(), 0);
    assert_eq!(counted.try_get::<i64>("", "switches").unwrap(), 1);
}

#[tokio::test]
async fn copying_takes_an_organizer_a_title_and_a_contest() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    let contest = app.create_contest(&admin, "Round 1", true, false).await;
    let contestant = app.create_authenticated_user("team1", "pass1234").await;

    let res = app
        .post_with_token(&copy(contest), &request(), &contestant)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app
        .post_with_token(
            &copy(contest),
            &json!({ "title": " ", "start_time": "2030-02-01T09:00:00Z" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    let res = app
        .post_with_token(&copy(contest + 1000), &request(), &admin)
        .await;
    assert_eq!(res.status, 404, "{}", res.text);
}
