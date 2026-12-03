use serde_json::json;

use crate::common::E2eTestApp;

#[tokio::test(flavor = "multi_thread")]
async fn set_and_get_contest_scope_config() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("cfg_admin2", "password", "admin")
        .await;
    let contest_id = app
        .create_typed_contest(&admin, "Config Contest 2", "icpc", true, true)
        .await;

    let config_path = format!("/api/v1/contests/{contest_id}/config/icpc/contest");
    let put_res = app
        .put_with_token(
            &config_path,
            &json!({
                "config": { "penalty_minutes": 25 }
            }),
            &admin,
        )
        .await;
    app.set_enablement(&config_path, Some(true), &admin).await;
    assert_eq!(put_res.status, 200, "PUT config failed: {}", put_res.text);
    assert_eq!(put_res.body["config"]["penalty_minutes"].as_u64(), Some(25));

    let get_res = app.get_with_token(&config_path, &admin).await;
    assert_eq!(get_res.status, 200, "GET config failed: {}", get_res.text);
    assert_eq!(get_res.body["config"]["penalty_minutes"].as_u64(), Some(25));
}

#[tokio::test(flavor = "multi_thread")]
async fn set_and_get_contest_problem_scope_config() {
    let app = E2eTestApp::start(crate::common::stack()).await;

    let admin = app
        .create_user_with_role("cfg_admin3", "password", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "Config Problem 3").await;
    let contest_id = app
        .create_typed_contest(&admin, "Config Contest 3", "icpc", true, true)
        .await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;

    let config_path =
        format!("/api/v1/contests/{contest_id}/problems/{problem_id}/config/cooldown/cooldown");
    let put_res = app
        .put_with_token(
            &config_path,
            &json!({ "config": { "cooldown_seconds": 120 } }),
            &admin,
        )
        .await;
    app.set_enablement(&config_path, Some(true), &admin).await;
    assert_eq!(put_res.status, 200, "PUT config failed: {}", put_res.text);
    assert_eq!(
        put_res.body["config"]["cooldown_seconds"].as_u64(),
        Some(120)
    );

    let get_res = app.get_with_token(&config_path, &admin).await;
    assert_eq!(get_res.status, 200, "GET config failed: {}", get_res.text);
    assert_eq!(
        get_res.body["config"]["cooldown_seconds"].as_u64(),
        Some(120)
    );
}
