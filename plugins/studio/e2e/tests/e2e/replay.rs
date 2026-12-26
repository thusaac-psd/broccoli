//! Replays on the server: Auto's high story made by a verdict is offered
//! for a replay while the relay records webcams and the team's webcam was
//! up through it; a replay is readied and taken only while offered; the
//! first overlay to report its end puts back what it replaced, and the
//! server ends one no overlay ends. A verdict given while the results were
//! held is never offered.

use serde_json::{Value, json};

use crate::common::E2eTestApp;
use crate::suggestions::{as_owner, later, make_key, post, send, set_results};

fn studio(contest: i32, name: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/{name}")
}

/// Now, epoch milliseconds: the test runs on the server's machine.
fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn first_solve(team: i64, verdict_at_ms: i64) -> Value {
    json!({
        "id": format!("first-solve:{team}:C"),
        "shot": { "scene": "team", "params": { "team": team } },
        "reason": { "key": "first-solve", "team": team, "problem": "C" },
        "stakes": "high",
        "expires_at_seconds": 14_400,
        "verdict_at_ms": verdict_at_ms,
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_high_story_on_air_is_replayed_while_it_can_play_and_ends_back_on_it() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("replay_admin", "pass1234", "admin")
        .await;
    let one = app.create_authenticated_user("replay_t1", "pass1234").await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    {
        use sea_orm::ConnectionTrait;
        app.db
            .execute_unprepared(&format!(
                "UPDATE contest SET start_time = now() - interval '1 hour', \
                   end_time = now() + interval '4 hours' WHERE id = {contest}"
            ))
            .await
            .unwrap();
    }
    set_results(&app, &admin, contest, "all_contest_viewers").await;
    let problem = app.create_problem(&admin, "Sums").await;
    app.add_problem_to_contest_with_label(contest, problem, "C", &admin)
        .await;
    app.register_for_contest(contest, &one).await;
    let t1 = app.get_with_token("/api/v1/auth/me", &one).await.body["id"]
        .as_i64()
        .unwrap();
    let director = make_key(&app, &admin, contest, "director").await;
    let overlay = make_key(&app, &admin, contest, "overlay").await;
    let show_route = studio(contest, "show");
    let show = || app.get_with_token(&show_route, &admin);

    // A relay that records the replays (the default once it is set) and
    // reports team 1's webcam up for a minute.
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
    let auth = res.body["auth_path"].as_str().unwrap().to_string();
    let report_cam = |ready: bool, ready_secs: f64| {
        let feed = |kind: &str| {
            json!({ "path": format!("c{contest}/u{t1}/{kind}"), "ready": ready,
                    "readers": 0, "bytes_received": 1000, "ready_secs": ready_secs })
        };
        let body = json!({ "now_ms": 0, "feeds": [feed("cam"), feed("screen")] });
        let app = &app;
        let report = report.clone();
        async move {
            let res = app.post_without_token(&report, &body).await;
            assert_eq!(res.status, 200, "{}", res.text);
            assert_eq!(res.body["record"]["webcams"], true, "{}", res.text);
        }
    };
    report_cam(true, 60.0).await;

    // A verdict time ahead of the server's clock refuses the post: it would
    // place a clip. One an hour old, news still after a long pause, goes with
    // its story kept.
    for (odd, status) in [(now_ms() - 3_600_000, 200), (now_ms() + 60_000, 400)] {
        let list = post(json!([first_solve(t1, odd)]));
        let res = send(
            &app,
            "POST",
            &studio(contest, "suggestions"),
            &director,
            &list,
        )
        .await;
        assert_eq!(res.status, status, "{}", res.text);
        assert_eq!(show().await.body["replay_unoffered"], "no-story");
    }

    // The standings on air, Auto on, and past the quiet after the take.
    let res = app
        .post_with_token(
            &studio(contest, "preview"),
            &json!({ "version": 0, "shot": { "scene": "board", "params": {} } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    for (route, version) in [("take", 1), ("auto/on", 2)] {
        let res = app
            .post_with_token(
                &studio(contest, route),
                &json!({ "version": version }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
    }
    later(&app, 30).await;

    // No story has gone on air: the console says so.
    assert_eq!(show().await.body["replay_unoffered"], "no-story");

    // Auto cuts to the first solve, whose verdict came 2 s ago.
    let verdict = now_ms() - 2_000;
    let list = post(json!([first_solve(t1, verdict)]));
    let res = send(
        &app,
        "POST",
        &studio(contest, "suggestions"),
        &director,
        &list,
    )
    .await;
    assert_eq!(res.body["auto"], "auto-cut", "{}", res.text);
    let res = show().await;
    let story_on_air_at = res.body["on_air_at_ms"].as_i64().unwrap();
    assert_eq!(res.body["aired"]["team"], t1, "{}", res.text);
    assert_eq!(res.body["aired"]["verdict_at_ms"], verdict, "{}", res.text);
    let offer = &res.body["replay_offer"];
    assert_eq!(offer["team"], t1, "{}", res.text);
    assert_eq!(offer["verdict_at_ms"], verdict, "{}", res.text);
    assert_eq!(res.body["replay_unoffered"], Value::Null, "{}", res.text);
    let ready_in = offer["ready_in_ms"].as_i64().unwrap();
    assert!((1..=6_000).contains(&ready_in), "{}", res.text);
    // An overlay reads no offer.
    let res = send(&app, "GET", &show_route, &overlay, &Value::Null).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(res.body.get("replay_offer").is_none(), "{}", res.text);
    assert!(res.body.get("replay_unoffered").is_none(), "{}", res.text);

    // A replay of another verdict is not offered; the one offered readies.
    let replay = |verdict: i64| json!({ "scene": "replay", "params": { "team": t1, "verdict_at_ms": verdict } });
    let version = show().await.body["version"].as_i64().unwrap();
    let res = app
        .post_with_token(
            &studio(contest, "preview"),
            &json!({ "version": version, "shot": replay(verdict - 60_000) }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "studio.REPLAY_EXPIRED", "{}", res.text);
    let res = app
        .post_with_token(
            &studio(contest, "preview"),
            &json!({ "version": version, "shot": replay(verdict) }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let take_route = studio(contest, "take");
    let take = |version: i64| {
        let (app, route, admin) = (&app, &take_route, &admin);
        async move {
            app.post_with_token(route, &json!({ "version": version }), admin)
                .await
        }
    };
    let res = take(version + 1).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["program"]["scene"], "replay", "{}", res.text);
    let replay_at = res.body["replay"]["at_ms"].as_i64().unwrap();
    assert_eq!(res.body["replay"]["back"]["params"]["team"], t1);
    // The overlay gets its token for the replay on air.
    let res = send(
        &app,
        "GET",
        &studio(contest, "replay/token"),
        &overlay,
        &Value::Null,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body["path"],
        format!("c{contest}/u{t1}/cam"),
        "{}",
        res.text
    );
    // The token plays the relay's last ten minutes by the relay's own clock,
    // however far that is from the server's.
    let token = res.body["token"].as_str().unwrap();
    for ahead_ms in [-3_600_000, 0, 3_600_000] {
        let relay_now = now_ms() + ahead_ms;
        let res = app
            .post_without_token(&report, &json!({ "now_ms": relay_now, "feeds": [] }))
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        for (minutes_ago, status) in [(9, 200), (20, 403)] {
            let start = chrono::DateTime::from_timestamp_millis(relay_now - minutes_ago * 60_000)
                .unwrap()
                .format("%Y-%m-%dT%H:%M:%S%.3fZ");
            let ask = json!({
                "action": "playback", "path": format!("c{contest}/u{t1}/cam"),
                "token": token, "password": "",
                "query": format!("start={start}&duration=10"),
            });
            let res = app.post_without_token(&auth, &ask).await;
            assert_eq!(res.status, status, "{ahead_ms} {minutes_ago}: {}", res.text);
        }
    }
    report_cam(true, 60.0).await;

    // Only an overlay key reports the end; staff undo instead.
    let end = |at_ms: i64| json!({ "at_ms": at_ms });
    let res = app
        .post_with_token(&studio(contest, "replay/end"), &end(replay_at), &admin)
        .await;
    assert!(res.status == 401 || res.status == 403, "{}", res.text);
    // Another replay's end changes nothing; this one's puts the story back
    // as it was, once.
    let route = studio(contest, "replay/end");
    let res = send(&app, "POST", &route, &overlay, &end(replay_at - 1)).await;
    assert_eq!(res.body["ended"], false, "{}", res.text);
    let res = send(&app, "POST", &route, &overlay, &end(replay_at)).await;
    assert_eq!(res.body["ended"], true, "{}", res.text);
    let res = send(&app, "POST", &route, &overlay, &end(replay_at)).await;
    assert_eq!(res.body["ended"], false, "{}", res.text);
    let res = show().await;
    assert_eq!(res.body["program"]["params"]["team"], t1, "{}", res.text);
    assert_eq!(res.body["on_air_at_ms"], story_on_air_at, "{}", res.text);
    assert_eq!(res.body["replay"], Value::Null, "{}", res.text);

    // Taken again and never reported, the server ends it once its clip was
    // recorded and has run its length.
    let version = res.body["version"].as_i64().unwrap();
    let res = take(version).await;
    assert_eq!(res.body["program"]["scene"], "replay", "{}", res.text);
    as_owner(
        &app,
        "UPDATE studio_show SET replay = jsonb_set(replay, '{at_ms}', \
             to_jsonb((replay->>'at_ms')::bigint - 40000)), \
           program = jsonb_set(program, '{params,verdict_at_ms}', \
             to_jsonb((program->'params'->>'verdict_at_ms')::bigint - 40000));",
    )
    .await;
    let res = show().await;
    assert_eq!(res.body["program"]["scene"], "team", "{}", res.text);
    assert_eq!(res.body["program"]["params"]["team"], t1, "{}", res.text);
    let res = app.get_with_token(&studio(contest, "log"), &admin).await;
    let ends: Vec<&str> = res.body["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["action"] == "replay-end")
        .map(|entry| entry["by"].as_str().unwrap())
        .collect();
    // Newest first: the server's end, then the overlay's.
    assert_eq!(ends, ["", "overlay"], "{}", res.text);

    // The webcam dropped and came back: what it missed is not offered.
    report_cam(true, 1.0).await;
    let res = show().await;
    assert_eq!(res.body["replay_offer"], Value::Null, "{}", res.text);
    assert_eq!(res.body["replay_unoffered"], "feed-dropped", "{}", res.text);
    report_cam(true, 60.0).await;
    assert_eq!(show().await.body["replay_offer"]["team"], t1);

    // Once a post finds the results held, a verdict given before is never
    // offered, nor taken from preview, even once the results are out.
    let version = show().await.body["version"].as_i64().unwrap();
    let res = app
        .post_with_token(
            &studio(contest, "preview"),
            &json!({ "version": version, "shot": replay(verdict) }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    set_results(&app, &admin, contest, "admins_only").await;
    let res = send(
        &app,
        "POST",
        &studio(contest, "suggestions"),
        &director,
        &list,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    set_results(&app, &admin, contest, "all_contest_viewers").await;
    let res = show().await;
    assert_eq!(res.body["replay_offer"], Value::Null, "{}", res.text);
    assert_eq!(res.body["replay_unoffered"], "results-held", "{}", res.text);
    let res = take(version + 1).await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "studio.NO_REPLAY", "{}", res.text);
}

/// Sets contest `contest`'s type as the database holds it: none reads the
/// results hold as unknown.
async fn set_type(app: &E2eTestApp, contest: i32, contest_type: Option<&str>) {
    use sea_orm::ConnectionTrait;
    let value = contest_type.map_or("NULL".to_string(), |t| format!("'{t}'"));
    app.db
        .execute_unprepared(&format!(
            "UPDATE contest SET contest_type = {value} WHERE id = {contest}"
        ))
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_verdict_between_a_held_post_and_the_first_open_one_is_never_replayed() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("unknown_admin", "pass1234", "admin")
        .await;
    let one = app
        .create_authenticated_user("unknown_t1", "pass1234")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    {
        use sea_orm::ConnectionTrait;
        app.db
            .execute_unprepared(&format!(
                "UPDATE contest SET start_time = now() - interval '1 hour', \
                   end_time = now() + interval '4 hours' WHERE id = {contest}"
            ))
            .await
            .unwrap();
    }
    set_results(&app, &admin, contest, "all_contest_viewers").await;
    let problem = app.create_problem(&admin, "Sums").await;
    app.add_problem_to_contest_with_label(contest, problem, "C", &admin)
        .await;
    app.register_for_contest(contest, &one).await;
    let t1 = app.get_with_token("/api/v1/auth/me", &one).await.body["id"]
        .as_i64()
        .unwrap();
    let director = make_key(&app, &admin, contest, "director").await;
    let show_route = studio(contest, "show");
    let show = || app.get_with_token(&show_route, &admin);

    // A relay that records webcams, team 1's up for a minute.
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
    let feed = |kind: &str| {
        json!({ "path": format!("c{contest}/u{t1}/{kind}"), "ready": true,
                "readers": 0, "bytes_received": 1000, "ready_secs": 60.0 })
    };
    let res = app
        .post_without_token(
            &report,
            &json!({ "now_ms": 0, "feeds": [feed("cam"), feed("screen")] }),
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    // The standings on air, Auto on, and past the quiet after the take.
    let res = app
        .post_with_token(
            &studio(contest, "preview"),
            &json!({ "version": 0, "shot": { "scene": "board", "params": {} } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    for (route, version) in [("take", 1), ("auto/on", 2)] {
        let res = app
            .post_with_token(
                &studio(contest, route),
                &json!({ "version": version }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
    }
    later(&app, 30).await;
    let suggest = |list: Value| {
        let (app, route, director) = (&app, studio(contest, "suggestions"), &director);
        async move {
            let res = send(app, "POST", &route, director, &list).await;
            assert_eq!(res.status, 200, "{}", res.text);
            res
        }
    };

    // A post finds the results held; then the contest's type cannot tell,
    // and a verdict comes while it cannot: nothing is offered.
    set_results(&app, &admin, contest, "admins_only").await;
    suggest(post(json!([]))).await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    set_type(&app, contest, None).await;
    let verdict = now_ms();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let res = suggest(post(json!([first_solve(t1, verdict)]))).await;
    assert_eq!(res.body["auto"], "auto-cut", "{}", res.text);
    let res = show().await;
    assert_eq!(res.body["aired"]["verdict_at_ms"], verdict, "{}", res.text);
    assert_eq!(res.body["replay_offer"], Value::Null, "{}", res.text);
    assert_eq!(
        res.body["replay_unoffered"], "results-unknown",
        "{}",
        res.text
    );

    // The results are known open again: the hold ended somewhere in the
    // unknown stretch, so the verdict counts as held.
    set_type(&app, contest, Some("ioi")).await;
    set_results(&app, &admin, contest, "all_contest_viewers").await;
    suggest(post(json!([first_solve(t1, verdict)]))).await;
    let res = show().await;
    assert_eq!(res.body["replay_offer"], Value::Null, "{}", res.text);
    assert_eq!(res.body["replay_unoffered"], "results-held", "{}", res.text);
}
