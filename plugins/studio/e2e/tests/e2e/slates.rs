//! Slates: staff lay them out, the director takes one to air, and the
//! overlays draw the version that was taken while staff keep editing.

use serde_json::{Value, json};

use crate::common::{E2eTestApp, TestResponse};

struct Setup {
    app: E2eTestApp,
    admin: String,
    contestant: String,
    contest: i32,
    key: String,
}

async fn setup() -> Setup {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("slate_admin", "pass1234", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("slate_team", "pass1234")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    app.register_for_contest(contest, &contestant).await;
    let key = key(&app, contest, &admin, "overlay").await;
    Setup {
        app,
        admin,
        contestant,
        contest,
        key,
    }
}

async fn key(app: &E2eTestApp, contest: i32, admin: &str, scope: &str) -> String {
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest}/broadcast-keys"),
            &json!({ "label": scope, "scope": scope }),
            admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    res.body["key"].as_str().unwrap().to_string()
}

fn route(contest: i32, name: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/{name}")
}

async fn with_key(s: &Setup, path: &str, key: &str) -> (u16, Value) {
    let res = s
        .app
        .client
        .get(format!("{}{}", s.app.base_url, path))
        .header("X-Broadcast-Key", key)
        .send()
        .await
        .unwrap();
    let status = res.status().as_u16();
    (status, res.json().await.unwrap_or(Value::Null))
}

fn slate(text: &str) -> Value {
    json!({
        "theme": "default",
        "background": { "source": "theme", "fit": "cover" },
        "blocks": [{
            "id": "headline", "kind": "text", "x": 96, "y": 432, "w": 1728, "h": 216,
            "props": { "text": text, "role": "display", "align": "center",
                       "weight": "bold", "colour": "paper" }
        }],
    })
}

async fn show(s: &Setup) -> Value {
    let res = s
        .app
        .get_with_token(&route(s.contest, "show"), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body
}

async fn director(s: &Setup, name: &str, body: Value) -> TestResponse {
    s.app
        .post_with_token(&route(s.contest, name), &body, &s.admin)
        .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slate_on_air_keeps_the_version_taken_until_the_director_updates_it() {
    let s = setup().await;
    let res = s
        .app
        .post_with_token(
            &route(s.contest, "slates"),
            &json!({ "name": " Opening ", "slate": slate("欢迎来到决赛") }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["name"], "Opening");
    assert_eq!(res.body["version"], 1);
    let id = res.body["id"].as_i64().unwrap();
    let one = format!("slates/{id}");

    // Preview names the slate; the server stamps the version it readies.
    let res = director(
        &s,
        "preview",
        json!({ "version": 0, "shot": { "scene": "slate", "params": { "slate": id } } }),
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["preview"]["params"]["version"], 1);
    let res = director(&s, "take", json!({ "version": 1 })).await;
    assert_eq!(res.status, 200, "{}", res.text);

    // A save is the next version; what is on air stays at the one taken.
    let res = s
        .app
        .put_with_token(
            &route(s.contest, &one),
            &json!({ "version": 1, "name": "Opening", "slate": slate("Welcome to the finals") }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["version"], 2);
    assert_eq!(show(&s).await["program"]["params"]["version"], 1);
    let (status, body) =
        with_key(&s, &format!("{}?version=1", route(s.contest, &one)), &s.key).await;
    assert_eq!(status, 200);
    assert_eq!(body["slate"]["blocks"][0]["props"]["text"], "欢迎来到决赛");

    // A save from the version before is refused: someone saved since.
    let res = s
        .app
        .put_with_token(
            &route(s.contest, &one),
            &json!({ "version": 1, "name": "Opening", "slate": slate("Stale") }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "studio.SLATE_CHANGED");

    // "Update on air" moves the program to the latest save.
    let version = show(&s).await["version"].clone();
    let res = director(
        &s,
        &format!("{one}/update-on-air"),
        json!({ "version": version }),
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["program"]["params"]["version"], 2);
    let (_, body) = with_key(&s, &format!("{}?version=2", route(s.contest, &one)), &s.key).await;
    assert_eq!(
        body["slate"]["blocks"][0]["props"]["text"],
        "Welcome to the finals"
    );

    // Many saves later the version on air is still kept; older ones go.
    let mut at = 2;
    for i in 0..15 {
        let res = s
            .app
            .put_with_token(
                &route(s.contest, &one),
                &json!({ "version": at, "name": "Opening", "slate": slate(&format!("Draft {i}")) }),
                &s.admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        at = res.body["version"].as_i64().unwrap();
    }
    let (status, _) = with_key(&s, &format!("{}?version=2", route(s.contest, &one)), &s.key).await;
    assert_eq!(status, 200, "the version on air is kept");
    let (status, body) =
        with_key(&s, &format!("{}?version=1", route(s.contest, &one)), &s.key).await;
    assert_eq!(status, 404, "{body}");
    assert_eq!(body["code"], "studio.NO_SUCH_SLATE");

    // The list shows the latest; deleting answers 404 to the overlay after.
    let res = s
        .app
        .get_with_token(&route(s.contest, "slates"), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["slates"][0]["version"], at);
    let res = s
        .app
        .delete_with_token(&route(s.contest, &one), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let (status, _) = with_key(&s, &format!("{}?version=2", route(s.contest, &one)), &s.key).await;
    assert_eq!(status, 404);
    let version = show(&s).await["version"].clone();
    let res = director(
        &s,
        &format!("{one}/update-on-air"),
        json!({ "version": version }),
    )
    .await;
    assert_eq!(res.status, 404, "{}", res.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slate_that_does_not_check_is_refused_and_only_staff_write() {
    let s = setup().await;
    let mut bad = slate("Hi");
    bad["blocks"][0]["props"]["font"] = json!("Comic Sans");
    let res = s
        .app
        .post_with_token(
            &route(s.contest, "slates"),
            &json!({ "name": "Bad", "slate": bad }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(res.body["code"], "studio.INVALID_SLATE");
    let res = s
        .app
        .post_with_token(
            &route(s.contest, "slates"),
            &json!({ "name": "  " }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 400, "{}", res.text);

    // An empty slate needs only a name.
    let res = s
        .app
        .post_with_token(
            &route(s.contest, "slates"),
            &json!({ "name": "Blank" }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let one = format!("slates/{}", res.body["id"]);

    // A team writes and reads none; a relay key reads none; the desk reads.
    let res = s
        .app
        .post_with_token(
            &route(s.contest, "slates"),
            &json!({ "name": "Leak" }),
            &s.contestant,
        )
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = s
        .app
        .get_with_token(&route(s.contest, &one), &s.contestant)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = s
        .app
        .get_with_token(&route(s.contest, "slates"), &s.contestant)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let relay = key(&s.app, s.contest, &s.admin, "relay").await;
    let (status, _) = with_key(&s, &route(s.contest, &one), &relay).await;
    assert_eq!(status, 403);
    let desk = key(&s.app, s.contest, &s.admin, "desk").await;
    let (status, body) = with_key(&s, &route(s.contest, &one), &desk).await;
    assert_eq!(status, 200);
    assert_eq!(body["slate"]["blocks"], json!([]));

    // Previewing a slate the contest lacks is refused.
    let res = director(
        &s,
        "preview",
        json!({ "version": 0, "shot": { "scene": "slate", "params": { "slate": 999999 } } }),
    )
    .await;
    assert_eq!(res.status, 404, "{}", res.text);
    assert_eq!(res.body["code"], "studio.NO_SUCH_SLATE");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_brand_kit_is_read_by_a_key_and_saved_over_the_version_read() {
    let s = setup().await;
    let hash = "a".repeat(64);

    // Never saved: the empty kit at version 0, for a key as for staff.
    let (status, body) = with_key(&s, &route(s.contest, "kit"), &s.key).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["version"], 0);
    assert_eq!(body["kit"]["tone"], "dark");

    let kit = json!({
        "logo": hash,
        "sponsors": [{ "asset": hash, "luma": 0.2 }],
        "accent": "#d4a72c",
    });
    let res = s
        .app
        .put_with_token(
            &route(s.contest, "kit"),
            &json!({ "version": 0, "kit": kit }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["version"], 1);
    let (_, body) = with_key(&s, &route(s.contest, "kit"), &s.key).await;
    assert_eq!(body["kit"]["logo"], hash);
    assert_eq!(body["kit"]["sponsors"][0]["luma"], 0.2);

    // A save from the version before is refused.
    let res = s
        .app
        .put_with_token(
            &route(s.contest, "kit"),
            &json!({ "version": 0, "kit": {} }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "studio.KIT_CHANGED");

    // What can't be drawn is refused with its reason.
    let res = s
        .app
        .put_with_token(
            &route(s.contest, "kit"),
            &json!({ "version": 1, "kit": { "accent": "gold" } }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(res.body["code"], "studio.INVALID_KIT");

    // Contestants and relay keys neither read nor save it.
    let res = s
        .app
        .get_with_token(&route(s.contest, "kit"), &s.contestant)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = s
        .app
        .put_with_token(
            &route(s.contest, "kit"),
            &json!({ "version": 1, "kit": {} }),
            &s.contestant,
        )
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let relay = key(&s.app, s.contest, &s.admin, "relay").await;
    let (status, _) = with_key(&s, &route(s.contest, "kit"), &relay).await;
    assert_eq!(status, 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slate_under_a_replay_keeps_the_version_the_replay_gives_back() {
    let s = setup().await;
    let save = |version: i64, text: String| json!({ "version": version, "name": "Opening", "slate": slate(&text) });
    let res = director(
        &s,
        "slates",
        json!({ "name": "Opening", "slate": slate("Under the replay") }),
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let id = res.body["id"].as_i64().unwrap();
    let one = route(s.contest, &format!("slates/{id}"));
    let hold = director(&s, "hold", json!({ "version": 0, "held": false })).await;
    assert_eq!(hold.status, 200, "{}", hold.text);

    // A replay on air over version 1, with version 2 what Undo puts back
    // once the replay is over; neither is anywhere else in the show.
    let shot = |version: i64| {
        json!({ "scene": "slate", "params": { "slate": id, "version": version } }).to_string()
    };
    crate::suggestions::as_owner(
        &s.app,
        &format!(
            "UPDATE studio_show SET \
               program = '{{\"scene\": \"replay\", \"params\": {{}}}}'::jsonb, \
               replay = jsonb_build_object( \
                 'at_ms', (extract(epoch FROM clock_timestamp()) * 1000)::bigint + 3600000, \
                 'back', '{}'::jsonb, 'back_previous', '{}'::jsonb);",
            shot(1),
            shot(2)
        ),
    )
    .await;
    for at in 1..=15 {
        let res = s
            .app
            .put_with_token(&one, &save(at, format!("Draft {at}")), &s.admin)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
    }
    for (version, status) in [(1, 200), (2, 200), (3, 404)] {
        let (got, body) = with_key(&s, &format!("{one}?version={version}"), &s.key).await;
        assert_eq!(got, status, "version {version}: {body}");
    }
}
