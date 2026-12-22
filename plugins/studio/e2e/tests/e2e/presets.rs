//! The desk's presets: staff save lower thirds and notices once and read
//! them back; nobody else reads or writes them, a broadcast key included.

use serde_json::json;

use crate::common::E2eTestApp;

fn route(contest: i32) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/presets")
}

#[tokio::test(flavor = "multi_thread")]
async fn staff_save_presets_and_only_staff_read_them() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("preset_admin", "pass1234", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("preset_team", "pass1234")
        .await;
    let contest = app.create_contest(&admin, "Finals", true, false).await;
    app.register_for_contest(contest, &contestant).await;

    let res = app.get_with_token(&route(contest), &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body,
        json!({ "version": 0, "lower_thirds": [], "notices": [] })
    );

    // Saved trimmed, without repeats, and read back as saved.
    let res = app
        .put_with_token(
            &route(contest),
            &json!({
                "version": 0,
                "lower_thirds": [
                    { "name": " 李华 ", "role": "裁判长" },
                    { "name": "李华", "role": "裁判长" },
                ],
                "notices": ["距比赛结束还有 1 小时"],
            }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let saved = json!({
        "version": 1,
        "lower_thirds": [{ "name": "李华", "role": "裁判长" }],
        "notices": ["距比赛结束还有 1 小时"],
    });
    assert_eq!(res.body, saved);
    let res = app.get_with_token(&route(contest), &admin).await;
    assert_eq!(res.body, saved);

    // A nameless lower third is refused, and the saved list stays.
    let res = app
        .put_with_token(
            &route(contest),
            &json!({ "version": 1, "lower_thirds": [{ "name": " ", "role": "Host" }] }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(res.body["code"], "studio.INVALID_PRESETS", "{}", res.text);
    let res = app.get_with_token(&route(contest), &admin).await;
    assert_eq!(res.body, saved);

    // A team reads and writes none of it.
    let res = app.get_with_token(&route(contest), &contestant).await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app
        .put_with_token(
            &route(contest),
            &json!({ "version": 1, "notices": ["leak"] }),
            &contestant,
        )
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app.get_without_token(&route(contest)).await;
    assert_ne!(res.status, 200, "{}", res.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_save_over_presets_someone_saved_since_is_refused_and_drops_nothing() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("preset_race_admin", "pass1234", "admin")
        .await;
    let contest = app.create_contest(&admin, "Finals", true, false).await;
    let save = |version: i64, notice: &'static str| {
        let (app, admin) = (&app, &admin);
        async move {
            app.put_with_token(
                &route(contest),
                &json!({ "version": version, "notices": [notice] }),
                admin,
            )
            .await
        }
    };

    // Two consoles that both read the empty list: the first save wins.
    let first = save(0, "Lunch is served").await;
    assert_eq!(first.status, 200, "{}", first.text);
    assert_eq!(first.body["version"], 1);
    let second = save(0, "Doors close at nine").await;
    assert_eq!(second.status, 409, "{}", second.text);
    assert_eq!(second.body["code"], "studio.PRESETS_CHANGED");
    let read = app.get_with_token(&route(contest), &admin).await;
    assert_eq!(read.body, first.body);

    // Over the version it is at, a save goes through; over an older one of
    // a list already saved, it does not.
    let third = save(1, "Doors close at nine").await;
    assert_eq!(third.status, 200, "{}", third.text);
    assert_eq!(third.body["version"], 2);
    let stale = save(1, "Lunch is served").await;
    assert_eq!(stale.status, 409, "{}", stale.text);
    let read = app.get_with_token(&route(contest), &admin).await;
    assert_eq!(read.body, third.body);
}
