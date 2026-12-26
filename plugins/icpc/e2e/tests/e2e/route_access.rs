//! The shipped plugins' routes answer exactly like the core route for the
//! contest or problem they address: the host resolves it before the plugin
//! runs, so no plugin route can show a contest or problem its caller cannot
//! read, and no plugin chooses whether to check.

use sea_orm::ConnectionTrait;

use crate::common::E2eTestApp;

const ICPC_STANDINGS: &str = "/api/v1/p/icpc/api/plugins/icpc/contests";
const IOI: &str = "/api/v1/p/ioi/api/plugins/ioi/contests";

async fn exec(app: &E2eTestApp, sql: String) {
    app.db.execute_unprepared(&sql).await.unwrap();
}

/// A contest that is not activated is visible to `contest:manage` only, on
/// every plugin route as on `GET /contests/{id}`.
#[tokio::test(flavor = "multi_thread")]
async fn a_draft_contest_is_hidden_on_every_plugin_route() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("draft_admin", "password", "admin")
        .await;
    let user = app
        .create_authenticated_user("draft_user", "password")
        .await;
    let icpc = app
        .create_typed_contest(&admin, "Draft ICPC", "icpc", true, true)
        .await;
    let ioi = app
        .create_typed_contest(&admin, "Draft IOI", "ioi", true, true)
        .await;
    exec(
        &app,
        format!("UPDATE contest SET activate_time = NULL WHERE id IN ({icpc}, {ioi})"),
    )
    .await;

    for path in [
        format!("{ICPC_STANDINGS}/{icpc}/standings"),
        format!("{ICPC_STANDINGS}/{icpc}/info"),
        format!("{IOI}/{ioi}/scoreboard"),
        format!("{IOI}/{ioi}/info"),
    ] {
        let res = app.get_with_token(&path, &user).await;
        assert_eq!(res.status, 404, "{path}: {}", res.text);
        assert_eq!(res.body["code"], "NOT_FOUND", "{path}");
        let res = app.get_with_token(&path, &admin).await;
        assert_eq!(res.status, 200, "{path} for an organizer: {}", res.text);
    }
}

/// The ICPC standings are a spectator route: an anonymous caller reads them
/// only while the contest publishes its results, and then as a viewer who is
/// neither a participant nor staff, so `public_standings` still decides
/// whether the running board shows them anyone.
#[tokio::test(flavor = "multi_thread")]
async fn anonymous_standings_follow_public_results_and_public_standings() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("anon_admin", "password", "admin")
        .await;
    let team = app.create_authenticated_user("anon_team", "password").await;
    let contest = app
        .create_typed_contest(&admin, "Public ICPC", "icpc", true, true)
        .await;
    app.register_for_contest(contest, &team).await;
    let standings = format!("{ICPC_STANDINGS}/{contest}/standings");

    let res = app.get_without_token(&standings).await;
    assert_eq!(res.status, 404, "{}", res.text);
    assert_eq!(res.body["code"], "NOT_FOUND");

    let res = app
        .patch_with_token(
            &format!("/api/v1/contests/{contest}"),
            &serde_json::json!({ "public_results": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    let res = app.get_without_token(&standings).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["full_board"], true, "{}", res.text);
    let rows = res.body["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["username"], "anon_team");
    // The problem list is not public with the results: labels only.
    assert_eq!(
        res.body["problems"],
        serde_json::json!(null),
        "{}",
        res.text
    );

    let config_path = format!("/api/v1/contests/{contest}/config/icpc/contest");
    let res = app
        .put_with_token(
            &config_path,
            &serde_json::json!({ "config": { "public_standings": false } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    app.set_enablement(&config_path, Some(true), &admin).await;

    // A private running board shows a spectator nobody, as it shows a
    // contestant nobody but themselves.
    let res = app.get_without_token(&standings).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["full_board"], false, "{}", res.text);
    assert_eq!(res.body["rows"], serde_json::json!([]), "{}", res.text);
}

/// A contest-type plugin's routes serve only contests of its type: the IOI
/// scoreboard of an ICPC contest does not exist.
#[tokio::test(flavor = "multi_thread")]
async fn a_contest_type_route_does_not_serve_other_contest_types() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("type_admin", "password", "admin")
        .await;
    let user = app.create_authenticated_user("type_user", "password").await;
    let icpc = app
        .create_typed_contest(&admin, "ICPC", "icpc", true, true)
        .await;

    for token in [&user, &admin] {
        let res = app
            .get_with_token(&format!("{IOI}/{icpc}/scoreboard"), token)
            .await;
        assert_eq!(res.status, 404, "{}", res.text);
    }
}
