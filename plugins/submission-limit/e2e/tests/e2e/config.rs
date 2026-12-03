use serde_json::json;

use crate::common::E2eTestApp;

#[tokio::test(flavor = "multi_thread")]
async fn list_config_shows_all_namespaces() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("cfg_admin5", "password", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "Config Problem 5").await;

    let cd_path = format!("/api/v1/problems/{problem_id}/config/cooldown/cooldown");
    app.put_with_token(
        &cd_path,
        &json!({ "config": { "cooldown_seconds": 45 } }),
        &admin,
    )
    .await;
    app.set_enablement(&cd_path, Some(true), &admin).await;

    let sl_path = format!("/api/v1/problems/{problem_id}/config/submission-limit/limits");
    app.put_with_token(
        &sl_path,
        &json!({ "config": { "max_submissions": 10 } }),
        &admin,
    )
    .await;
    app.set_enablement(&sl_path, Some(true), &admin).await;

    let list_path = format!("/api/v1/problems/{problem_id}/config");
    let list_res = app.get_with_token(&list_path, &admin).await;
    assert_eq!(
        list_res.status, 200,
        "List config failed: {}",
        list_res.text
    );

    let configs = list_res
        .body
        .as_array()
        .expect("Response should be an array");
    let plugin_ids: Vec<&str> = configs
        .iter()
        .filter_map(|c| c["plugin_id"].as_str())
        .collect();
    assert!(
        plugin_ids.contains(&"cooldown"),
        "Should list cooldown config, got: {:?}",
        plugin_ids
    );
    assert!(
        plugin_ids.contains(&"submission-limit"),
        "Should list submission-limit config, got: {:?}",
        plugin_ids
    );
}
