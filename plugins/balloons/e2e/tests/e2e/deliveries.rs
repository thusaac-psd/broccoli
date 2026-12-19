//! The delivery feed a broadcast's floor map reads: found by kind, read with
//! an overlay, desk or director key or by staff, and never ahead of the
//! board.

use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use crate::common::E2eTestApp;
use crate::queue::{BALLOONS, Contest, act, contest, item, set_config, solve, team};

async fn key(app: &E2eTestApp, c: &Contest, scope: &str) -> String {
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{}/broadcast-keys", c.id),
            &json!({ "label": scope, "scope": scope }),
            &c.admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    res.body["key"].as_str().unwrap().to_string()
}

/// `path` read with broadcast key `key`: status and body.
async fn keyed(app: &E2eTestApp, path: &str, key: &str) -> (u16, Value) {
    let res = app
        .client
        .get(format!("{}{path}", app.base_url))
        .header("X-Broadcast-Key", key)
        .send()
        .await
        .unwrap();
    let status = res.status().as_u16();
    (status, res.json().await.unwrap_or(Value::Null))
}

fn deliveries(c: &Contest) -> String {
    format!("{BALLOONS}/{}/deliveries", c.id)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_broadcast_reader_finds_the_feed_and_sees_balloons_out_and_handed() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    // Ends in five hours: the board's default hour of freeze is still ahead.
    let c = contest(&app, "feed", 300, 0).await;
    let [a, b] = c.problems;
    let (token, id) = team(&app, &c, "feed_team", "A1").await;
    let runner = app
        .create_user_with_permissions("feed_runner", "password", &["contest:assist"])
        .await;
    solve(&app, &c, &token, a).await;
    solve(&app, &c, &token, b).await;
    act(&app, &c, &runner, "claim", item(id, a)).await;
    act(&app, &c, &runner, "claim", item(id, b)).await;
    act(&app, &c, &runner, "deliver", item(id, b)).await;

    let overlay = key(&app, &c, "overlay").await;
    let (status, feeds) = keyed(
        &app,
        &format!("/api/v1/contests/{}/feeds?kind=deliveries", c.id),
        &overlay,
    )
    .await;
    assert_eq!(status, 200, "{feeds}");
    let feeds = feeds.as_array().expect("feeds");
    assert_eq!(feeds.len(), 1, "{feeds:?}");
    assert_eq!(feeds[0]["plugin_id"], "balloons");
    assert_eq!(
        feeds[0]["path"],
        format!("/api/plugins/balloons/contests/{}/deliveries", c.id)
    );

    let (status, feed) = keyed(&app, &deliveries(&c), &overlay).await;
    assert_eq!(status, 200, "{feed}");
    let list = feed["deliveries"].as_array().expect("deliveries");
    let state_of = |problem: i32| {
        list.iter()
            .find(|d| d["user_id"] == id && d["problem_id"] == problem)
            .map(|d| d["state"].clone())
    };
    assert_eq!(state_of(a), Some(json!("out")), "{feed}");
    assert_eq!(state_of(b), Some(json!("handed")), "{feed}");
    assert!(!feed.to_string().contains("feed_runner"), "{feed}");
    // Asked again with the version it holds, a reader gets the version
    // alone while nothing moved.
    let version = feed["version"].as_str().expect("version").to_string();
    let (_, again) = keyed(
        &app,
        &format!("{}?version={version}", deliveries(&c)),
        &overlay,
    )
    .await;
    assert_eq!(again, json!({ "version": version }));
    act(&app, &c, &runner, "deliver", item(id, a)).await;
    let (_, moved) = keyed(
        &app,
        &format!("{}?version={version}", deliveries(&c)),
        &overlay,
    )
    .await;
    assert_ne!(moved["version"], json!(version), "{moved}");
    assert_eq!(
        moved["deliveries"].as_array().map(Vec::len),
        Some(2),
        "{moved}"
    );

    // Staff read it; a display key, a team and a stranger do not.
    let res = app.get_with_token(&deliveries(&c), &c.admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let display = key(&app, &c, "display").await;
    assert_eq!(keyed(&app, &deliveries(&c), &display).await.0, 403);
    let res = app.get_with_token(&deliveries(&c), &token).await;
    assert_eq!(res.status, 403, "{}", res.text);

    // A contest that turns balloons off has no deliveries.
    set_config(&app, &c, false, 0).await;
    assert_eq!(keyed(&app, &deliveries(&c), &overlay).await.0, 404);
}

/// Balloons may hold less than the board freezes, so runners carry
/// balloons the board still hides. The feed leaves them out all the same,
/// during the freeze and after the end, until the results are revealed.
#[tokio::test(flavor = "multi_thread")]
async fn a_balloon_for_a_solve_the_board_holds_back_is_never_in_the_feed() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    // Ends in 30 minutes: inside the board's default hour of freeze.
    let c = contest(&app, "frozen", 30, 0).await;
    let [a, _] = c.problems;
    let (token, id) = team(&app, &c, "frozen_team", "B1").await;
    let runner = app
        .create_user_with_permissions("frozen_runner", "password", &["contest:assist"])
        .await;
    solve(&app, &c, &token, a).await;
    let claim = act(&app, &c, &runner, "claim", item(id, a)).await;
    assert_eq!(claim[0]["state"], "claimed", "{claim:?}");

    let overlay = key(&app, &c, "overlay").await;
    let (status, feed) = keyed(&app, &deliveries(&c), &overlay).await;
    assert_eq!(status, 200, "{feed}");
    assert_eq!(feed["deliveries"], json!([]), "{feed}");
    act(&app, &c, &runner, "deliver", item(id, a)).await;
    let (_, feed) = keyed(&app, &deliveries(&c), &overlay).await;
    assert_eq!(feed["deliveries"], json!([]), "{feed}");

    // The contest ends now, after the solve; the board still holds its
    // freeze until the reveal.
    // raw-contest-time: the test moves the contest's end itself.
    app.db
        .execute_unprepared(&format!(
            "UPDATE contest SET end_time = now() WHERE id = {}",
            c.id
        ))
        .await
        .expect("end the contest");
    app.forget_shared_reads();
    let (_, feed) = keyed(&app, &deliveries(&c), &overlay).await;
    assert_eq!(feed["deliveries"], json!([]), "{feed}");

    let kind = &app.profile.contest_type;
    let revealed = app
        .post_with_token(
            &format!(
                "/api/v1/p/{kind}/api/plugins/{kind}/contests/{}/reveal",
                c.id
            ),
            &json!({}),
            &c.admin,
        )
        .await;
    assert_eq!(revealed.status, 200, "{}", revealed.text);
    let (_, feed) = keyed(&app, &deliveries(&c), &overlay).await;
    assert_eq!(
        feed["deliveries"],
        json!([{ "user_id": id, "problem_id": a, "state": "handed" }]),
        "{feed}"
    );
}
