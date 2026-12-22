//! On-demand feeds: which machines send which feeds at full rate, as the
//! relay's order hub reads it, from the show, the director's list, what a
//! console looks at, and recording.

use std::time::Duration;

use serde_json::{Value, json};

use crate::common::E2eTestApp;
use crate::suggestions::{as_owner, make_key, post, send};

fn studio(contest: i32, name: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/{name}")
}

const ENROL: &str = "/api/v1/p/studio/api/plugins/studio/capture/enrol";

fn report(extra: Value) -> Value {
    let mut report = json!({
        "cameras": ["HD Webcam"], "screen": true,
        "cam_running": true, "screen_running": true,
        "restarts": 0, "version": "0.1.0",
    });
    report
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    report
}

/// The `full` of the machine capturing team `user` in a warm set.
fn full(set: &Value, user: i64) -> (bool, bool) {
    let machine = set["machines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["user_id"] == user)
        .unwrap_or_else(|| panic!("no machine for {user} in {set}"));
    (
        machine["full"]["cam"].as_bool().unwrap(),
        machine["full"]["screen"].as_bool().unwrap(),
    )
}

/// The teams a warm set names, with why.
fn warm(set: &Value) -> Vec<(i64, String)> {
    set["teams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["user_id"].as_i64().unwrap(),
                t["why"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_feed_goes_full_only_while_it_is_recorded_or_may_be_shown_soon() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("warm_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let names = ["warm_a", "warm_b", "warm_c"];
    for name in names {
        let token = app.create_authenticated_user(name, "pass1234").await;
        app.register_for_contest(contest, &token).await;
    }
    let res = app
        .put_with_token(
            &studio(contest, "feeds"),
            &json!({ "relay_url": "http://10.0.0.5:8889" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    // Recording off, so only what may be shown goes full.
    let res = app
        .put_with_token(
            &studio(contest, "recording"),
            &json!({ "mode": "off", "retention_days": 30 }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    // Three machines, one per team.
    let res = app
        .post_with_token(&studio(contest, "capture/code"), &json!({}), &admin)
        .await;
    let code = res.body["code"].as_str().unwrap().to_string();
    let view = res.body.clone();
    let id_of = |name: &str| {
        view["teams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["username"] == name)
            .unwrap()["user_id"]
            .as_i64()
            .unwrap()
    };
    let (a, b, c) = (id_of("warm_a"), id_of("warm_b"), id_of("warm_c"));
    let (mut secrets, mut machines) = (Vec::new(), Vec::new());
    for (i, user) in [a, b, c].into_iter().enumerate() {
        let res = app
            .post_without_token(
                ENROL,
                &json!({ "code": code, "hostname": format!("lab-0{i}") }),
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let secret = res.body["secret"].as_str().unwrap().to_string();
        let res = app
            .get_with_token(&studio(contest, "capture"), &admin)
            .await;
        let agent = res.body["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["hostname"] == format!("lab-0{i}"))
            .unwrap()["id"]
            .as_i64()
            .unwrap();
        let res = app
            .put_with_token(
                &studio(contest, &format!("capture/agents/{agent}")),
                &json!({ "user_id": user, "stopped": false }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        secrets.push(secret);
        machines.push(agent);
    }
    let beat = |secret: String, extra: Value| {
        let app = &app;
        async move {
            let res = app
                .post_without_token(
                    &format!("/api/v1/p/studio/api/plugins/studio/capture/beat?secret={secret}"),
                    &report(extra),
                )
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            res.body
        }
    };

    // The relay starts and reads the warm set with its secret.
    let relay_key = make_key(&app, &admin, contest, "relay").await;
    let res = send(
        &app,
        "GET",
        &studio(contest, "relay/config"),
        &relay_key,
        &Value::Null,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let report_path = res.body["report_path"].as_str().unwrap().to_string();
    let warm_route = res.body["warm_path"].as_str().unwrap().to_string();
    assert_eq!(res.body["hub_port"], 8890);
    let read = || {
        let app = &app;
        let route = warm_route.clone();
        async move {
            let res = app.get_without_token(&route).await;
            assert_eq!(res.status, 200, "{}", res.text);
            res.body
        }
    };
    let res = app
        .get_without_token("/api/v1/p/studio/api/plugins/studio/relay/warm?secret=forged")
        .await;
    assert_eq!(res.status, 403, "{}", res.text);

    // Off by default: the set says to send everything, names no machine
    // (the hub then orders every feed full), and machines hear no hub.
    let set = read().await;
    assert_eq!(set["on"], false);
    assert_eq!(set["machines"], json!([]));
    assert_eq!(
        beat(secrets[0].clone(), json!({})).await["hub"],
        Value::Null
    );

    // The contest runs, so turning it on unconfirmed is refused and
    // changes nothing.
    let res = app
        .put_with_token(
            &studio(contest, "capture"),
            &json!({ "on_demand": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(read().await["on"], false);

    // Turned on: nothing may be shown yet, so nothing goes full, and each
    // machine is told the hub.
    let switch = |on: bool| {
        let app = &app;
        async move {
            as_owner(
                app,
                &format!(
                    "UPDATE plugin_studio.studio_capture SET on_demand = {on} \
                     WHERE contest_id = {contest};"
                ),
            )
            .await;
        }
    };
    switch(true).await;
    assert_eq!(
        beat(secrets[0].clone(), json!({})).await["hub"],
        "http://10.0.0.5:8890"
    );
    let set = read().await;
    assert_eq!(set["on"], true);
    assert!(warm(&set).is_empty(), "{set}");
    for user in [a, b, c] {
        assert_eq!(full(&set, user), (false, false));
    }
    let version = set["version"].as_i64().unwrap();
    // A read that finds nothing changed keeps the version.
    assert_eq!(read().await["version"], version);

    // A team in preview warms; a console hovering another warms it too.
    let res = app
        .post_with_token(
            &studio(contest, "preview"),
            &json!({ "version": 0, "shot": { "scene": "team", "params": { "team": a } } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .post_with_token(
            &studio(contest, "feeds/looking"),
            &json!({ "hovered": b, "selected": null }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["on"], true);
    assert_eq!(res.body["warm"][1]["user_id"], b, "{}", res.text);
    // Saying the same again only keeps the word fresh, and answers the
    // same teams.
    let again = app
        .post_with_token(
            &studio(contest, "feeds/looking"),
            &json!({ "hovered": b, "selected": null }),
            &admin,
        )
        .await;
    assert_eq!(again.body["warm"], res.body["warm"], "{}", again.text);
    let set = read().await;
    assert_eq!(
        warm(&set),
        vec![(a, "preview".to_string()), (b, "hovered".to_string())]
    );
    assert!(set["version"].as_i64().unwrap() > version);
    assert_eq!(full(&set, a), (true, true));
    assert_eq!(full(&set, b), (true, true));
    assert_eq!(full(&set, c), (false, false));

    // The hover moves on: the team it left lingers.
    let res = app
        .post_with_token(
            &studio(contest, "feeds/looking"),
            &json!({ "hovered": null, "selected": c }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let set = read().await;
    assert_eq!(
        warm(&set),
        vec![
            (a, "preview".to_string()),
            (c, "selected".to_string()),
            (b, "lingering".to_string()),
        ]
    );

    // Webcams are recorded in full mode: every webcam goes full, screens
    // only for warm teams.
    let res = app
        .put_with_token(
            &studio(contest, "recording"),
            &json!({ "mode": "webcams", "retention_days": 30 }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let set = read().await;
    // The contest's recording window is open (it runs now).
    assert_eq!(full(&set, a), (true, true));
    assert_eq!(full(&set, b), (true, true));

    // Replays record every webcam, so every webcam stays full, even a
    // team whose linger ran out, until its machine keeps enough of its own.
    let res = app
        .put_with_token(
            &studio(contest, "recording"),
            &json!({ "mode": "replays", "retention_days": 30 }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    as_owner(
        &app,
        &format!(
            "UPDATE plugin_studio.studio_warm SET last_at = now() - interval '1 minute' \
             WHERE contest_id = {contest} AND user_id = {b};"
        ),
    )
    .await;
    let set = read().await;
    assert!(!warm(&set).iter().any(|(team, _)| *team == b), "{set}");
    assert_eq!(full(&set, b), (true, false), "{set}");
    // None of them is on the hub yet, so none is said to be filling up.
    assert_eq!(set["unkept"], 0, "{set}");
    let orders = beat(
        secrets[1].clone(),
        json!({ "hub": true, "replay_secs": 60.0 }),
    )
    .await;
    assert_eq!(orders["replays"], true, "{orders}");
    let apart = orders["now_ms"].as_i64().unwrap() - chrono::Utc::now().timestamp_millis();
    assert!(apart.abs() < 5_000, "{orders}");
    let set = read().await;
    assert_eq!(full(&set, b), (true, false), "a minute is too little");
    assert_eq!(set["unkept"], 1, "{set}");
    beat(
        secrets[1].clone(),
        json!({ "hub": true, "replay_secs": 130.0 }),
    )
    .await;
    let set = read().await;
    assert_eq!(full(&set, b), (false, false), "{set}");
    assert_eq!(set["unkept"], 0, "{set}");
    assert_eq!(set["clips"], json!([]), "{set}");

    // That team's story goes on air: its machine is asked for the clip, and
    // the console offers the replay.
    let relay_reports = |clips: Value| {
        let (app, route) = (&app, report_path.clone());
        async move {
            let body = json!({ "now_ms": 0, "feeds": [], "addresses": [], "clips": clips });
            let res = app.post_without_token(&route, &body).await;
            assert_eq!(res.status, 200, "{}", res.text);
            res.body
        }
    };
    relay_reports(json!([])).await;
    let verdict = chrono::Utc::now().timestamp_millis() - 20_000;
    let aired = json!({
        "team": b, "verdict_at_ms": verdict, "at_ms": verdict + 1_000,
        "why": { "key": "first-solve", "team": b, "problem": "C" },
    });
    as_owner(
        &app,
        &format!(
            "UPDATE plugin_studio.studio_show SET aired = '{aired}' WHERE contest_id = {contest};"
        ),
    )
    .await;
    let clip = json!([{
        "user_id": b, "verdict_at_ms": verdict,
        "from_ms": verdict - 3_000, "to_ms": verdict + 7_000,
    }]);
    let named = read().await;
    assert_eq!(named["clips"], clip, "{named}");
    assert!(
        named["version"].as_i64() > set["version"].as_i64(),
        "{named}"
    );
    let show_route = studio(contest, "show");
    let show = || app.get_with_token(&show_route, &admin);
    let res = show().await;
    assert_eq!(res.body["replay_offer"]["team"], b, "{}", res.text);
    // The machine did not hold it after all: the console says so.
    let came = |ready: bool| json!([{ "user_id": b, "verdict_at_ms": verdict, "ready": ready }]);
    relay_reports(came(false)).await;
    let res = show().await;
    assert_eq!(res.body["replay_unoffered"], "clip-missing", "{}", res.text);
    // It came: the replay plays it from the relay's hub.
    relay_reports(came(true)).await;
    let res = show().await;
    assert_eq!(res.body["replay_offer"]["team"], b, "{}", res.text);
    let replay = json!({
        "version": res.body["version"],
        "shot": { "scene": "replay", "params": { "team": b, "verdict_at_ms": verdict } },
    });
    let res = app
        .post_with_token(&studio(contest, "preview"), &replay, &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .get_with_token(&studio(contest, "replay/token"), &admin)
        .await;
    assert_eq!(
        res.body["clip"],
        format!("http://10.0.0.5:8890/clip?user={b}&verdict={verdict}"),
        "{}",
        res.text
    );
    // Heard at full rate through the clip, the relay's recording plays it.
    let cam = json!({ "path": format!("c{contest}/u{b}/cam"), "ready": true,
                      "readers": 0, "bytes_received": 1000, "ready_secs": 60.0 });
    // Its clock runs a minute and a half ahead, and the clip is placed on it.
    let ahead = chrono::Utc::now().timestamp_millis() + 90_000;
    let body = json!({ "now_ms": ahead, "feeds": [cam], "addresses": [], "clips": came(true) });
    let res = app.post_without_token(&report_path, &body).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .get_with_token(&studio(contest, "replay/token"), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["clip"], Value::Null, "{}", res.text);
    let off = res.body["recorded_from_ms"].as_i64().unwrap() - (verdict - 3_000 + 90_000);
    assert!(off.abs() < 5_000, "{}", res.text);

    // The relay's disk fills: it records nothing, and the machines are still
    // asked for clips, which never touch that disk.
    let full_disk = json!({ "free_bytes": 1, "total_bytes": 100, "recorded_bytes": 0 });
    let body = json!({ "now_ms": 0, "feeds": [], "addresses": [], "disk": full_disk });
    let res = app.post_without_token(&report_path, &body).await;
    assert_eq!(res.body["record"]["webcams"], false, "{}", res.text);
    let set = read().await;
    assert_eq!(set["clips"], clip, "{set}");
    assert_eq!(set["unkept"], Value::Null, "{set}");
    let res = show().await;
    assert_eq!(res.body["replay_offer"]["team"], b, "{}", res.text);
    let room = json!({ "free_bytes": 50, "total_bytes": 100, "recorded_bytes": 0 });
    let thumb = json!({ "path": format!("c{contest}/u{c}/cam-thumb"), "ready": true,
                        "readers": 0, "bytes_received": 1000, "ready_secs": 60.0 });
    let body = json!({ "now_ms": 0, "feeds": [thumb], "addresses": [], "disk": room });
    let res = app.post_without_token(&report_path, &body).await;
    assert_eq!(res.body["record"]["webcams"], true, "{}", res.text);

    // A machine stopped a while and let on again is ordered full anew: its
    // webcam reads as warming, not as down since the first order.
    assert!(full(&read().await, c).0);
    as_owner(
        &app,
        &format!(
            "UPDATE plugin_studio.studio_warm_full SET cam_since = now() - interval '1 minute' \
             WHERE contest_id = {contest} AND user_id = {c};"
        ),
    )
    .await;
    for stopped in [true, false] {
        let res = app
            .put_with_token(
                &studio(contest, &format!("capture/agents/{}", machines[2])),
                &json!({ "user_id": c, "stopped": stopped }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        read().await;
    }
    let res = app
        .get_with_token(&studio(contest, "relay/feeds"), &admin)
        .await;
    let team = res.body["teams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["user_id"] == c)
        .unwrap();
    assert_eq!(team["cam"]["state"], "cold", "{team}");

    // The relay's report carries the same set.
    let res = app
        .post_without_token(
            &report_path,
            &json!({ "now_ms": 0, "feeds": [], "addresses": [] }),
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["warm"]["on"], true, "{}", res.text);

    // A set that cannot be read never fails the relay's report or the
    // director's post, and is never answered as off: the report carries no
    // set, so the relay keeps the one it has, and the relay's own read
    // fails.
    as_owner(&app, "DROP TABLE plugin_studio.studio_warm_full;").await;
    let res = app
        .post_without_token(
            &report_path,
            &json!({ "now_ms": 0, "feeds": [], "addresses": [] }),
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(res.body["warm"].is_null(), "{}", res.text);
    let res = app.get_without_token(&warm_route).await;
    assert_eq!(res.status, 500, "{}", res.text);
    let director = make_key(&app, &admin, contest, "director").await;
    let res = send(
        &app,
        "POST",
        &studio(contest, "suggestions"),
        &director,
        &post(json!([])),
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);

    // Turned off, the warm path is not read at all: everything is sent.
    switch(false).await;
    let res = app
        .post_without_token(
            &report_path,
            &json!({ "now_ms": 0, "feeds": [], "addresses": [] }),
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["warm"]["on"], false, "{}", res.text);
    let res = app
        .post_with_token(
            &studio(contest, "feeds/looking"),
            &json!({ "hovered": a, "selected": null }),
            &admin,
        )
        .await;
    assert_eq!(res.body["on"], false);
}

/// Reads `stream` until a change of `topic` arrives, and says whether a
/// change of `studio.warm` came first.
async fn warm_before(stream: &mut reqwest::Response, buffer: &mut String, topic: &str) -> bool {
    let mut warm = false;
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Some(end) = buffer.find("\n\n") {
                let block: String = buffer.drain(..end + 2).collect();
                if block.contains("event: change") {
                    if block.contains("\"studio.warm\"") {
                        warm = true;
                    }
                    if block.contains(topic) {
                        return;
                    }
                }
                continue;
            }
            let chunk = stream.chunk().await.unwrap().expect("the stream is open");
            buffer.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{topic} is heard"));
    warm
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_of_the_warm_set_is_announced_at_most_once_a_window() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("window_admin", "pass1234", "admin")
        .await;
    let res = app
        .put_with_token(
            "/api/v1/admin/settings/live-updates",
            &json!({ "on": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    app.live_updates_serving().await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let mut ids = Vec::new();
    for name in ["window_a", "window_b"] {
        let token = app.create_authenticated_user(name, "pass1234").await;
        app.register_for_contest(contest, &token).await;
        let me = app.get_with_token("/api/v1/auth/me", &token).await;
        ids.push(me.body["id"].as_i64().unwrap());
    }
    let res = app
        .post_with_token(&studio(contest, "capture/code"), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    as_owner(
        &app,
        &format!(
            "UPDATE plugin_studio.studio_capture SET on_demand = true \
             WHERE contest_id = {contest};"
        ),
    )
    .await;
    let look = |hovered: i64| {
        let app = &app;
        let admin = admin.clone();
        async move {
            let res = app
                .post_with_token(
                    &studio(contest, "feeds/looking"),
                    &json!({ "hovered": hovered, "selected": null }),
                    &admin,
                )
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
        }
    };
    // A board preview publishes a studio change and warms no team: the
    // mark that everything before it has been heard.
    let mark = |version: i64| {
        let app = &app;
        let admin = admin.clone();
        async move {
            let res = app
                .post_with_token(
                    &studio(contest, "preview"),
                    &json!({ "version": version, "shot": { "scene": "board" } }),
                    &admin,
                )
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
        }
    };

    let relay_key = make_key(&app, &admin, contest, "relay").await;
    let mut stream = app
        .client
        .get(format!("{}/api/v1/contests/{contest}/events", app.base_url))
        .header("X-Broadcast-Key", &relay_key)
        .header("Accept", "text/event-stream")
        .send()
        .await
        .unwrap();
    assert_eq!(stream.status(), 200);
    let mut buffer = String::new();

    // The relay's key hears a change of the set.
    look(ids[0]).await;
    mark(0).await;
    assert!(warm_before(&mut stream, &mut buffer, "\"studio.preview\"").await);

    // A change inside the window after an announce is not announced; the
    // relay reads it with its next report.
    as_owner(
        &app,
        &format!(
            "UPDATE plugin_studio.studio_warm_state SET announced_at = now() + interval '1 hour' \
             WHERE contest_id = {contest};"
        ),
    )
    .await;
    look(ids[1]).await;
    mark(1).await;
    assert!(!warm_before(&mut stream, &mut buffer, "\"studio.preview\"").await);

    // Past the window, the next change is announced again.
    as_owner(
        &app,
        &format!(
            "UPDATE plugin_studio.studio_warm_state SET announced_at = now() - interval '1 hour' \
             WHERE contest_id = {contest};"
        ),
    )
    .await;
    look(ids[0]).await;
    mark(2).await;
    assert!(warm_before(&mut stream, &mut buffer, "\"studio.preview\"").await);
}

/// The report, the relay's read, the consoles' looks and the director's
/// posts all refresh the warm set, and in a show they come at once: none
/// of them may fail or come back without a set.
#[tokio::test(flavor = "multi_thread")]
async fn many_refreshes_at_once_for_one_contest_all_answer_a_set() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("burst_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let mut ids = Vec::new();
    for i in 0..12 {
        let token = app
            .create_authenticated_user(&format!("burst_{i}"), "pass1234")
            .await;
        app.register_for_contest(contest, &token).await;
        let me = app.get_with_token("/api/v1/auth/me", &token).await;
        ids.push(me.body["id"].as_i64().unwrap());
    }
    let res = app
        .put_with_token(
            &studio(contest, "feeds"),
            &json!({ "relay_url": "http://10.0.0.5:8889" }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .put_with_token(
            &studio(contest, "capture"),
            &json!({ "on_demand": true, "confirm": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let relay_key = make_key(&app, &admin, contest, "relay").await;
    let res = send(
        &app,
        "GET",
        &studio(contest, "relay/config"),
        &relay_key,
        &Value::Null,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let report_path = res.body["report_path"].as_str().unwrap().to_string();
    let warm_route = res.body["warm_path"].as_str().unwrap().to_string();
    let director = make_key(&app, &admin, contest, "director").await;

    for round in 0..5 {
        let mut asks = Vec::new();
        for (i, id) in ids.iter().enumerate() {
            let (app, admin, director) = (&app, admin.clone(), director.clone());
            let (report_path, warm_route) = (report_path.clone(), warm_route.clone());
            let id = *id;
            asks.push(async move {
                match (i + round) % 4 {
                    0 => {
                        let res = app
                            .post_without_token(
                                &report_path,
                                &json!({ "now_ms": 0, "feeds": [], "addresses": [] }),
                            )
                            .await;
                        assert_eq!(res.status, 200, "{}", res.text);
                        assert_eq!(res.body["warm"]["on"], true, "{}", res.text);
                    }
                    1 => {
                        let res = app.get_without_token(&warm_route).await;
                        assert_eq!(res.status, 200, "{}", res.text);
                        assert_eq!(res.body["on"], true, "{}", res.text);
                    }
                    2 => {
                        let res = app
                            .post_with_token(
                                &studio(contest, "feeds/looking"),
                                &json!({ "hovered": id, "selected": null }),
                                &admin,
                            )
                            .await;
                        assert_eq!(res.status, 200, "{}", res.text);
                    }
                    _ => {
                        let res = send(
                            app,
                            "POST",
                            &studio(contest, "suggestions"),
                            &director,
                            &post(json!([{
                                "id": format!("new-leader:{id}"),
                                "shot": { "scene": "team", "params": { "team": id } },
                                "reason": { "key": "new-leader", "team": id },
                                "stakes": "high",
                                "expires_at_seconds": 14_400,
                            }])),
                        )
                        .await;
                        assert_eq!(res.status, 200, "{}", res.text);
                    }
                }
            });
        }
        futures::future::join_all(asks).await;
    }
    // Every look and post above warmed its team, within the ceiling.
    let res = app.get_without_token(&warm_route).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(
        !res.body["teams"].as_array().unwrap().is_empty(),
        "{}",
        res.text
    );
}
