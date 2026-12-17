//! Where the teams sit, for a slate's floor map: a broadcast key or the
//! contest's staff read each team's room and seat; anyone else reads none.

use serde_json::json;

use crate::common::E2eTestApp;

#[tokio::test(flavor = "multi_thread")]
async fn a_broadcast_key_reads_where_each_team_sits_and_a_spectator_does_not() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("floor_admin", "pass1234", "admin")
        .await;
    let seated = app
        .create_authenticated_user("floor_seated", "pass1234")
        .await;
    let unseated = app
        .create_authenticated_user("floor_unseated", "pass1234")
        .await;
    let spectator = app
        .create_authenticated_user("floor_spectator", "pass1234")
        .await;
    let res = app
        .post_with_token(
            "/api/v1/contests",
            &json!({
                "title": "Finals",
                "description": "The finals.",
                "activate_time": "2020-01-01T00:00:00Z",
                "start_time": "2020-01-01T00:00:00Z",
                "end_time": "2099-12-31T00:00:00Z",
                "is_public": true,
                "submissions_visible": false,
                "contest_type": "ioi",
            }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let contest = res.id();
    app.register_for_contest(contest, &seated).await;
    app.register_for_contest(contest, &unseated).await;
    let res = app
        .put_with_token(
            &format!("/api/v1/contests/{contest}/participants/seats"),
            &json!({ "seats": [{ "username": "floor_seated", "room": "Hall A", "seat": "A07" }] }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest}/broadcast-keys"),
            &json!({ "label": "OBS", "scope": "overlay" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let key = res.body["key"].as_str().unwrap().to_string();
    let url = format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/floor");

    let res = app
        .client
        .get(format!("{}{url}", app.base_url))
        .header("X-Broadcast-Key", &key)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let floor: serde_json::Value = res.json().await.unwrap();
    // The team with no room, seat or machine is left out.
    let places = floor["places"].as_array().unwrap();
    assert_eq!(places.len(), 1, "{floor}");
    assert_eq!(places[0]["room"], "Hall A", "{floor}");
    assert_eq!(places[0]["seat"], "A07", "{floor}");
    assert!(places[0].get("hostname").is_none(), "{floor}");

    let res = app.get_with_token(&url, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app.get_with_token(&url, &spectator).await;
    assert_eq!(res.status, 403, "{}", res.text);
}
