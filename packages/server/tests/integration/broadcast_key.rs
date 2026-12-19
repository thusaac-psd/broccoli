//! Broadcast keys: organizers make, list and revoke them, and a key reads
//! its own contest's spectator view, whatever the contest publishes, as a
//! spectator and nothing more, and sends to its contest's broadcast routes.

use serde_json::json;
use test_support::TestResponse;

use crate::common::{TestApp, routes};

fn keys(contest: i32) -> String {
    format!("{}/broadcast-keys", routes::contest(contest))
}

fn proxy(path: &str) -> String {
    routes::plugin_proxy("server-plugin", path)
}

/// GET `path` with broadcast key `key`, and `bearer` beside it when given.
async fn get_with_key(app: &TestApp, path: &str, key: &str, bearer: Option<&str>) -> TestResponse {
    let mut req = app.client.get(app.url(path)).header("X-Broadcast-Key", key);
    if let Some(token) = bearer {
        req = req.header("Authorization", format!("Bearer {token}"));
    }
    TestResponse::from_response(req.send().await.expect("GET")).await
}

async fn make_key(app: &TestApp, admin: &str, contest: i32, label: &str) -> (i32, String) {
    let res = app
        .post_with_token(&keys(contest), &json!({ "label": label }), admin)
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let key = res.body["key"].as_str().expect("key").to_string();
    let id = res.body["broadcast_key"]["id"].as_i64().expect("id") as i32;
    (id, key)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_is_shown_once_listed_by_hint_and_revoked() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("bk_admin", "securepass", "admin")
        .await;
    let contest = app.create_contest(&admin, "Finals", false, false).await;

    let res = app
        .post_with_token(&keys(contest), &json!({ "label": "  OBS  " }), &admin)
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let key = res.body["key"].as_str().unwrap().to_string();
    assert!(key.starts_with("bk_"), "{key}");
    let made = &res.body["broadcast_key"];
    assert_eq!(made["label"], "OBS");
    assert_eq!(made["hint"], key[key.len() - 4..]);
    assert_eq!(made["created_by"], "bk_admin");
    // A key made without a scope is for the on-air sources.
    assert_eq!(made["scope"], "overlay");
    assert!(made["revoked_at"].is_null());
    let id = made["id"].as_i64().unwrap();

    // The list never holds the key itself.
    let res = app.get_with_token(&keys(contest), &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["keys"].as_array().unwrap().len(), 1);
    assert!(!res.text.contains(&key), "{}", res.text);

    // Using it stamps when it was last used.
    let spectate = format!("{}/spectate", routes::contest(contest));
    assert_eq!(get_with_key(&app, &spectate, &key, None).await.status, 200);
    let res = app.get_with_token(&keys(contest), &admin).await;
    assert!(
        res.body["keys"][0]["last_used_at"].is_string(),
        "{}",
        res.text
    );

    let revoke = format!("{}/{id}/revoke", keys(contest));
    let res = app.post_with_token(&revoke, &json!({}), &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let revoked_at = res.body["revoked_at"].clone();
    assert!(revoked_at.is_string(), "{}", res.text);
    // Revoking again changes nothing.
    let res = app.post_with_token(&revoke, &json!({}), &admin).await;
    assert_eq!(res.body["revoked_at"], revoked_at);

    // A revoked key reads nothing, and says why.
    let res = get_with_key(&app, &spectate, &key, None).await;
    assert_eq!(res.status, 401, "{}", res.text);
    assert_eq!(res.body["code"], "BROADCAST_KEY_INVALID");

    // Labels are required and bounded; keys belong to their contest.
    for label in ["", "   ", &"x".repeat(101)] {
        let res = app
            .post_with_token(&keys(contest), &json!({ "label": label }), &admin)
            .await;
        assert_eq!(res.status, 400, "{}", res.text);
    }
    let other = app.create_contest(&admin, "Other", false, false).await;
    let res = app
        .post_with_token(&format!("{}/{id}/revoke", keys(other)), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 404, "{}", res.text);
    let res = app
        .post_with_token(&keys(999_999), &json!({ "label": "x" }), &admin)
        .await;
    assert_eq!(res.status, 404, "{}", res.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_contestant_cannot_make_list_or_revoke_broadcast_keys() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("bk_admin2", "securepass", "admin")
        .await;
    let contestant = app.create_authenticated_user("bk_alice", "pass1234").await;
    let contest = app.create_contest(&admin, "Finals", true, true).await;
    let (id, _) = make_key(&app, &admin, contest, "OBS").await;

    let res = app
        .post_with_token(&keys(contest), &json!({ "label": "mine" }), &contestant)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app.get_with_token(&keys(contest), &contestant).await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app
        .post_with_token(
            &format!("{}/{id}/revoke", keys(contest)),
            &json!({}),
            &contestant,
        )
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app.get_without_token(&keys(contest)).await;
    assert_eq!(res.status, 401, "{}", res.text);
}

/// A key reads its contest's spectator view with the results unpublished,
/// as an anonymous spectator: never a user, never staff, even beside an
/// organizer's token, and never another contest or a signed-in route.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_reads_its_own_contest_as_a_spectator_and_nothing_else() {
    let app = TestApp::spawn_with_plugins().await;
    let admin = app
        .create_user_with_role("bk_admin3", "securepass", "admin")
        .await;
    // Private, results not published: no spectator reads it without a key.
    let contest = app.create_contest(&admin, "Finals", false, false).await;
    let other = app.create_contest(&admin, "Other", false, false).await;
    let (_, key) = make_key(&app, &admin, contest, "OBS").await;
    let (_, other_key) = make_key(&app, &admin, other, "OBS").await;

    let route = proxy(&format!("contests/{contest}/spectate"));
    let spectate = format!("{}/spectate", routes::contest(contest));
    assert_eq!(app.get_without_token(&route).await.status, 404);
    assert_eq!(app.get_without_token(&spectate).await.status, 404);

    let res = get_with_key(&app, &route, &key, None).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["contest"]["id"], contest);
    assert_eq!(res.body["contest"]["participant"], false);
    assert_eq!(res.body["contest"]["broadcast"], "overlay");
    assert!(res.body["auth_user_id"].is_null(), "{}", res.text);
    let res = get_with_key(&app, &spectate, &key, None).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["title"], "Finals");
    assert_eq!(res.body["description"], "");

    // An organizer's token beside the key changes nothing: a preview shows
    // what goes on air, not the staff view.
    let res = get_with_key(&app, &route, &key, Some(&admin)).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(res.body["auth_user_id"].is_null(), "{}", res.text);
    assert_eq!(res.body["contest"]["broadcast"], "overlay");

    // A desk key reads the same contest, and the route is told its scope.
    let res = app
        .post_with_token(
            &keys(contest),
            &json!({ "label": "MC", "scope": "desk" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    assert_eq!(res.body["broadcast_key"]["scope"], "desk");
    let desk = res.body["key"].as_str().unwrap().to_string();
    let res = get_with_key(&app, &route, &desk, None).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["contest"]["broadcast"], "desk");
    assert!(res.body["auth_user_id"].is_null(), "{}", res.text);
    // So does a relay key.
    let res = app
        .post_with_token(
            &keys(contest),
            &json!({ "label": "Relay", "scope": "relay" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    assert_eq!(res.body["broadcast_key"]["scope"], "relay");
    let relay = res.body["key"].as_str().unwrap().to_string();
    let res = get_with_key(&app, &route, &relay, None).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["contest"]["broadcast"], "relay");
    // And a display key, for a screen in public view: the route is told so,
    // and it is no sign-in either.
    let res = app
        .post_with_token(
            &keys(contest),
            &json!({ "label": "Hall", "scope": "display" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    assert_eq!(res.body["broadcast_key"]["scope"], "display");
    let display = res.body["key"].as_str().unwrap().to_string();
    let res = get_with_key(&app, &route, &display, None).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["contest"]["broadcast"], "display");
    assert!(res.body["auth_user_id"].is_null(), "{}", res.text);
    let res = get_with_key(&app, &routes::contest(contest), &display, None).await;
    assert_eq!(res.status, 401, "{}", res.text);
    // And a director key, for a program that proposes what goes on air.
    let res = app
        .post_with_token(
            &keys(contest),
            &json!({ "label": "Director", "scope": "director" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    assert_eq!(res.body["broadcast_key"]["scope"], "director");
    let director = res.body["key"].as_str().unwrap().to_string();
    let res = get_with_key(&app, &route, &director, None).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["contest"]["broadcast"], "director");
    assert!(res.body["auth_user_id"].is_null(), "{}", res.text);
    let res = app
        .post_with_token(
            &keys(contest),
            &json!({ "label": "MC", "scope": "staff" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 400, "{}", res.text);

    // Another contest's key reads this one as no key does.
    let res = get_with_key(&app, &route, &other_key, None).await;
    assert_eq!(res.status, 404, "{}", res.text);
    let res = get_with_key(&app, &spectate, &other_key, None).await;
    assert_eq!(res.status, 404, "{}", res.text);

    // A key is no sign-in: signed-in routes and core reads refuse it.
    let res = get_with_key(&app, &routes::contest(contest), &key, None).await;
    assert_eq!(res.status, 401, "{}", res.text);
    let res = get_with_key(
        &app,
        &proxy(&format!("contests/{contest}/reflect")),
        &key,
        Some(&admin),
    )
    .await;
    assert_eq!(res.status, 401, "{}", res.text);

    // Garbage is refused, not read as no key.
    for bad in ["nope", "bk_notakey"] {
        let res = get_with_key(&app, &route, bad, None).await;
        assert_eq!(res.status, 401, "{}", res.text);
        assert_eq!(res.body["code"], "BROADCAST_KEY_INVALID");
    }

    // Without a key, a spectator who may read the contest anyway is no
    // broadcast.
    let res = app
        .patch_with_token(
            &routes::contest(contest),
            &json!({ "public_results": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let anonymous = app.get_without_token(&route).await;
    assert_eq!(anonymous.status, 200, "{}", anonymous.text);
    assert!(
        anonymous.body["contest"].get("broadcast").is_none(),
        "{}",
        anonymous.text
    );
    // The key is a platform credential: the plugin is sent the same headers
    // with it as without it.
    let keyed = get_with_key(&app, &route, &key, None).await;
    assert_eq!(keyed.body["headers"], anonymous.body["headers"]);
}

/// POST `body` to `path` with broadcast key `key` and `bearer` beside it,
/// each when given.
async fn post_with_key(
    app: &TestApp,
    path: &str,
    key: Option<&str>,
    bearer: Option<&str>,
    body: &serde_json::Value,
) -> TestResponse {
    let mut req = app.client.post(app.url(path)).json(body);
    if let Some(key) = key {
        req = req.header("X-Broadcast-Key", key);
    }
    if let Some(token) = bearer {
        req = req.header("Authorization", format!("Bearer {token}"));
    }
    TestResponse::from_response(req.send().await.expect("POST")).await
}

async fn scoped_key(app: &TestApp, admin: &str, contest: i32, scope: &str) -> (i32, String) {
    let res = app
        .post_with_token(
            &keys(contest),
            &json!({ "label": scope, "scope": scope }),
            admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    let id = res.body["broadcast_key"]["id"].as_i64().expect("id") as i32;
    (id, res.body["key"].as_str().unwrap().to_string())
}

/// A broadcast route takes what a key of a scope it names sends, with any
/// method, and nothing else: no person, signed in or not; no key of another
/// scope; no key in the query; no key for another contest; no revoked key.
/// Its size and rate limits apply before the plugin runs.
#[tokio::test(flavor = "multi_thread")]
async fn a_broadcast_route_takes_only_its_scopes_keys_within_its_limits() {
    let app = TestApp::spawn_with_plugins().await;
    let admin = app
        .create_user_with_role("bk_admin5", "securepass", "admin")
        .await;
    let contest = app.create_contest(&admin, "Finals", true, true).await;
    let other = app.create_contest(&admin, "Other", true, true).await;
    let (director_id, director) = scoped_key(&app, &admin, contest, "director").await;
    let (_, other_director) = scoped_key(&app, &admin, other, "director").await;
    let route = proxy(&format!("contests/{contest}/propose"));
    let list = json!({ "list": [] });

    let res = post_with_key(&app, &route, Some(&director), None, &list).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["contest"]["id"], contest);
    assert_eq!(res.body["contest"]["broadcast"], "director");
    assert!(res.body["auth_user_id"].is_null(), "{}", res.text);

    // Every other scope is refused by the host, before the plugin runs.
    for scope in ["overlay", "desk", "relay", "display"] {
        let (_, key) = scoped_key(&app, &admin, contest, scope).await;
        let res = post_with_key(&app, &route, Some(&key), None, &list).await;
        assert_eq!(res.status, 403, "{scope}: {}", res.text);
        assert_eq!(res.body["code"], "PERMISSION_DENIED", "{scope}");
    }

    // A person never reaches it: not anonymously, though the contest is
    // public, and not as its organizer.
    let res = post_with_key(&app, &route, None, None, &list).await;
    assert_eq!(res.status, 401, "{}", res.text);
    let res = post_with_key(&app, &route, None, Some(&admin), &list).await;
    assert_eq!(res.status, 401, "{}", res.text);

    // The key is read from its header only: in the query it is no key.
    let res = post_with_key(&app, &format!("{route}?key={director}"), None, None, &list).await;
    assert_eq!(res.status, 401, "{}", res.text);

    let res = post_with_key(&app, &route, Some(&other_director), None, &list).await;
    assert_eq!(res.status, 404, "{}", res.text);
    let res = post_with_key(&app, &route, Some("bk_notakey"), None, &list).await;
    assert_eq!(res.status, 401, "{}", res.text);
    assert_eq!(res.body["code"], "BROADCAST_KEY_INVALID");

    // A body past the route's cap is refused before anything else.
    let big = json!({ "list": "x".repeat(300) });
    let res = post_with_key(&app, &route, Some(&director), None, &big).await;
    assert_eq!(res.status, 413, "{}", res.text);

    // At most 1 a second from one key: of a burst of 8, those past the
    // first in its second are refused, and the window passes.
    let mut statuses = Vec::new();
    for _ in 0..8 {
        statuses.push(
            post_with_key(&app, &route, Some(&director), None, &list)
                .await
                .status,
        );
    }
    assert!(statuses.contains(&429), "{statuses:?}");
    assert!(
        statuses.iter().all(|s| *s == 200 || *s == 429),
        "{statuses:?}"
    );
    tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
    let res = post_with_key(&app, &route, Some(&director), None, &list).await;
    assert_eq!(res.status, 200, "{}", res.text);

    // Revoked, the key stops at its next request.
    let res = app
        .post_with_token(
            &format!("{}/{director_id}/revoke", keys(contest)),
            &json!({}),
            &admin,
        )
        .await;
    assert!(res.status < 300, "{}", res.text);
    let res = post_with_key(&app, &route, Some(&director), None, &list).await;
    assert_eq!(res.status, 401, "{}", res.text);
}
