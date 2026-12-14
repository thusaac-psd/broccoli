//! Where team feeds play from: staff set the media relay; overlays read it
//! with a broadcast key; a team neither reads nor sets it.

use serde_json::json;

use crate::common::E2eTestApp;

fn route(contest: i32) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/feeds")
}

#[tokio::test(flavor = "multi_thread")]
async fn staff_set_the_relay_and_overlays_read_it_with_a_key() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("feeds_admin", "pass1234", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("feeds_team", "pass1234")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    app.register_for_contest(contest, &contestant).await;
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest}/broadcast-keys"),
            &json!({ "label": "OBS" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let key = res.body["key"].as_str().unwrap().to_string();
    let read_with_key = || async {
        let res = app
            .client
            .get(format!("{}{}", app.base_url, route(contest)))
            .header("X-Broadcast-Key", &key)
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 200);
        res.json::<serde_json::Value>().await.unwrap()
    };

    assert_eq!(
        read_with_key().await,
        json!({ "relay_url": null, "tokens_enforced": false })
    );

    // Saved trimmed, without its trailing slash.
    let res = app
        .put_with_token(
            &route(contest),
            &json!({ "relay_url": " http://10.0.0.5:8889/ " }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let saved = json!({ "relay_url": "http://10.0.0.5:8889", "tokens_enforced": false });
    assert_eq!(res.body, saved);
    assert_eq!(read_with_key().await, saved);
    let res = app.get_with_token(&route(contest), &admin).await;
    assert_eq!(res.body, saved);

    // An address that is not http, or that carries credentials, is refused,
    // and the saved one stays.
    for bad in ["ftp://relay", "http://user:pw@relay", "relay:8889"] {
        let res = app
            .put_with_token(&route(contest), &json!({ "relay_url": bad }), &admin)
            .await;
        assert_eq!(res.status, 400, "{bad}: {}", res.text);
        assert_eq!(res.body["code"], "studio.INVALID_RELAY", "{}", res.text);
    }
    assert_eq!(read_with_key().await, saved);

    // A team reads and sets none of it.
    let res = app.get_with_token(&route(contest), &contestant).await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app
        .put_with_token(
            &route(contest),
            &json!({ "relay_url": "http://evil:1" }),
            &contestant,
        )
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app.get_without_token(&route(contest)).await;
    assert_ne!(res.status, 200, "{}", res.text);

    // Cleared, the overlays play no feeds.
    let res = app
        .put_with_token(&route(contest), &json!({ "relay_url": null }), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        read_with_key().await,
        json!({ "relay_url": null, "tokens_enforced": false })
    );
}
