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

pub(crate) async fn make_key(app: &E2eTestApp, admin: &str, contest: i32, scope: &str) -> String {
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

pub(crate) async fn send(
    app: &E2eTestApp,
    method: &str,
    path: &str,
    key: &str,
    body: &Value,
) -> TestResponse {
    let url = format!("{}{path}", app.base_url);
    let request = match method {
        "POST" => app.client.post(url).json(body),
        _ => app.client.get(url),
    };
    let res = request.header("X-Broadcast-Key", key).send().await.unwrap();
    TestResponse::from_response(res).await
}

/// Runs `sql` on the plugin's tables, as their owner.
pub(crate) async fn as_owner(app: &E2eTestApp, sql: &str) {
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
pub(crate) async fn set_results(app: &E2eTestApp, admin: &str, contest: i32, visibility: &str) {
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

pub(crate) fn post(list: Value) -> Value {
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
    assert_eq!(
        res.body,
        json!({ "version": 1, "changed": true, "auto": null })
    );
    let res = send(&app, "POST", &route, &director, &list).await;
    assert_eq!(
        res.body,
        json!({ "version": 1, "changed": false, "auto": null })
    );

    // A story of a team or problem no longer in the contest goes alone: the
    // list stands as it was.
    let list_with_strays = post(json!([
        first_solve(999_999),
        first_solve(t1),
        {
            "id": "waiting:Z",
            "shot": { "scene": "board", "params": {} },
            "reason": { "key": "waiting", "team": t1, "problem": "Z" },
            "stakes": "normal", "expires_at_seconds": 14_400,
        },
        freeze_soon(),
    ]));
    let res = send(&app, "POST", &route, &director, &list_with_strays).await;
    assert_eq!(
        res.body,
        json!({ "version": 1, "changed": false, "auto": null }),
        "{}",
        res.text
    );

    // Nothing in a post is trusted: free text and a malformed list are
    // refused, and leave the list as it was; so is a post past the route's
    // size, by the host.
    let refused = [
        post(json!([{
            "id": "two words",
            "shot": { "scene": "board", "params": {} },
            "reason": { "key": "waiting", "team": t1, "problem": "C" },
            "stakes": "normal", "expires_at_seconds": 14_400,
        }])),
        post(json!([first_solve(t1), first_solve(t1)])),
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
    let feeds = json!({ "now_ms": 0, "feeds": [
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

    // A new story of the team is served while the relay's report is fresh.
    let solve = json!({
        "id": format!("solve:{t1}:C"),
        "shot": { "scene": "team", "params": { "team": t1 } },
        "reason": { "key": "solve", "team": t1, "problem": "C", "misses": 0 },
        "stakes": "normal",
        "expires_at_seconds": 14_400,
    });
    let res = send(&app, "POST", &route, &director, &post(json!([solve]))).await;
    assert_eq!(
        res.body,
        json!({ "version": 2, "changed": true, "auto": null })
    );
    let res = app.get_with_token(&route, &admin).await;
    assert_eq!(ids(&res), [format!("solve:{t1}:C")], "{}", res.text);

    // A report older than three of the relay's says nothing: no team is
    // served, and Auto waits.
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
    assert_eq!(
        res.body,
        json!({ "version": 3, "changed": true, "auto": null })
    );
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

/// Runs `sql` on the plugin's tables and the show's times moved back
/// `seconds`: what is on air, the last move by hand and when Auto turned
/// on, as if that long had passed.
pub(crate) async fn later(app: &E2eTestApp, seconds: i64) {
    let ms = seconds * 1000;
    as_owner(
        app,
        &format!(
            "UPDATE studio_show SET on_air_at_ms = on_air_at_ms - {ms}, \
               manual_at_ms = manual_at_ms - {ms}, \
               auto = jsonb_set(jsonb_set(auto, '{{driver,on_at_ms}}', \
                 to_jsonb((auto->'driver'->>'on_at_ms')::bigint - {ms})), \
                 '{{shown}}', COALESCE((SELECT jsonb_agg(jsonb_set(r, '{{at_ms}}', \
                   to_jsonb((r->>'at_ms')::bigint - {ms}))) \
                   FROM jsonb_array_elements(auto->'shown') r), '[]'::jsonb)) \
             WHERE auto->'driver' IS NOT NULL AND auto->'driver' <> 'null'::jsonb;"
        ),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_cuts_on_the_server_as_suggestions_are_posted_by_its_own_reading_of_the_feeds() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("auto_admin", "pass1234", "admin")
        .await;
    let one = app.create_authenticated_user("auto_t1", "pass1234").await;
    let two = app.create_authenticated_user("auto_t2", "pass1234").await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    app.db
        .execute_unprepared(&format!(
            "UPDATE contest SET start_time = now() - interval '1 hour', \
               end_time = now() + interval '4 hours' WHERE id = {contest}"
        ))
        .await
        .unwrap();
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
    let route = studio(contest, "suggestions");
    let show_route = studio(contest, "show");
    let show = || app.get_with_token(&show_route, &admin);

    // A relay that reports both teams' webcams up, and only team 1's screen.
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
    let report = res.body["report_path"].as_str().unwrap().to_string();
    let report_feeds = || {
        let feed = |team: i64, kind: &str, ready: bool| {
            json!({ "path": format!("c{contest}/u{team}/{kind}"), "ready": ready,
                    "readers": 0, "bytes_received": 1000 })
        };
        let feeds = json!({ "now_ms": 0, "feeds": [
            feed(t1, "cam", true), feed(t1, "screen", true),
            feed(t2, "cam", true), feed(t2, "screen", false),
        ] });
        let app = &app;
        let report = report.clone();
        async move {
            let res = app.post_without_token(&report, &feeds).await;
            assert_eq!(res.status, 200, "{}", res.text);
        }
    };
    report_feeds().await;

    // The standings on air, by hand, and Auto turned on from a console.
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
    let res = app
        .post_with_token(
            &studio(contest, "auto/on"),
            &json!({ "version": 2 }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    // Within 20 s of the take by hand, a post makes no move.
    let list = post(json!([first_solve(t2), first_solve(t1)]));
    let res = send(&app, "POST", &route, &director, &list).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["auto"], Value::Null, "{}", res.text);
    // The overlay reads whose feeds Auto cuts to then, and nothing more of it.
    let overlay = make_key(&app, &admin, contest, "overlay").await;
    let next = || async {
        let res = send(&app, "GET", &show_route, &overlay, &Value::Null).await;
        assert!(res.body.get("auto").is_none(), "{}", res.text);
        res.body["next"].clone()
    };
    assert_eq!(next().await, json!({ "scene": "team", "teams": [t1] }));

    // After it, the post cuts. The list names team 2 first, but studio's
    // own reading has team 2's screen down: Auto cuts to team 1, whatever
    // the post says.
    later(&app, 30).await;
    let res = send(&app, "POST", &route, &director, &list).await;
    assert_eq!(res.body["auto"], "auto-cut", "{}", res.text);
    let res = show().await;
    assert_eq!(res.body["program"]["params"]["team"], t1, "{}", res.text);
    assert!(
        res.body["program"]["params"].get("view").is_none(),
        "{}",
        res.text
    );
    // On air, it is not next any more, and team 2's screen is still down.
    assert_eq!(next().await, Value::Null);
    let res = app
        .get_with_token(&studio(contest, "log?limit=1"), &admin)
        .await;
    assert_eq!(res.body["entries"][0]["action"], "auto-cut", "{}", res.text);
    assert_eq!(
        res.body["entries"][0]["by"], "auto:auto_admin",
        "{}",
        res.text
    );
    assert_eq!(
        res.body["entries"][0]["note"]["why"]["key"], "first-solve",
        "{}",
        res.text
    );
    // Cut to by Auto, the story is told: no reader is served it again.
    let res = app.get_with_token(&route, &admin).await;
    assert!(ids(&res).is_empty(), "{}", res.text);

    // Results held, with staff letting screens on air: team 2's screen is
    // down, so team 2 is not cut to.
    set_results(&app, &admin, contest, "admins_only").await;
    let switch = studio(contest, "feeds/screens-while-held");
    let res = app
        .put_with_token(&switch, &json!({ "on": true }), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    later(&app, 10).await;
    report_feeds().await;
    let res = send(&app, "POST", &route, &director, &list).await;
    assert_eq!(res.body["auto"], Value::Null, "{}", res.text);
    // Screens kept off air while results are held: team 2's webcam plays.
    let res = app
        .put_with_token(&switch, &json!({ "on": false }), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = send(&app, "POST", &route, &director, &list).await;
    assert_eq!(res.body["auto"], "auto-cut", "{}", res.text);
    let res = show().await;
    assert_eq!(res.body["program"]["params"]["team"], t2, "{}", res.text);
    assert_eq!(res.body["program"]["params"]["view"], "cam", "{}", res.text);
    set_results(&app, &admin, contest, "all_contest_viewers").await;

    // A minute on a high story's shot, Auto goes back to the standings. Its
    // own way back tells no story: the freeze, which shows the standings,
    // is still served after it.
    later(&app, 61).await;
    report_feeds().await;
    let list = post(json!([first_solve(t2), first_solve(t1), freeze_soon()]));
    let res = send(&app, "POST", &route, &director, &list).await;
    assert_eq!(res.body["auto"], "auto-return", "{}", res.text);
    let res = show().await;
    assert_eq!(res.body["program"], board, "{}", res.text);
    let res = app.get_with_token(&route, &admin).await;
    assert_eq!(ids(&res), ["freeze-soon"], "{}", res.text);

    // A pin holds the standings: a new high story of team 1 waits until
    // the pin is let go.
    let solve = json!({
        "id": format!("solve:{t1}:C"),
        "shot": { "scene": "team", "params": { "team": t1 } },
        "reason": { "key": "solve", "team": t1, "problem": "C", "misses": 0 },
        "stakes": "high",
        "expires_at_seconds": 14_400,
    });
    let list = post(json!([solve, freeze_soon()]));
    let version = show().await.body["version"].as_i64().unwrap();
    let pause_route = studio(contest, "auto/pause");
    let pin = |version: i64, paused: bool| {
        let body = json!({ "version": version, "paused": paused });
        let (app, route, admin) = (&app, &pause_route, &admin);
        async move { app.post_with_token(route, &body, admin).await }
    };
    let res = pin(version, true).await;
    assert_eq!(res.status, 200, "{}", res.text);
    later(&app, 120).await;
    report_feeds().await;
    let res = send(&app, "POST", &route, &director, &list).await;
    assert_eq!(res.body["auto"], Value::Null, "{}", res.text);
    let res = pin(version + 1, false).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = send(&app, "POST", &route, &director, &list).await;
    assert_eq!(res.body["auto"], "auto-cut", "{}", res.text);

    // A minute with no post: the next post finds Auto off, logs it once,
    // and does not turn it on again.
    as_owner(
        &app,
        "UPDATE studio_suggestion SET received_at = now() - interval '61 seconds';",
    )
    .await;
    later(&app, 61).await;
    let res = send(&app, "POST", &route, &director, &list).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["auto"], Value::Null, "{}", res.text);
    let res = show().await;
    assert!(res.body["auto"]["driver"].is_null(), "{}", res.text);
    assert_eq!(res.body["auto"]["last"]["reason"], "lapsed", "{}", res.text);
    let res = send(&app, "POST", &route, &director, &list).await;
    assert_eq!(res.body["auto"], Value::Null, "{}", res.text);
    let res = app
        .get_with_token(&studio(contest, "log?limit=5"), &admin)
        .await;
    let lapsed = res.body["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|each| each["action"] == "auto-lapsed")
        .count();
    assert_eq!(lapsed, 1, "{}", res.text);
}
