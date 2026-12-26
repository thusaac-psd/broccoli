//! The media relay's access control: who gets a feed token, who reads the
//! relay's config, and what the relay's sign-in check lets through.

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

async fn with_key(app: &E2eTestApp, path: &str, key: &str) -> TestResponse {
    let res = app
        .client
        .get(format!("{}{path}", app.base_url))
        .header("X-Broadcast-Key", key)
        .send()
        .await
        .unwrap();
    TestResponse::from_response(res).await
}

/// What MediaMTX sends its sign-in check for `action` on `path`.
fn ask(action: &str, path: &str, token: &str) -> Value {
    json!({
        "ip": "10.0.0.9", "user": "", "password": "", "token": token,
        "action": action, "path": path, "protocol": "webrtc",
        "id": "6b6cf1fc-2416-4e11-a3dd-a809da6f8839", "query": "",
        "userAgent": "test",
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_relay_reads_its_config_and_only_a_current_feed_token_reads_a_feed() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("relay_admin", "pass1234", "admin")
        .await;
    let contestant = app
        .create_authenticated_user("relay_team", "pass1234")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let other = app
        .create_typed_contest(&admin, "Warm-up", "ioi", true, false)
        .await;
    app.register_for_contest(contest, &contestant).await;
    let overlay = make_key(&app, &admin, contest, "overlay").await;
    let desk = make_key(&app, &admin, contest, "desk").await;
    let relay_key = make_key(&app, &admin, contest, "relay").await;
    let director = make_key(&app, &admin, contest, "director").await;
    let other_overlay = make_key(&app, &admin, other, "overlay").await;

    // A feed token goes to an overlay or desk key and to staff; never to a
    // relay key, a team or a stranger.
    let token_route = studio(contest, "feeds/token");
    let mut tokens = Vec::new();
    for key in [&overlay, &desk] {
        let res = with_key(&app, &token_route, key).await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["expires_in_secs"], 600);
        tokens.push(res.body["token"].as_str().unwrap().to_string());
    }
    let res = app.get_with_token(&token_route, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = with_key(&app, &token_route, &relay_key).await;
    assert_eq!(res.status, 403, "{}", res.text);
    assert_eq!(res.body["code"], "studio.RELAY_KEY", "{}", res.text);
    let res = with_key(&app, &token_route, &director).await;
    assert_eq!(res.status, 403, "{}", res.text);
    assert_eq!(res.body["code"], "studio.DIRECTOR_KEY", "{}", res.text);
    let res = app.get_with_token(&token_route, &contestant).await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app.get_without_token(&token_route).await;
    assert_ne!(res.status, 200, "{}", res.text);
    let res = with_key(&app, &studio(other, "feeds/token"), &other_overlay).await;
    let other_token = res.body["token"].as_str().unwrap().to_string();

    // A relay key reads nothing on air: not the show, the crib or the feeds.
    for name in ["show", "crib", "feeds"] {
        let res = with_key(&app, &studio(contest, name), &relay_key).await;
        assert_eq!(res.status, 403, "{name}: {}", res.text);
        assert_eq!(res.body["code"], "studio.RELAY_KEY", "{}", res.text);
    }

    // A director key reads what it proposes from, as an overlay does: the
    // show, the feeds and the crib, no further than an overlay key.
    for name in ["show", "crib", "feeds"] {
        let res = with_key(&app, &studio(contest, name), &director).await;
        assert_eq!(res.status, 200, "{name}: {}", res.text);
    }
    let crib = with_key(&app, &studio(contest, "crib"), &director).await;
    let as_overlay = with_key(&app, &studio(contest, "crib"), &overlay).await;
    assert_eq!(crib.body, as_overlay.body);

    // Only the relay key reads the relay's config.
    let config_route = studio(contest, "relay/config");
    for key in [&overlay, &desk, &director] {
        let res = with_key(&app, &config_route, key).await;
        assert_eq!(res.status, 403, "{}", res.text);
        assert_eq!(res.body["code"], "studio.NOT_RELAY", "{}", res.text);
    }
    let res = app.get_with_token(&config_route, &admin).await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app.get_with_token(&studio(contest, "feeds"), &admin).await;
    assert_eq!(res.body["tokens_enforced"], false, "{}", res.text);
    let res = with_key(&app, &config_route, &relay_key).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let mediamtx = res.body["mediamtx"].as_str().unwrap();
    assert!(mediamtx.contains("authMethod: http"), "{mediamtx}");
    assert!(
        mediamtx.contains(&format!("'~^c{contest}/u[1-9][0-9]*/cam$'"))
            && mediamtx.contains(&format!("'~^c{contest}/u[1-9][0-9]*/screen$'")),
        "{mediamtx}"
    );
    let auth = res.body["auth_path"].as_str().unwrap().to_string();
    // The secret rides in the query, which the server does not log.
    assert!(
        auth.starts_with("/api/v1/p/studio/api/plugins/studio/relay/auth?secret="),
        "{auth}"
    );
    let report = res.body["report_path"].as_str().unwrap().to_string();
    assert!(
        report.starts_with("/api/v1/p/studio/api/plugins/studio/relay/report?secret="),
        "{report}"
    );
    let res = app.get_with_token(&studio(contest, "feeds"), &admin).await;
    assert_eq!(res.body["tokens_enforced"], true, "{}", res.text);

    // The check lets a feed token of this contest read this contest's team
    // feeds, and nothing else through.
    let feed = format!("c{contest}/u7/cam");
    for token in &tokens {
        let res = app
            .post_without_token(&auth, &ask("read", &feed, token))
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
    }
    let screen = format!("c{contest}/u7/screen");
    let res = app
        .post_without_token(&auth, &ask("read", &screen, &tokens[0]))
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    // RTSP sends the token as the password.
    let mut rtsp = ask("read", &feed, "");
    rtsp["password"] = json!(tokens[0]);
    let res = app.post_without_token(&auth, &rtsp).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let refused = [
        ("a forged token", ask("read", &feed, "0123456789abcdef")),
        ("no token", ask("read", &feed, "")),
        ("another contest's token", ask("read", &feed, &other_token)),
        (
            "another contest's feed",
            ask("read", &format!("c{other}/u7/cam"), &tokens[0]),
        ),
        (
            "a feed named by username",
            ask("read", &format!("c{contest}/relay_team/cam"), &tokens[0]),
        ),
        ("a path that is no feed", ask("read", "all", &tokens[0])),
        ("a publish", ask("publish", &feed, &tokens[0])),
        ("a playback", ask("playback", &feed, &tokens[0])),
        ("the API", ask("api", "", &tokens[0])),
        // A contestant's session token is no feed token.
        ("a contestant's session", ask("read", &feed, &contestant)),
    ];
    for (what, body) in &refused {
        let res = app.post_without_token(&auth, body).await;
        assert_eq!(res.status, 403, "{what}: {}", res.text);
        assert_eq!(res.body["code"], "studio.FEED_REFUSED", "{}", res.text);
    }
    let forged_secret = "/api/v1/p/studio/api/plugins/studio/relay/auth?secret=0000";
    let res = app
        .post_without_token(forged_secret, &ask("read", &feed, &tokens[0]))
        .await;
    assert_eq!(res.status, 403, "{}", res.text);

    // An expired token reads nothing.
    // The table lives in the plugin's own schema.
    app.db
        .execute_unprepared(
            "DO $$ BEGIN EXECUTE format(\
               'UPDATE %I.studio_feed_token SET expires_at = now() - interval ''1 second''', \
               (SELECT table_schema FROM information_schema.tables \
                WHERE table_name = 'studio_feed_token')); END $$",
        )
        .await
        .unwrap();
    let res = app
        .post_without_token(&auth, &ask("read", &feed, &tokens[0]))
        .await;
    assert_eq!(res.status, 403, "{}", res.text);

    // The relay reports its feeds with its secret.
    let feeds = json!({ "now_ms": 0, "feeds": [
        { "path": feed, "ready": true, "readers": 2, "bytes_received": 1000 },
    ] });
    let res = app.post_without_token(&report, &feeds).await;
    assert_eq!(res.status, 200, "{}", res.text);

    // A contest at its largest, a thousand machines of four feeds each,
    // reports them all; one feed more is refused.
    let full = |feeds: usize| {
        let listed: Vec<Value> = (0..feeds)
            .map(|n| {
                let kind = ["cam", "screen", "cam-thumb", "screen-thumb"][n % 4];
                json!({ "path": format!("c{contest}/u{}/{kind}", 100_000 + n / 4),
                        "ready": true, "readers": 1, "bytes_received": 123_456_789_u64,
                        "ready_secs": 12_345.678 })
            })
            .collect();
        json!({ "now_ms": 0, "feeds": listed })
    };
    let res = app.post_without_token(&report, &full(4_000)).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app.post_without_token(&report, &full(4_001)).await;
    assert_eq!(res.status, 413, "{}", res.text);
    app.db
        .execute_unprepared(
            "DO $$ BEGIN EXECUTE format(\
               'UPDATE %I.studio_feed SET relay_feeds = NULL', \
               (SELECT table_schema FROM information_schema.tables \
                WHERE table_name = 'studio_feed')); END $$",
        )
        .await
        .unwrap();

    // Staff see every team with its feeds; a team's rate comes from the
    // bytes between two reports.
    let status_route = studio(contest, "relay/feeds");
    let res = with_key(&app, &status_route, &overlay).await;
    assert_ne!(res.status, 200, "only staff read the relay's feeds");
    let res = app.get_with_token(&status_route, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["expected"], 2, "{}", res.text);
    let team = &res.body["teams"][0];
    assert_eq!(team["username"], "relay_team", "{}", res.text);
    assert_eq!(team["cam"]["state"], "never", "{}", res.text);
    let team_id = team["user_id"].as_i64().unwrap();
    let team_cam = format!("c{contest}/u{team_id}/cam");
    for bytes in [1_000, 2_000_000] {
        let report_body = json!({ "now_ms": 0, "feeds": [
            { "path": team_cam, "ready": true, "readers": 3, "bytes_received": bytes },
            { "path": format!("c{contest}/u{team_id}/screen"), "ready": false,
              "readers": 0, "bytes_received": 0 },
        ] });
        let res = app.post_without_token(&report, &report_body).await;
        assert_eq!(res.status, 200, "{}", res.text);
    }
    let res = app.get_with_token(&status_route, &admin).await;
    let team = &res.body["teams"][0];
    assert_eq!(team["cam"]["state"], "up", "{}", res.text);
    assert_eq!(team["cam"]["readers"], 3, "{}", res.text);
    assert!(
        team["cam"]["kbps"].as_u64().is_some_and(|k| k > 0),
        "{}",
        res.text
    );
    assert_eq!(team["screen"]["state"], "down", "{}", res.text);
    assert_eq!(res.body["up"], 1, "{}", res.text);
    assert!(
        res.body["heard_secs_ago"].as_f64().is_some(),
        "{}",
        res.text
    );

    // A relay that restarted, or whose MediaMTX forgot a path once its
    // publisher left, no longer lists the feed: it was published, so it is
    // down, not never seen.
    let res = app
        .post_without_token(&report, &json!({ "now_ms": 0, "feeds": [] }))
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app.get_with_token(&status_route, &admin).await;
    let team = &res.body["teams"][0];
    assert_eq!(team["cam"]["state"], "down", "{}", res.text);
    assert_eq!(team["cam"]["readers"], 0, "{}", res.text);
    assert_eq!(team["screen"]["state"], "down", "{}", res.text);
    assert_eq!(res.body["up"], 0, "{}", res.text);
    let res = app
        .post_without_token(
            &report,
            &json!({ "now_ms": 0, "feeds": [
        { "path": team_cam, "ready": true, "readers": 1, "bytes_received": 10 },
    ] }),
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app.get_with_token(&status_route, &admin).await;
    let team = &res.body["teams"][0];
    assert_eq!(team["cam"]["state"], "up", "{}", res.text);
    assert_eq!(team["screen"]["state"], "down", "{}", res.text);

    // While it reports, a second relay starting for the contest is refused,
    // so it never silently locks the first out; it takes over only when
    // asked to.
    let res = with_key(&app, &token_route, &overlay).await;
    let fresh = res.body["token"].as_str().unwrap().to_string();
    let res = app
        .post_without_token(&auth, &ask("read", &feed, &fresh))
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = with_key(&app, &config_route, &relay_key).await;
    assert_eq!(res.status, 409, "{}", res.text);
    assert_eq!(res.body["code"], "studio.RELAY_BUSY", "{}", res.text);
    let res = app
        .post_without_token(&auth, &ask("read", &feed, &fresh))
        .await;
    assert_eq!(res.status, 200, "the first relay still works: {}", res.text);
    let res = with_key(&app, &format!("{config_route}?take_over=1"), &relay_key).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let new_auth = res.body["auth_path"].as_str().unwrap().to_string();
    let new_report = res.body["report_path"].as_str().unwrap().to_string();
    assert_ne!(new_auth, auth);
    let res = app
        .post_without_token(&auth, &ask("read", &feed, &fresh))
        .await;
    assert_eq!(res.status, 403, "{}", res.text);
    let res = app
        .post_without_token(&new_auth, &ask("read", &feed, &fresh))
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    // The replaced relay learns it from its next report, and stops.
    let res = app.post_without_token(&report, &feeds).await;
    assert_eq!(res.status, 403, "{}", res.text);
    assert_eq!(res.body["code"], "studio.RELAY_REPLACED", "{}", res.text);
    let res = app.post_without_token(&new_report, &feeds).await;
    assert_eq!(res.status, 200, "{}", res.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_display_key_reads_webcams_only_until_staff_let_screens_on_after_the_end() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("display_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    app.db
        .execute_unprepared(&format!(
            "UPDATE contest SET start_time = now() - interval '1 hour', \
               end_time = now() + interval '1 hour' WHERE id = {contest}"
        ))
        .await
        .unwrap();
    let display = make_key(&app, &admin, contest, "display").await;
    let overlay = make_key(&app, &admin, contest, "overlay").await;
    let relay_key = make_key(&app, &admin, contest, "relay").await;
    let res = with_key(&app, &studio(contest, "relay/config"), &relay_key).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let auth = res.body["auth_path"].as_str().unwrap().to_string();
    let cam = format!("c{contest}/u7/cam");
    let cam_thumb = format!("c{contest}/u7/cam-thumb");
    let screen = format!("c{contest}/u7/screen");
    let token_route = studio(contest, "feeds/token");

    // Reads `path` with a token `key` is given now.
    let reads = |key: String, path: String| {
        let (app, auth, token_route) = (&app, &auth, &token_route);
        async move {
            let res = with_key(app, token_route, &key).await;
            assert_eq!(res.status, 200, "{}", res.text);
            let token = res.body["token"].as_str().unwrap().to_string();
            let screens = res.body["screens"].as_bool().unwrap();
            let res = app
                .post_without_token(auth, &ask("read", &path, &token))
                .await;
            (screens, res.status == 200)
        }
    };

    // While the contest runs, a display key reads webcams only, even with
    // screens let on air while results are hidden; an overlay key reads
    // both.
    let res = app
        .put_with_token(
            &studio(contest, "feeds/screens-while-held"),
            &json!({ "on": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(reads(display.clone(), cam.clone()).await, (false, true));
    assert_eq!(
        reads(display.clone(), cam_thumb.clone()).await,
        (false, true)
    );
    assert_eq!(reads(display.clone(), screen.clone()).await, (false, false));
    assert_eq!(reads(overlay.clone(), screen.clone()).await, (true, true));

    // Ended, with results still hidden: webcams only, until staff let
    // screens on air.
    app.db
        .execute_unprepared(&format!(
            "UPDATE contest SET end_time = now() - interval '1 minute' WHERE id = {contest}"
        ))
        .await
        .unwrap();
    let res = app
        .put_with_token(
            &studio(contest, "feeds/screens-while-held"),
            &json!({ "on": false }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(reads(display.clone(), screen.clone()).await, (false, false));
    let res = app
        .put_with_token(
            &studio(contest, "feeds/screens-while-held"),
            &json!({ "on": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(reads(display.clone(), screen.clone()).await, (true, true));
}
