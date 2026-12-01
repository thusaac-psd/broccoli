//! The plugin admin API and proxy, as they answer whatever plugins are
//! loaded.

use crate::common::E2eTestApp;

#[tokio::test(flavor = "multi_thread")]
async fn non_admin_cannot_access_plugin_admin() {
    let app = E2eTestApp::spawn_without_plugins().await;

    let user = app.create_authenticated_user("pa_user3", "password").await;

    let res = app.get_with_token("/api/v1/admin/plugins", &user).await;
    assert_eq!(res.status, 403, "Non-admin should get 403: {}", res.text);
    assert_eq!(res.body["code"].as_str().unwrap_or(""), "PERMISSION_DENIED");
}

#[tokio::test(flavor = "multi_thread")]
async fn nonexistent_plugin_proxy_returns_404() {
    let app = E2eTestApp::spawn_without_plugins().await;

    let user = app.create_authenticated_user("pa_user5", "password").await;

    let res = app
        .get_with_token("/api/v1/p/nonexistent-plugin/anything", &user)
        .await;
    assert_eq!(
        res.status, 404,
        "Non-existent plugin proxy should return 404: {}",
        res.text
    );
}
