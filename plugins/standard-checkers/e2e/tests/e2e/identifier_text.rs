//! Every key the plugin provides is named in the user's language.

use crate::common::{E2eTestApp, assert_provided_keys_named};

/// Every contest type, problem type and checker format the plugin registers
/// has its `identifier.<kind>.<key>` text in every pack it ships, so no
/// picker or page shows a raw key in any language.
#[tokio::test(flavor = "multi_thread")]
async fn every_key_it_provides_is_named_in_every_pack_it_ships() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    assert_provided_keys_named(&app, "standard-checkers").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_testlib_has_a_special_judge_badge() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    for (locale, name, badge) in [
        ("en", "Testlib checker", "Special Judge"),
        ("zh-CN", "Testlib 校验器", "特殊评测"),
    ] {
        let res = app
            .get_without_token(&format!("/api/v1/i18n/translations/{locale}"))
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["identifier.checker.testlib"], name);
        let badges: Vec<_> = res
            .body
            .as_object()
            .unwrap()
            .iter()
            .filter(|(key, _)| key.starts_with("identifier.checker.") && key.ends_with(".badge"))
            .map(|(key, value)| (key.as_str(), value.as_str().unwrap()))
            .collect();
        assert_eq!(
            badges,
            [("identifier.checker.testlib.badge", badge)],
            "{locale}"
        );
    }
}
