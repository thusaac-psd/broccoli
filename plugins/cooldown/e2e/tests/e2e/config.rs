use serde_json::json;

use crate::common::E2eTestApp;

#[tokio::test(flavor = "multi_thread")]
async fn set_and_get_problem_scope_config() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("cfg_admin1", "password", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "Config Problem 1").await;

    let config_path = format!("/api/v1/problems/{problem_id}/config/cooldown/cooldown");
    let put_res = app
        .put_with_token(
            &config_path,
            &json!({ "config": { "cooldown_seconds": 30 }, "enabled": true }),
            &admin,
        )
        .await;
    assert_eq!(put_res.status, 200, "PUT config failed: {}", put_res.text);
    assert_eq!(put_res.body["plugin_id"].as_str(), Some("cooldown"));
    assert_eq!(put_res.body["namespace"].as_str(), Some("cooldown"));
    assert_eq!(
        put_res.body["config"]["cooldown_seconds"].as_u64(),
        Some(30)
    );
    assert_eq!(put_res.body["enabled"].as_bool(), Some(true));

    let get_res = app.get_with_token(&config_path, &admin).await;
    assert_eq!(get_res.status, 200, "GET config failed: {}", get_res.text);
    assert_eq!(
        get_res.body["config"]["cooldown_seconds"].as_u64(),
        Some(30)
    );
    assert_eq!(get_res.body["enabled"].as_bool(), Some(true));
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_config_removes_it() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("cfg_admin4", "password", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "Config Problem 4").await;

    let config_path = format!("/api/v1/problems/{problem_id}/config/cooldown/cooldown");

    let put_res = app
        .put_with_token(
            &config_path,
            &json!({ "config": { "cooldown_seconds": 10 }, "enabled": true }),
            &admin,
        )
        .await;
    assert_eq!(put_res.status, 200, "PUT config failed: {}", put_res.text);

    let del_res = app.delete_with_token(&config_path, &admin).await;
    assert_eq!(
        del_res.status, 204,
        "DELETE config failed: {}",
        del_res.text
    );

    let get_res = app.get_with_token(&config_path, &admin).await;
    assert_eq!(
        get_res.status, 404,
        "GET after DELETE should be 404: {}",
        get_res.text
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn config_for_nonexistent_problem_returns_404() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("cfg_admin6", "password", "admin")
        .await;

    let config_path = "/api/v1/problems/99999/config/cooldown/cooldown";
    let res = app.get_with_token(config_path, &admin).await;
    assert_eq!(
        res.status, 404,
        "Should return 404 for nonexistent problem: {}",
        res.text
    );
}
