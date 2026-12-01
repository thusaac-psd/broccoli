//! The shipped plugins' routes answer exactly like the core route for the
//! contest or problem they address: the host resolves it before the plugin
//! runs, so no plugin route can show a contest or problem its caller cannot
//! read, and no plugin chooses whether to check.

use crate::common::E2eTestApp;

const IOI: &str = "/api/v1/p/ioi/api/plugins/ioi/contests";

/// Per-caller status routes read the caller's standing in one contest, so
/// they take participants only; a private contest stays not found, and a
/// problem that does not exist is not found on the standalone route too.
#[tokio::test(flavor = "multi_thread")]
async fn status_routes_answer_like_the_resources_they_address() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("status_admin", "password", "admin")
        .await;
    let user = app
        .create_authenticated_user("status_user", "password")
        .await;
    let private = app
        .create_typed_contest(&admin, "Private IOI", "ioi", false, true)
        .await;
    let problem = app.create_problem(&admin, "Hidden").await;
    app.add_problem_to_contest(private, problem, &admin).await;

    for path in [
        format!("{IOI}/{private}/token-status"),
        format!("{IOI}/{private}/problems/{problem}/submission-status"),
        format!(
            "/api/v1/p/submission-limit/api/plugins/submission-limit/contests/{private}/problems/{problem}/status"
        ),
        format!(
            "/api/v1/p/cooldown/api/plugins/cooldown/contests/{private}/problems/{problem}/status"
        ),
        format!(
            "/api/v1/p/submission-limit/api/plugins/submission-limit/problems/{problem}/status"
        ),
        format!("/api/v1/p/cooldown/api/plugins/cooldown/problems/{problem}/status"),
        "/api/v1/p/submission-limit/api/plugins/submission-limit/problems/999999/status".into(),
    ] {
        let res = app.get_with_token(&path, &user).await;
        assert_eq!(res.status, 404, "{path}: {}", res.text);
    }

    let public = app
        .create_typed_contest(&admin, "Public IOI", "ioi", true, true)
        .await;
    let res = app
        .get_with_token(&format!("{IOI}/{public}/token-status"), &user)
        .await;
    assert_eq!(res.status, 403, "a non-participant: {}", res.text);
    app.register_for_contest(public, &user).await;
    let res = app
        .get_with_token(&format!("{IOI}/{public}/token-status"), &user)
        .await;
    assert_eq!(res.status, 200, "a participant: {}", res.text);
}

/// Errors from plugin routes use the host's error shape: a path id that is
/// not a number is a 400 `VALIDATION_ERROR`, not a 500.
#[tokio::test(flavor = "multi_thread")]
async fn a_malformed_path_id_is_a_validation_error() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let user = app
        .create_authenticated_user("bad_id_user", "password")
        .await;
    let res = app
        .get_with_token(&format!("{IOI}/abc/scoreboard"), &user)
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(res.body["code"], "VALIDATION_ERROR");
    assert!(res.body["message"].is_string());
}
