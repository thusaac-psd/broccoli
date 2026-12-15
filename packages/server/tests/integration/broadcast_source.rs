//! Broadcast sources: an overlay reports with its broadcast key what it
//! shows, and organizers read how every source of the contest stands.

use sea_orm::ConnectionTrait;
use serde_json::{Value, json};
use test_support::TestResponse;

use crate::common::{TestApp, routes};

fn heartbeat(contest: i32) -> String {
    format!("{}/broadcast/heartbeat", routes::contest(contest))
}

fn sources(contest: i32) -> String {
    format!("{}/broadcast/sources", routes::contest(contest))
}

async fn make_key(app: &TestApp, admin: &str, contest: i32) -> String {
    let res = app
        .post_with_token(
            &format!("{}/broadcast-keys", routes::contest(contest)),
            &json!({ "label": "OBS" }),
            admin,
        )
        .await;
    assert_eq!(res.status, 201, "{}", res.text);
    res.body["key"].as_str().unwrap().to_string()
}

async fn report(app: &TestApp, contest: i32, key: Option<&str>, body: &Value) -> TestResponse {
    let mut req = app.client.post(app.url(&heartbeat(contest))).json(body);
    if let Some(key) = key {
        req = req.header("X-Broadcast-Key", key);
    }
    TestResponse::from_response(req.send().await.expect("POST")).await
}

#[tokio::test(flavor = "multi_thread")]
async fn an_overlay_reports_and_organizers_see_how_it_stands() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("bs_admin", "securepass", "admin")
        .await;
    let contest = app.create_contest(&admin, "Finals", false, false).await;
    let key = make_key(&app, &admin, contest).await;

    let beat = json!({
        "source": "program@obs-main", "kind": "overlay", "showing": "board",
        "show_version": 3, "data_age_ms": 400, "release": "1.2.3",
    });
    let res = report(&app, contest, Some(&key), &beat).await;
    assert_eq!(res.status, 204, "{}", res.text);
    let res = app.get_with_token(&sources(contest), &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let listed = &res.body["sources"];
    assert_eq!(listed.as_array().unwrap().len(), 1, "{}", res.text);
    let first = &listed[0];
    assert_eq!(first["source"], "program@obs-main");
    assert_eq!(first["health"], "live");
    assert_eq!(first["key_label"], "OBS");
    // The hint tells keys apart; the key itself is never listed.
    let hint = first["key_hint"].as_str().unwrap();
    assert!(!hint.is_empty() && key.ends_with(hint), "{}", res.text);
    assert!(!res.text.contains(&key), "{}", res.text);
    assert_eq!(first["showing"], "board");
    assert_eq!(first["show_version"], 3);
    assert_eq!(first["release"], "1.2.3");
    let first_seen = first["first_seen_at"].clone();

    // A reload reports under the same name: one row, its newest report.
    let behind = json!({
        "source": "program@obs-main", "kind": "overlay", "showing": "team 12",
        "show_version": 4, "data_age_ms": 5000,
    });
    let res = report(&app, contest, Some(&key), &behind).await;
    assert_eq!(res.status, 204, "{}", res.text);
    let res = app.get_with_token(&sources(contest), &admin).await;
    let first = &res.body["sources"][0];
    assert_eq!(res.body["sources"].as_array().unwrap().len(), 1);
    assert_eq!(first["showing"], "team 12");
    assert_eq!(first["health"], "behind", "{}", res.text);
    assert_eq!(first["first_seen_at"], first_seen);

    // Silent for 10 seconds: it shows its last frame.
    app.db
        .execute_unprepared(
            "UPDATE broadcast_source SET last_seen_at = last_seen_at - interval '11 seconds'",
        )
        .await
        .unwrap();
    let res = app.get_with_token(&sources(contest), &admin).await;
    assert_eq!(res.body["sources"][0]["health"], "silent", "{}", res.text);

    // Forgotten, it leaves the list until it reports again.
    let forget = format!("{}/program@obs-main", sources(contest));
    let res = app.delete_with_token(&forget, &admin).await;
    assert_eq!(res.status, 204, "{}", res.text);
    let res = app.get_with_token(&sources(contest), &admin).await;
    assert_eq!(res.body["sources"], json!([]), "{}", res.text);
    let res = app.delete_with_token(&forget, &admin).await;
    assert_eq!(res.status, 404, "{}", res.text);
}

/// A contest keeps at most `SOURCES_PER_CONTEST` sources: a new one past it
/// is refused, while a known one still reports.
#[tokio::test(flavor = "multi_thread")]
async fn a_contest_keeps_a_bounded_number_of_sources() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("bs_admin3", "securepass", "admin")
        .await;
    let contest = app.create_contest(&admin, "Finals", false, false).await;
    let key = make_key(&app, &admin, contest).await;
    let res = report(
        &app,
        contest,
        Some(&key),
        &json!({ "source": "seed", "kind": "overlay" }),
    )
    .await;
    assert_eq!(res.status, 204, "{}", res.text);
    app.db
        .execute_unprepared(&format!(
            "INSERT INTO broadcast_source (contest_id, key_id, source, kind, showing, release, first_seen_at, last_seen_at) \
             SELECT contest_id, key_id, 'agent-' || n, 'feed', '', '', now(), now() \
             FROM broadcast_source, generate_series(1, 499) AS n WHERE source = 'seed' AND contest_id = {contest}"
        ))
        .await
        .unwrap();
    let res = report(
        &app,
        contest,
        Some(&key),
        &json!({ "source": "one-more", "kind": "overlay" }),
    )
    .await;
    assert_eq!(res.status, 409, "{}", res.text);
    let res = report(
        &app,
        contest,
        Some(&key),
        &json!({ "source": "agent-7", "kind": "feed" }),
    )
    .await;
    assert_eq!(res.status, 204, "{}", res.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_key_of_the_contest_reports_and_only_organizers_read() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("bs_admin2", "securepass", "admin")
        .await;
    let contestant = app
        .create_user_with_role("bs_user", "securepass", "contestant")
        .await;
    let contest = app.create_contest(&admin, "Finals", true, false).await;
    let other = app.create_contest(&admin, "Other", true, false).await;
    let key = make_key(&app, &admin, contest).await;
    let others_key = make_key(&app, &admin, other).await;
    let beat = json!({ "source": "program", "kind": "overlay" });

    let res = report(&app, contest, None, &beat).await;
    assert_eq!(res.status, 401, "{}", res.text);
    assert_eq!(res.body["code"], "BROADCAST_KEY_INVALID");
    // A user's token is no key.
    let res = app
        .post_with_token(&heartbeat(contest), &beat, &admin)
        .await;
    assert_eq!(res.status, 401, "{}", res.text);
    let res = report(&app, contest, Some(&others_key), &beat).await;
    assert_eq!(res.status, 404, "{}", res.text);
    for bad in [
        json!({ "source": "", "kind": "overlay" }),
        json!({ "source": "a b", "kind": "overlay" }),
        json!({ "source": "program", "kind": "Overlay" }),
        json!({ "source": "program", "kind": "overlay", "showing": "x".repeat(201) }),
    ] {
        let res = report(&app, contest, Some(&key), &bad).await;
        assert_eq!(res.status, 400, "{bad}: {}", res.text);
    }

    let res = app.get_with_token(&sources(contest), &contestant).await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app.get_with_token(&sources(contest), &admin).await;
    assert_eq!(res.body["sources"], json!([]), "{}", res.text);
}

/// The broadcast alert of `kind` in the caller's alerts, if raised.
async fn alert(app: &TestApp, token: &str, kind: &str) -> Option<Value> {
    let res = app.get_with_token("/api/v1/alerts", token).await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body["alerts"]
        .as_array()
        .expect("alerts")
        .iter()
        .find(|a| a["kind"] == kind)
        .cloned()
}

/// Ages every source of `contest` by `secs` seconds of silence.
async fn silence(app: &TestApp, contest: i32, secs: u32) {
    app.db
        .execute_unprepared(&format!(
            "UPDATE broadcast_source SET last_seen_at = last_seen_at - interval '{secs} seconds' \
             WHERE contest_id = {contest}"
        ))
        .await
        .unwrap();
}

/// An on-air source that stops reporting, or lags far behind, alerts the
/// operators until it recovers or is forgotten; other kinds of source and
/// contests far from their start never do.
#[tokio::test(flavor = "multi_thread")]
async fn an_on_air_source_in_trouble_alerts_until_it_recovers_or_is_forgotten() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("bw_admin", "securepass", "admin")
        .await;
    let contest = app.create_contest(&admin, "Finals", false, false).await;
    let key = make_key(&app, &admin, contest).await;
    let beat = |source: &str, kind: &str, age: i64| json!({ "source": source, "kind": kind, "showing": "board", "data_age_ms": age });

    for (source, kind) in [("program@obs", "overlay"), ("check@laptop", "check")] {
        let res = report(&app, contest, Some(&key), &beat(source, kind, 0)).await;
        assert_eq!(res.status, 204, "{}", res.text);
    }
    assert_eq!(alert(&app, &admin, "broadcast_silent").await, None);

    // Silent past the director's 10 seconds but not the alert's 30: quiet.
    silence(&app, contest, 20).await;
    assert_eq!(alert(&app, &admin, "broadcast_silent").await, None);
    // Past 30: only the overlay counts, not the check page.
    silence(&app, contest, 11).await;
    let silent = alert(&app, &admin, "broadcast_silent")
        .await
        .expect("silent");
    assert_eq!(silent["severity"], "critical");
    assert_eq!(silent["count"], 1);
    assert_eq!(silent["contest_id"], contest);

    // Reporting again clears it.
    let res = report(
        &app,
        contest,
        Some(&key),
        &beat("program@obs", "overlay", 0),
    )
    .await;
    assert_eq!(res.status, 204, "{}", res.text);
    assert_eq!(alert(&app, &admin, "broadcast_silent").await, None);

    // Behind for a moment is the director's to see; data 15 s old alerts.
    let res = report(
        &app,
        contest,
        Some(&key),
        &beat("program@obs", "overlay", 5_000),
    )
    .await;
    assert_eq!(res.status, 204, "{}", res.text);
    assert_eq!(alert(&app, &admin, "broadcast_behind").await, None);
    let res = report(
        &app,
        contest,
        Some(&key),
        &beat("program@obs", "overlay", 15_000),
    )
    .await;
    assert_eq!(res.status, 204, "{}", res.text);
    let behind = alert(&app, &admin, "broadcast_behind")
        .await
        .expect("behind");
    assert_eq!(behind["severity"], "warning");
    let res = report(
        &app,
        contest,
        Some(&key),
        &beat("program@obs", "overlay", 300),
    )
    .await;
    assert_eq!(res.status, 204, "{}", res.text);
    assert_eq!(alert(&app, &admin, "broadcast_behind").await, None);

    // Forgotten while silent, it alerts no more.
    silence(&app, contest, 60).await;
    assert!(alert(&app, &admin, "broadcast_silent").await.is_some());
    let forget = format!("{}/program@obs", sources(contest));
    let res = app.delete_with_token(&forget, &admin).await;
    assert_eq!(res.status, 204, "{}", res.text);
    assert_eq!(alert(&app, &admin, "broadcast_silent").await, None);
}

/// A contest's stream is watched as one: nobody streaming yet and a backup
/// taking over stay quiet; a stream that drops with nothing in its place
/// alerts after 30 seconds, until any source streams again.
#[tokio::test(flavor = "multi_thread")]
async fn a_contests_stream_alerts_only_when_it_drops_with_nothing_in_its_place() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("bs_admin", "securepass", "admin")
        .await;
    let contest = app.create_contest(&admin, "Finals", false, false).await;
    let key = make_key(&app, &admin, contest).await;
    let send = |source: &'static str, streaming: Option<bool>| {
        let mut body = json!({ "source": source, "kind": "encoder" });
        if let Some(streaming) = streaming {
            body["streaming"] = json!(streaming);
        }
        let app = &app;
        let key = &key;
        async move {
            let res = report(app, contest, Some(key), &body).await;
            assert_eq!(res.status, 204, "{}", res.text);
        }
    };
    // Moves every report of streaming `secs` seconds into the past.
    let age = |secs: u32| {
        let app = &app;
        async move {
            app.db
                .execute_unprepared(&format!(
                    "UPDATE broadcast_source SET last_streamed_at = \
                     last_streamed_at - interval '{secs} seconds' WHERE contest_id = {contest}"
                ))
                .await
                .unwrap();
        }
    };
    let off = || alert(&app, &admin, "broadcast_not_streaming");

    // Nobody has streamed yet: main and backup both off, no alert.
    send("main@obs", Some(false)).await;
    send("backup@obs", Some(false)).await;
    assert_eq!(off().await, None);

    // Main streams, backup stands by: no alert however long.
    send("main@obs", Some(true)).await;
    send("backup@obs", Some(false)).await;
    assert_eq!(off().await, None);

    // Main fails and backup takes over: still no alert.
    age(60).await;
    send("main@obs", Some(false)).await;
    send("backup@obs", Some(true)).await;
    assert_eq!(off().await, None);

    // Backup drops too, nothing in its place: quiet for 30 seconds, then
    // an alert naming the contest.
    send("backup@obs", Some(false)).await;
    age(29).await;
    assert_eq!(off().await, None);
    age(2).await;
    let alert = off().await.expect("not streaming");
    assert_eq!(alert["severity"], "warning");
    assert_eq!(alert["count"], 1);
    assert_eq!(alert["contest_id"], contest);

    // Any source streaming again clears it.
    send("main@obs", Some(true)).await;
    assert_eq!(off().await, None);
}

/// A source of any kind can ask to be watched: its silence alerts as an
/// overlay's does, and so does a degraded state that lasts 30 seconds,
/// counted from when it began, not from the last report.
#[tokio::test(flavor = "multi_thread")]
async fn a_watched_source_alerts_when_silent_or_degraded_for_a_while() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("bd_admin", "securepass", "admin")
        .await;
    let contest = app.create_contest(&admin, "Finals", false, false).await;
    let key = make_key(&app, &admin, contest).await;
    let send = |watched: bool, degraded: bool| {
        let body = json!({
            "source": "relay",
            "kind": "relay",
            "showing": "350 of 400 feeds up",
            "watched": watched,
            "degraded": degraded,
        });
        let app = &app;
        let key = &key;
        async move {
            let res = report(app, contest, Some(key), &body).await;
            assert_eq!(res.status, 204, "{}", res.text);
        }
    };
    let age_degraded = |secs: u32| {
        let app = &app;
        async move {
            app.db
                .execute_unprepared(&format!(
                    "UPDATE broadcast_source SET degraded_since = \
                     degraded_since - interval '{secs} seconds' WHERE contest_id = {contest}"
                ))
                .await
                .unwrap();
        }
    };
    let degraded = || alert(&app, &admin, "broadcast_degraded");
    let health = || {
        let app = &app;
        let admin = &admin;
        async move {
            let res = app.get_with_token(&sources(contest), admin).await;
            assert_eq!(res.status, 200, "{}", res.text);
            res.body["sources"][0]["health"].clone()
        }
    };

    // Degraded but not watched: listed so, never alerted.
    send(false, true).await;
    assert_eq!(health().await, "degraded");
    age_degraded(60).await;
    assert_eq!(degraded().await, None);

    // Watched: a dip under 30 seconds stays quiet, even reported again.
    send(true, false).await;
    assert_eq!(health().await, "live");
    send(true, true).await;
    age_degraded(20).await;
    send(true, true).await;
    assert_eq!(degraded().await, None);
    // Past 30 seconds since it began, an alert naming the contest.
    age_degraded(11).await;
    send(true, true).await;
    let alert_now = degraded().await.expect("degraded");
    assert_eq!(alert_now["severity"], "warning");
    assert_eq!(alert_now["count"], 1);
    assert_eq!(alert_now["contest_id"], contest);

    // Recovered: cleared, and a new dip starts its count again.
    send(true, false).await;
    assert_eq!(degraded().await, None);
    send(true, true).await;
    assert_eq!(degraded().await, None);

    // Silent, a watched source alerts as an overlay does.
    silence(&app, contest, 31).await;
    let silent = alert(&app, &admin, "broadcast_silent")
        .await
        .expect("silent");
    assert_eq!(silent["count"], 1);
}

/// A contest's sources are watched only from half an hour before its start
/// until its end.
#[tokio::test(flavor = "multi_thread")]
async fn sources_alert_only_from_half_an_hour_before_the_start_to_the_end() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("bw_admin2", "securepass", "admin")
        .await;
    let contest = app.create_contest(&admin, "Finals", false, false).await;
    let key = make_key(&app, &admin, contest).await;
    let beat = json!({ "source": "program@obs", "kind": "overlay", "showing": "board" });
    let res = report(&app, contest, Some(&key), &beat).await;
    assert_eq!(res.status, 204, "{}", res.text);
    silence(&app, contest, 60).await;
    let schedule = |start: &str, end: &str| {
        format!(
            "UPDATE contest SET start_time = now() + interval '{start}', \
             end_time = now() + interval '{end}' WHERE id = {contest}"
        )
    };

    for (start, end, alerts) in [
        ("31 minutes", "5 hours", false),
        ("29 minutes", "5 hours", true),
        ("-5 hours", "-1 minute", false),
    ] {
        app.db
            .execute_unprepared(&schedule(start, end))
            .await
            .unwrap();
        assert_eq!(
            alert(&app, &admin, "broadcast_silent").await.is_some(),
            alerts,
            "starting in {start}, ending in {end}"
        );
    }
}

/// Operations lists every running contest's sources, the ones in trouble
/// first, counts each contest's, filters to one, and only for organizers.
#[tokio::test(flavor = "multi_thread")]
async fn operations_list_every_contests_sources_in_trouble_first() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("bw_admin3", "securepass", "admin")
        .await;
    let finals = app.create_contest(&admin, "Finals", false, false).await;
    let warmup = app.create_contest(&admin, "Warm-up", false, false).await;
    let finals_key = make_key(&app, &admin, finals).await;
    let warmup_key = make_key(&app, &admin, warmup).await;
    let beat = |source: &str, age: i64| json!({ "source": source, "kind": "overlay", "showing": "board", "data_age_ms": age });
    for (key, contest, source) in [
        (&finals_key, finals, "a-live@obs"),
        (&warmup_key, warmup, "b-silent@obs"),
    ] {
        let res = report(&app, contest, Some(key), &beat(source, 0)).await;
        assert_eq!(res.status, 204, "{}", res.text);
    }
    silence(&app, warmup, 60).await;
    let res = report(
        &app,
        finals,
        Some(&finals_key),
        &beat("c-behind@obs", 9_000),
    )
    .await;
    assert_eq!(res.status, 204, "{}", res.text);

    let res = app
        .get_with_token("/api/v1/admin/system/broadcast-sources", &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let order: Vec<(&str, &str)> = res.body["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["source"].as_str().unwrap(), s["health"].as_str().unwrap()))
        .collect();
    assert_eq!(
        order,
        [
            ("b-silent@obs", "silent"),
            ("c-behind@obs", "behind"),
            ("a-live@obs", "live"),
        ]
    );
    // Never a key: only its label.
    assert!(!res.text.contains(&finals_key) && !res.text.contains(&warmup_key));
    let contests = &res.body["contests"];
    assert_eq!(contests[0]["id"], warmup);
    assert_eq!(contests[0]["silent"], 1);
    assert_eq!(contests[1]["id"], finals);
    assert_eq!(contests[1]["behind"], 1);
    assert_eq!(contests[1]["live"], 1);

    let res = app
        .get_with_token(
            &format!("/api/v1/admin/system/broadcast-sources?contest_id={finals}"),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["sources"].as_array().unwrap().len(), 2);
    // The counts still cover every contest, for the filter.
    assert_eq!(res.body["contests"].as_array().unwrap().len(), 2);

    let contestant = app
        .create_user_with_role("bw_contestant", "securepass", "contestant")
        .await;
    let res = app
        .get_with_token("/api/v1/admin/system/broadcast-sources", &contestant)
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
}

async fn report_issue(app: &TestApp, contest: i32, key: &str, body: &Value) -> TestResponse {
    let url = format!("{}/broadcast/issues", routes::contest(contest));
    let req = app
        .client
        .post(app.url(&url))
        .header("X-Broadcast-Key", key)
        .json(body);
    TestResponse::from_response(req.send().await.expect("POST")).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_reports_what_went_wrong_without_its_key_and_repeats_count() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("bi_admin", "securepass", "admin")
        .await;
    let contest = app.create_contest(&admin, "Finals", false, false).await;
    let other = app.create_contest(&admin, "Other", false, false).await;
    let key = make_key(&app, &admin, contest).await;
    let others_key = make_key(&app, &admin, other).await;
    let beat = json!({ "source": "program@obs", "kind": "overlay" });
    assert_eq!(report(&app, contest, Some(&key), &beat).await.status, 204);

    // The page's text carries its own address, key and all.
    let crash = json!({
        "source": "program@obs", "condition": "crash", "release": "overlay@1.0.0",
        "summary": format!("TypeError at /screen/contests/{contest}/program#key={key}&source=program@obs"),
        "detail": format!("at https://c.example/screen/x#key={key}:1:2\nkey {key}"),
    });
    for _ in 0..2 {
        let res = report_issue(&app, contest, &key, &crash).await;
        assert_eq!(res.status, 204, "{}", res.text);
    }
    let res = app.get_with_token(&sources(contest), &admin).await;
    assert!(!res.text.contains(&key), "{}", res.text);
    assert!(!res.text.contains("source=program"), "{}", res.text);
    let issues = &res.body["sources"][0]["issues"];
    assert_eq!(issues.as_array().unwrap().len(), 1, "{}", res.text);
    assert_eq!(issues[0]["condition"], "crash");
    assert_eq!(issues[0]["count"], 2);
    assert_eq!(issues[0]["release"], "overlay@1.0.0");
    let watched = app
        .get_with_token("/api/v1/admin/system/broadcast-sources", &admin)
        .await;
    assert_eq!(
        watched.body["sources"][0]["issues"][0]["count"], 2,
        "{}",
        watched.text
    );

    // Only a key of the contest reports, and only a well-formed report.
    let res = report_issue(&app, contest, &others_key, &crash).await;
    assert_eq!(res.status, 404, "{}", res.text);
    for bad in [
        json!({ "source": "program@obs", "condition": "Crash", "summary": "x" }),
        json!({ "source": "a b", "condition": "crash", "summary": "x" }),
        json!({ "source": "program@obs", "condition": "crash", "summary": "  " }),
    ] {
        let res = report_issue(&app, contest, &key, &bad).await;
        assert_eq!(res.status, 400, "{bad}: {}", res.text);
    }
    let huge = json!({
        "source": "program@obs", "condition": "crash", "summary": "x",
        "detail": "y".repeat(20 * 1024),
    });
    let res = report_issue(&app, contest, &key, &huge).await;
    assert_eq!(res.status, 413, "{}", res.text);

    // Forgetting the source forgets what it reported.
    let forget = format!("{}/program@obs", sources(contest));
    assert_eq!(app.delete_with_token(&forget, &admin).await.status, 204);
    assert_eq!(report(&app, contest, Some(&key), &beat).await.status, 204);
    let res = app.get_with_token(&sources(contest), &admin).await;
    assert_eq!(res.body["sources"][0]["issues"], json!([]), "{}", res.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_key_sends_a_bounded_number_of_reports_a_minute() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("bi_admin2", "securepass", "admin")
        .await;
    let contest = app.create_contest(&admin, "Finals", false, false).await;
    let key = make_key(&app, &admin, contest).await;
    let body = json!({ "source": "program", "condition": "feed", "summary": "feed down" });
    for n in 0..30 {
        let res = report_issue(&app, contest, &key, &body).await;
        assert_eq!(res.status, 204, "report {n}: {}", res.text);
    }
    let res = report_issue(&app, contest, &key, &body).await;
    assert_eq!(res.status, 429, "{}", res.text);
    assert_eq!(res.body["code"], "RATE_LIMITED");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_reads_how_its_contests_sources_stand_without_addresses() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("bh_admin", "securepass", "admin")
        .await;
    let contest = app.create_contest(&admin, "Finals", false, false).await;
    let other = app.create_contest(&admin, "Other", false, false).await;
    let key = make_key(&app, &admin, contest).await;
    let others_key = make_key(&app, &admin, other).await;
    let beat = json!({ "source": "program@obs", "kind": "overlay", "release": "1.0.0" });
    assert_eq!(report(&app, contest, Some(&key), &beat).await.status, 204);

    let url = format!("{}/broadcast/health", routes::contest(contest));
    let read = |key: Option<&str>| {
        let mut req = app.client.get(app.url(&url));
        if let Some(key) = key {
            req = req.header("X-Broadcast-Key", key);
        }
        async move { TestResponse::from_response(req.send().await.expect("GET")).await }
    };
    let res = read(Some(&key)).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["sources"][0]["source"], "program@obs");
    assert_eq!(res.body["sources"][0]["health"], "live");
    assert_eq!(res.body["sources"][0]["release"], "1.0.0");
    assert!(
        res.body["sources"][0].get("address").is_none(),
        "{}",
        res.text
    );
    assert!(
        res.body["sources"][0].get("key_label").is_none(),
        "{}",
        res.text
    );

    assert_eq!(read(None).await.status, 401);
    assert_eq!(read(Some(&others_key)).await.status, 404);
}
