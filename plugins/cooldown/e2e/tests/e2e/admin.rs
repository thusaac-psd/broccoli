use crate::common::E2eTestApp;

/// Disabling a plugin stops what it does, not how the UI names it: its name
/// and description stay translated in every served language, while the rest
/// of its pack goes until it is enabled again.
#[tokio::test(flavor = "multi_thread")]
async fn a_disabled_plugin_keeps_its_name_and_description_in_every_language() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("i18n_disable_admin", "password", "admin")
        .await;
    let zh = || async {
        let res = app
            .get_with_token("/api/v1/i18n/translations/zh-CN", &admin)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        res.body
    };
    let enabled = zh().await;
    assert_eq!(enabled["plugin.cooldown.name"], "提交冷却");
    assert_eq!(enabled["cooldown.ready"], "就绪");

    let res = app
        .post_with_token(
            "/api/v1/admin/plugins/cooldown/disable",
            &serde_json::json!({}),
            &admin,
        )
        .await;
    assert!(res.status < 300, "disable failed: {}", res.text);
    let disabled = zh().await;
    assert_eq!(disabled["plugin.cooldown.name"], "提交冷却", "{disabled}");
    assert_eq!(
        disabled["plugin.cooldown.description"], enabled["plugin.cooldown.description"],
        "{disabled}"
    );
    assert!(disabled["cooldown.ready"].is_null(), "{disabled}");
}
