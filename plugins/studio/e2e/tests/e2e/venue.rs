//! Venue screens: a browser asks to pair and shows a code, staff pair it
//! into a group with a display key of its own, and it shows what its
//! group, or the screen itself, is assigned.

use serde_json::{Value, json};

use crate::common::E2eTestApp;

struct Setup {
    app: E2eTestApp,
    admin: String,
    contestant: String,
    contest: i32,
}

async fn setup() -> Setup {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("venue_admin", "pass1234", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("venue_team", "pass1234")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    app.register_for_contest(contest, &contestant).await;
    Setup {
        app,
        admin,
        contestant,
        contest,
    }
}

/// A new display key: its secret and its id.
async fn key(app: &E2eTestApp, contest: i32, admin: &str) -> (String, i64) {
    let res = app
        .post_with_token(
            &format!("/api/v1/contests/{contest}/broadcast-keys"),
            &json!({ "label": "Screen", "scope": "display" }),
            admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    (
        res.body["key"].as_str().unwrap().to_string(),
        res.body["broadcast_key"]["id"].as_i64().unwrap(),
    )
}

fn route(contest: i32, name: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/{name}")
}

/// A screen's question, with no sign-in and no key.
async fn hello(s: &Setup, token: Option<&str>) -> (u16, Value) {
    let res = s
        .app
        .post_without_token(
            "/api/v1/p/studio/api/plugins/studio/venue/hello",
            &json!({ "contest_id": s.contest, "token": token,
                     "report": { "width": 1920, "height": 1080, "live": false, "showing": "code" } }),
        )
        .await;
    (res.status, res.body)
}

/// Pairs the screen showing `code` as `name` in the hall; the response.
async fn pair(s: &Setup, code: &str, name: &str) -> crate::common::TestResponse {
    let (key, key_id) = key(&s.app, s.contest, &s.admin).await;
    s.app
        .post_with_token(
            &route(s.contest, "venue/pair"),
            &json!({ "code": code, "name": name, "group": "hall", "key": key, "key_id": key_id }),
            &s.admin,
        )
        .await
}

async fn venue(s: &Setup) -> Value {
    let res = s
        .app
        .get_with_token(&route(s.contest, "venue"), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body
}

#[tokio::test(flavor = "multi_thread")]
async fn a_screen_pairs_by_its_code_and_shows_its_groups_item_or_its_own() {
    let s = setup().await;

    // A new screen gets a secret and a code, and is listed as waiting.
    let (status, first) = hello(&s, None).await;
    assert_eq!(status, 200, "{first}");
    let token = first["token"].as_str().unwrap().to_string();
    let code = first["code"].as_str().unwrap().to_string();
    assert!(first["contest_title"].is_null(), "{first}");
    assert_eq!(code.len(), 7);
    assert!(first["showing"].is_null());
    // Asked again, it is the same screen with the same code.
    let (_, again) = hello(&s, Some(&token)).await;
    assert_eq!(again["id"], first["id"]);
    assert_eq!(again["code"], code.as_str());
    let listed = venue(&s).await;
    assert_eq!(listed["version"], 0);
    assert_eq!(listed["plan"]["groups"][0]["id"], "hall");
    assert_eq!(listed["screens"][0]["code"], code.as_str());

    // A wrong code pairs nothing; the right one, typed loosely, does.
    let res = pair(&s, "000-000", "Left projector").await;
    assert_eq!(res.status, 404, "{}", res.text);
    assert_eq!(res.body["code"], "studio.NO_SUCH_CODE");
    let res = pair(&s, &code.to_lowercase().replace('-', " "), "Left projector").await;
    assert_eq!(res.status, 200, "{}", res.text);
    let id = res.body["id"].as_i64().unwrap();

    // Paired, it picks up its key once, shows its name to be seen by eye,
    // and shows Program until its group shows something else.
    let (_, paired) = hello(&s, Some(&token)).await;
    assert_eq!(paired["name"], "Left projector");
    assert!(paired["code"].is_null());
    assert!(
        paired["key"].as_str().unwrap().starts_with("bk_"),
        "{paired}"
    );
    assert!(paired["identify_ms"].as_i64().unwrap() > 0, "{paired}");
    assert_eq!(paired["showing"], json!({ "kind": "program" }));
    assert_eq!(paired["contest_title"], "Finals");
    let (_, again) = hello(&s, Some(&token)).await;
    assert!(again["key"].is_null(), "{again}");
    let listed = venue(&s).await;
    let row = &listed["screens"][0];
    assert_eq!(row["report"]["width"], 1920);
    assert_eq!(row["key_waiting"], false);
    assert!(row["key_id"].is_i64());

    let mut plan = listed["plan"].clone();
    plan["groups"][0]["item"] =
        json!({ "kind": "shot", "shot": { "scene": "board", "params": {} } });
    let res = s
        .app
        .put_with_token(
            &route(s.contest, "venue"),
            &json!({ "version": 0, "plan": plan }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let (_, hall) = hello(&s, Some(&token)).await;
    assert_eq!(hall["showing"]["shot"]["scene"], "board");

    // Its own slate wins over the group's, stamped with the latest save.
    let res = s
        .app
        .post_with_token(
            &route(s.contest, "slates"),
            &json!({ "name": "Welcome" }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let slate = res.body["id"].as_i64().unwrap();
    let res = s
        .app
        .put_with_token(
            &route(s.contest, &format!("venue/screens/{id}")),
            &json!({ "name": "Left projector", "group": "hall",
                     "item": { "kind": "shot", "shot": { "scene": "slate", "params": { "slate": slate } } } }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let (_, own) = hello(&s, Some(&token)).await;
    assert_eq!(own["showing"]["shot"]["params"]["slate"], slate);
    assert_eq!(own["showing"]["shot"]["params"]["version"], 1);

    // A group the venue doesn't have is refused; a save from an old
    // version too.
    let res = s
        .app
        .put_with_token(
            &route(s.contest, &format!("venue/screens/{id}")),
            &json!({ "name": "Left projector", "group": "nowhere" }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(res.body["code"], "studio.INVALID_VENUE");
    let res = s
        .app
        .put_with_token(
            &route(s.contest, "venue"),
            &json!({ "version": 0, "plan": plan }),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 409, "{}", res.text);

    // Identify shows its name again.
    let res = s
        .app
        .post_with_token(
            &route(s.contest, &format!("venue/screens/{id}/identify")),
            &json!({}),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let (_, shown) = hello(&s, Some(&token)).await;
    assert!(shown["identify_ms"].as_i64().unwrap() > 0, "{shown}");

    // Forgotten, it answers the key to revoke, and the browser is a new
    // waiting screen.
    let res = s
        .app
        .delete_with_token(&route(s.contest, &format!("venue/screens/{id}")), &s.admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(res.body["key_id"].is_i64(), "{}", res.text);
    let (_, fresh) = hello(&s, Some(&token)).await;
    assert_ne!(fresh["token"], token.as_str());
    assert!(fresh["code"].is_string());
}

#[tokio::test(flavor = "multi_thread")]
async fn waiting_screens_are_capped_and_only_staff_reach_the_screens_page() {
    let s = setup().await;
    // No such contest: refused, and nothing is made.
    let res = s
        .app
        .post_without_token(
            "/api/v1/p/studio/api/plugins/studio/venue/hello",
            &json!({ "contest_id": 999_999 }),
        )
        .await;
    assert_eq!(res.status, 404, "{}", res.text);

    // A waiting screen learns nothing of a contest, public or not, until
    // it is paired.
    let hidden = s
        .app
        .create_typed_contest(&s.admin, "Hidden finals", "ioi", false, false)
        .await;
    let res = s
        .app
        .post_without_token(
            "/api/v1/p/studio/api/plugins/studio/venue/hello",
            &json!({ "contest_id": hidden }),
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(res.body["contest_title"].is_null(), "{}", res.text);
    assert!(!res.text.contains("Hidden finals"), "{}", res.text);

    // Past the waiting cap the screen unheard longest makes way, so a
    // real screen still gets a code.
    let (_, first) = hello(&s, None).await;
    for _ in 0..30 {
        let (status, body) = hello(&s, None).await;
        assert_eq!(status, 200, "{body}");
    }
    let listed = venue(&s).await;
    let waiting: Vec<&Value> = listed["screens"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["name"].is_null())
        .collect();
    assert_eq!(waiting.len(), 30);
    assert!(waiting.iter().all(|row| row["id"] != first["id"]));
    // Its browser asks again and gets a new code.
    let (_, fresh) = hello(&s, first["token"].as_str()).await;
    assert_ne!(fresh["id"], first["id"]);
    assert!(fresh["code"].is_string());

    // Clear waiting forgets them all.
    let res = s
        .app
        .post_with_token(
            &route(s.contest, "venue/waiting/clear"),
            &json!({}),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["cleared"], 30);

    // The Screens page's routes are staff's: not a display key's, nor a
    // contestant's.
    let (display, _) = key(&s.app, s.contest, &s.admin).await;
    let res = s
        .app
        .client
        .get(format!("{}{}", s.app.base_url, route(s.contest, "venue")))
        .header("X-Broadcast-Key", &display)
        .send()
        .await
        .unwrap();
    assert!(
        matches!(res.status().as_u16(), 401 | 403),
        "{}",
        res.status()
    );
    let res = s
        .app
        .get_with_token(&route(s.contest, "venue"), &s.contestant)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);

    // A display key reads what an overlay key reads: the show.
    let res = s
        .app
        .client
        .get(format!("{}{}", s.app.base_url, route(s.contest, "show")))
        .header("X-Broadcast-Key", &display)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 200);
}

/// Reports `source` with a display key; the status.
async fn heartbeat(s: &Setup, key: &str, source: &str) -> u16 {
    s.app
        .client
        .post(format!(
            "{}/api/v1/contests/{}/broadcast/heartbeat",
            s.app.base_url, s.contest
        ))
        .header("X-Broadcast-Key", key)
        .json(
            &json!({ "source": source, "kind": "venue", "showing": "board",
                       "show_version": 1, "data_age_ms": 400, "release": "1.2.3" }),
        )
        .send()
        .await
        .unwrap()
        .status()
        .as_u16()
}

/// The host takes a source's name in a small set of characters, so a screen
/// reports under its id: the name staff gave it can hold spaces or Chinese.
/// `venueSource` in the frontend's `venue/api.ts` makes the same name.
#[tokio::test(flavor = "multi_thread")]
async fn a_paired_screen_reports_under_its_id() {
    let s = setup().await;
    let (_, waiting) = hello(&s, None).await;
    let res = pair(&s, waiting["code"].as_str().unwrap(), "左侧 projector").await;
    assert_eq!(res.status, 200, "{}", res.text);
    let id = res.body["id"].as_i64().unwrap();
    let (_, paired) = hello(&s, waiting["token"].as_str()).await;
    assert_eq!(paired["id"], id);
    let key = paired["key"].as_str().unwrap();

    assert_eq!(heartbeat(&s, key, "左侧 projector").await, 400);
    let source = format!("venue@{id}");
    assert_eq!(heartbeat(&s, key, &source).await, 204);
    let res = s
        .app
        .get_with_token(
            &format!("/api/v1/contests/{}/broadcast/sources", s.contest),
            &s.admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["sources"][0]["source"], source.as_str());
    assert_eq!(res.body["sources"][0]["health"], "live");
}
