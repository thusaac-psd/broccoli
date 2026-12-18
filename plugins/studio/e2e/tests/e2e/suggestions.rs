//! The director's suggestions: only a director key posts them, every post is
//! checked, the contest's staff read them, a team is served only while
//! studio's own reading of the relay says its feed is up, a story whose shot
//! went on air is not offered again, and the list goes stale by the server's
//! clock.

use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use crate::common::{E2eTestApp, TestResponse};

fn studio(contest: i32, name: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/{name}")
}

async fn make_key(app: &E2eTestApp, admin: &str, contest: i32, scope: &str) -> String {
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

async fn send(app: &E2eTestApp, method: &str, path: &str, key: &str, body: &Value) -> TestResponse {
    let url = format!("{}{path}", app.base_url);
    let request = match method {
        "POST" => app.client.post(url).json(body),
        _ => app.client.get(url),
    };
    let res = request.header("X-Broadcast-Key", key).send().await.unwrap();
    TestResponse::from_response(res).await
}

/// Runs `sql` on the plugin's tables, as their owner.
async fn as_owner(app: &E2eTestApp, sql: &str) {
    use sea_orm::{DbBackend, FromQueryResult, Statement};

    #[derive(Debug, FromQueryResult)]
    struct Owner {
        tableowner: String,
    }
    let owner = Owner::find_by_statement(Statement::from_string(
        DbBackend::Postgres,
        "SELECT tableowner FROM pg_tables WHERE schemaname = 'plugin_studio' \
         AND tablename = 'studio_suggestion'",
    ))
    .one(&app.db)
    .await
    .unwrap()
    .expect("the plugin created its tables")
    .tableowner;
    app.db
        .execute_unprepared(&format!(
            "BEGIN;
             SET LOCAL ROLE \"{owner}\";
             SET LOCAL search_path TO plugin_studio;
             {sql}
             COMMIT;"
        ))
        .await
        .expect(sql);
}

/// Sets who reads the IOI contest's scoreboard, which decides whether its
/// results are public: `admins_only` holds them.
async fn set_results(app: &E2eTestApp, admin: &str, contest: i32, visibility: &str) {
    let path = format!("/api/v1/contests/{contest}/config/ioi/contest");
    let res = app
        .put_with_token(
            &path,
            &json!({ "config": { "feedback_level": "full", "scoreboard_visibility": visibility } }),
            admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    app.set_enablement(&path, Some(true), admin).await;
}

fn post(list: Value) -> Value {
    json!({
        "engine": "broccoli-studio-engine/0.1.0",
        "made_at_ms": 1,
        "screens": true,
        "list": list,
    })
}

fn first_solve(team: i64) -> Value {
    json!({
        "id": format!("first-solve:{team}:C"),
        "shot": { "scene": "team", "params": { "team": team } },
        "reason": { "key": "first-solve", "team": team, "problem": "C" },
        "stakes": "high",
        "expires_at_seconds": 14_400,
    })
}

fn freeze_soon() -> Value {
    json!({
        "id": "freeze-soon",
        "shot": { "scene": "board", "params": {} },
        "reason": { "key": "freeze-soon", "minutes": 4 },
        "stakes": "filler",
        "expires_at_seconds": 14_400,
    })
}

fn ids(res: &TestResponse) -> Vec<String> {
    res.body["list"]
        .as_array()
        .unwrap_or_else(|| panic!("{}", res.text))
        .iter()
        .map(|each| each["id"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_director_key_posts_checked_suggestions_staff_read_only_showable_fresh_ones() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("director_admin", "pass1234", "admin")
        .await;
    let one = app
        .create_authenticated_user("director_t1", "pass1234")
        .await;
    let two = app
        .create_authenticated_user("director_t2", "pass1234")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    // An hour into a five-hour final, so the suggestions, each good until
    // four hours in, are live.
    app.db
        .execute_unprepared(&format!(
            "UPDATE contest SET start_time = now() - interval '1 hour', \
               end_time = now() + interval '4 hours' WHERE id = {contest}"
        ))
        .await
        .unwrap();
    // A board the public reads as it changes: results are public, so
    // screens may go on air.
    set_results(&app, &admin, contest, "all_contest_viewers").await;
    let problem = app.create_problem(&admin, "Sums").await;
    app.add_problem_to_contest_with_label(contest, problem, "C", &admin)
        .await;
    app.register_for_contest(contest, &one).await;
    app.register_for_contest(contest, &two).await;
    let me = |token: &str| {
        let app = &app;
        let token = token.to_string();
        async move {
            let res = app.get_with_token("/api/v1/auth/me", &token).await;
            res.body["id"].as_i64().unwrap()
        }
    };
    let (t1, t2) = (me(&one).await, me(&two).await);
    let director = make_key(&app, &admin, contest, "director").await;
    let overlay = make_key(&app, &admin, contest, "overlay").await;
    let route = studio(contest, "suggestions");

    // Only a director key posts: the host refuses every other scope.
    let list = post(json!([first_solve(t1), freeze_soon()]));
    let res = send(&app, "POST", &route, &overlay, &list).await;
    assert_eq!(res.status, 403, "{}", res.text);
    assert_eq!(res.body["code"], "PERMISSION_DENIED", "{}", res.text);
    // A person never reaches it, not even the contest's organizer.
    let res = app.post_with_token(&route, &list, &admin).await;
    assert_eq!(res.status, 401, "{}", res.text);

    // A post is taken; the same list again keeps its version.
    let res = send(&app, "POST", &route, &director, &list).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body, json!({ "version": 1, "changed": true }));
    let res = send(&app, "POST", &route, &director, &list).await;
    assert_eq!(res.body, json!({ "version": 1, "changed": false }));

    // Nothing in a post is trusted: a team or problem not in the contest
    // and free text are refused, and leave the list as it was; so is a post past the
    // route's size, by the host.
    let refused = [
        post(json!([first_solve(999_999)])),
        post(json!([{
            "id": "first-solve:x:Z",
            "shot": { "scene": "board", "params": {} },
            "reason": { "key": "waiting", "team": t1, "problem": "Z" },
            "stakes": "normal", "expires_at_seconds": 14_400,
        }])),
        post(json!([{
            "id": "x", "shot": { "scene": "board" },
            "reason": { "key": "anything", "text": "<b>hi</b>" },
            "stakes": "high", "expires_at_seconds": 1,
        }])),
    ];
    for body in refused {
        let res = send(&app, "POST", &route, &director, &body).await;
        assert_eq!(res.status, 400, "{}", res.text);
        assert_eq!(
            res.body["code"], "studio.INVALID_SUGGESTIONS",
            "{}",
            res.text
        );
    }
    // The first refusal is told in the platform log at once; the two after
    // it, within the minute, are counted for the next line.
    {
        use sea_orm::{DbBackend, FromQueryResult, Statement};

        #[derive(Debug, FromQueryResult)]
        struct Refusals {
            held: i64,
            recent: bool,
        }
        let refusals = Refusals::find_by_statement(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "SELECT held, logged_at > now() - interval '1 minute' AS recent \
                   FROM plugin_studio.studio_suggestion_refusal WHERE contest_id = {contest}"
            ),
        ))
        .one(&app.db)
        .await
        .unwrap()
        .expect("the refusals are counted");
        assert_eq!(refusals.held, 2, "{refusals:?}");
        assert!(refusals.recent, "{refusals:?}");
    }
    let large = json!({ "engine": "e", "made_at_ms": 1, "screens": true, "list": [],
                        "padding": "x".repeat(17_000) });
    let res = send(&app, "POST", &route, &director, &large).await;
    assert_eq!(res.status, 413, "{}", res.text);

    // The contest's staff and a desk key read the list, the same one; no
    // other key, contestant or anonymous reader does. With no relay set,
    // every team's card may go on air.
    let res = app.get_with_token(&route, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["stale"], false, "{}", res.text);
    assert_eq!(res.body["version"], 1, "{}", res.text);
    assert_eq!(
        ids(&res),
        [format!("first-solve:{t1}:C"), "freeze-soon".to_string()]
    );
    let staff = res.body.clone();
    let desk = make_key(&app, &admin, contest, "desk").await;
    let res = send(&app, "GET", &route, &desk, &Value::Null).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let strip = |mut body: Value| {
        body.as_object_mut().unwrap().remove("heard_ms_ago");
        body
    };
    assert_eq!(strip(res.body.clone()), strip(staff), "{}", res.text);
    let display = make_key(&app, &admin, contest, "display").await;
    let relay_key = make_key(&app, &admin, contest, "relay").await;
    for key in [&director, &overlay, &display, &relay_key] {
        let res = send(&app, "GET", &route, key, &Value::Null).await;
        assert_eq!(res.status, 403, "{}", res.text);
    }
    let res = app.get_with_token(&route, &one).await;
    assert_eq!(res.status, 403, "{}", res.text);
    let anonymous = app
        .client
        .get(format!("{}{route}", app.base_url))
        .send()
        .await
        .unwrap();
    // An anonymous reader is told of no such contest, as on every route a
    // broadcast key reaches.
    let res = TestResponse::from_response(anonymous).await;
    assert_eq!(res.status, 404, "{}", res.text);

    // The log's export says what was first shown, why, and which engine
    // proposed it; the show's own log holds moves only.
    let res = app
        .get_with_token(&studio(contest, "log/export"), &admin)
        .await;
    let logged = res.body["suggestions"]
        .as_array()
        .unwrap_or_else(|| panic!("{}", res.text));
    assert_eq!(logged.len(), 2, "{}", res.text);
    assert!(
        logged.iter().all(|each| each["action"] == "shown"),
        "{}",
        res.text
    );
    assert_eq!(
        logged[0]["id"],
        format!("first-solve:{t1}:C"),
        "{}",
        res.text
    );
    assert_eq!(logged[0]["reason"]["key"], "first-solve", "{}", res.text);
    assert_eq!(logged[0]["stakes"], "high", "{}", res.text);
    assert_eq!(
        logged[0]["engine"], "broccoli-studio-engine/0.1.0",
        "{}",
        res.text
    );
    let res = app.get_with_token(&studio(contest, "log"), &admin).await;
    assert_eq!(res.body["entries"], json!([]), "{}", res.text);

    // With a relay set, a team is served only on a fresh report that its
    // feed is up: before the relay's first report, none is.
    let res = app
        .put_with_token(
            &studio(contest, "feeds"),
            &json!({ "relay_url": "http://10.0.0.2:8889" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let relay = make_key(&app, &admin, contest, "relay").await;
    let res = send(
        &app,
        "GET",
        &studio(contest, "relay/config"),
        &relay,
        &Value::Null,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let report = res.body["report_path"].as_str().unwrap().to_string();
    let res = app.get_with_token(&route, &admin).await;
    assert_eq!(ids(&res), ["freeze-soon"], "{}", res.text);

    let feed = |team: i64, kind: &str, ready: bool| {
        json!({ "path": format!("c{contest}/u{team}/{kind}"), "ready": ready,
                "readers": 0, "bytes_received": 1000 })
    };
    let feeds = json!({ "feeds": [
        feed(t1, "cam", true), feed(t1, "screen", true),
        feed(t2, "cam", true), feed(t2, "screen", false),
    ] });
    let res = app.post_without_token(&report, &feeds).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app.get_with_token(&route, &admin).await;
    assert_eq!(
        ids(&res),
        [format!("first-solve:{t1}:C"), "freeze-soon".to_string()]
    );

    // Auto-cut takes the same reading: a team whose screen is down is not
    // cut to while screens may go on air, whatever the console believes.
    // The board is on air, which auto-cut cuts away from.
    let board = json!({ "scene": "board", "params": {} });
    let res = app
        .post_with_token(
            &studio(contest, "preview"),
            &json!({ "version": 0, "shot": board }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .post_with_token(&studio(contest, "take"), &json!({ "version": 1 }), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let version = res.body["version"].as_i64().unwrap();
    // The standings went on air since the freeze was first suggested: that
    // story is told, so no reader is offered it again.
    let res = app.get_with_token(&route, &admin).await;
    assert_eq!(ids(&res), [format!("first-solve:{t1}:C")], "{}", res.text);
    // A minute later, as far as the show's quiet rules go.
    as_owner(
        &app,
        "UPDATE studio_show SET on_air_at_ms = on_air_at_ms - 60000, \
           manual_at_ms = manual_at_ms - 60000;",
    )
    .await;
    let res = app
        .post_with_token(
            &studio(contest, "auto/on"),
            &json!({ "version": version, "console": "a" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let cut = |team: i64, version: i64| {
        json!({
            "version": version, "console": "a", "screens": true,
            "shot": { "scene": "team", "params": { "team": team } },
            "why": { "key": "first-solve", "team": team, "problem": "C" },
        })
    };
    let res = app
        .post_with_token(&studio(contest, "auto/cut"), &cut(t2, version + 1), &admin)
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "studio.AUTO_WAITS", "{}", res.text);
    let res = app
        .post_with_token(&studio(contest, "auto/cut"), &cut(t1, version + 1), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(
        res.body["program"]["params"].get("view").is_none(),
        "{}",
        res.text
    );
    // Cut to by Auto, the first solve is told too.
    let res = app.get_with_token(&route, &admin).await;
    assert!(ids(&res).is_empty(), "{}", res.text);

    // Once results are held, the console's word puts no screen on air: the
    // cut to the team whose screen is down plays its webcam.
    set_results(&app, &admin, contest, "admins_only").await;
    let quiet = "UPDATE studio_show SET on_air_at_ms = on_air_at_ms - 60000, \
                   manual_at_ms = manual_at_ms - 60000;";
    as_owner(&app, quiet).await;
    let res = app
        .post_with_token(&studio(contest, "auto/cut"), &cut(t2, version + 2), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["program"]["params"]["view"], "cam", "{}", res.text);
    // Staff letting screens on air while results are held puts them back:
    // the team's screen is down, so auto-cut waits again.
    let switch = studio(contest, "feeds/screens-while-held");
    let res = app
        .put_with_token(&switch, &json!({ "on": true }), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .post_with_token(&studio(contest, "auto/cut"), &cut(t2, version + 3), &admin)
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert!(res.text.contains("not known to be up"), "{}", res.text);
    let res = app
        .put_with_token(&switch, &json!({ "on": false }), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    set_results(&app, &admin, contest, "all_contest_viewers").await;

    // A new story of the team is served while the relay's report is fresh.
    let solve = json!({
        "id": format!("solve:{t1}:C"),
        "shot": { "scene": "team", "params": { "team": t1 } },
        "reason": { "key": "solve", "team": t1, "problem": "C", "misses": 0 },
        "stakes": "normal",
        "expires_at_seconds": 14_400,
    });
    let res = send(&app, "POST", &route, &director, &post(json!([solve]))).await;
    assert_eq!(res.body, json!({ "version": 2, "changed": true }));
    let res = app.get_with_token(&route, &admin).await;
    assert_eq!(ids(&res), [format!("solve:{t1}:C")], "{}", res.text);

    // A report older than three of the relay's says nothing: no team is
    // served, and auto-cut waits.
    as_owner(
        &app,
        "UPDATE studio_feed SET relay_seen_at = now() - interval '7 seconds';",
    )
    .await;
    let res = app.get_with_token(&route, &admin).await;
    assert!(ids(&res).is_empty(), "{}", res.text);

    // Without a post for three heartbeats, by the server's clock, the list is
    // stale: readers get none, and are told so.
    as_owner(
        &app,
        "UPDATE studio_suggestion SET received_at = now() - interval '7 seconds';",
    )
    .await;
    let res = app.get_with_token(&route, &admin).await;
    assert_eq!(res.body["stale"], true, "{}", res.text);
    assert!(ids(&res).is_empty(), "{}", res.text);

    // A changed list takes the next version and logs what went.
    let res = send(
        &app,
        "POST",
        &route,
        &director,
        &post(json!([freeze_soon()])),
    )
    .await;
    assert_eq!(res.body, json!({ "version": 3, "changed": true }));
    let res = app
        .get_with_token(&studio(contest, "log/export"), &admin)
        .await;
    let gone: Vec<(&Value, &Value)> = res.body["suggestions"]
        .as_array()
        .unwrap_or_else(|| panic!("{}", res.text))
        .iter()
        .filter(|each| each["action"] != "shown")
        .map(|each| (&each["action"], &each["id"]))
        .collect();
    assert_eq!(
        gone,
        [
            (&json!("dropped"), &json!(format!("first-solve:{t1}:C"))),
            (&json!("dropped"), &json!("freeze-soon")),
            (&json!("dropped"), &json!(format!("solve:{t1}:C"))),
        ],
        "{}",
        res.text
    );
}
