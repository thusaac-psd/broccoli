//! The capture agent end to end: `broccoli-feeds capture` runs ffmpeg for
//! the machine's team, which publishes to the relay with the token each
//! beat gives it, and stops when staff stop the machine or forget it. The
//! machine's devices are generated pictures. Needs MediaMTX and ffmpeg:
//! `MEDIAMTX="$(scripts/fetch-mediamtx.sh)" FFMPEG=ffmpeg`.

use std::path::PathBuf;

use broccoli_feeds::capture::{self, CaptureOptions, Encode};
use broccoli_feeds::devices::{Camera, Devices, Input};
use broccoli_feeds::relay::{self, RelayOptions};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::common::E2eTestApp;
use crate::relay_media::{RELAY_PORTS, WEBRTC, ask_relay, make_key, mediamtx, until};

fn ffmpeg() -> PathBuf {
    let path = std::env::var_os("FFMPEG").expect(
        "FFMPEG names an ffmpeg with libx264 and RTSP output: \
         FFMPEG=ffmpeg cargo test -p studio-e2e",
    );
    PathBuf::from(path)
}

/// A test pattern in place of the machine's screen and webcam.
struct Generated;

fn pattern(size: (u32, u32), fps: u32) -> Input {
    Input {
        args: [
            "-re",
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc2=size={}x{}:rate={fps}", size.0, size.1),
        ]
        .iter()
        .map(|a| a.to_string())
        .collect(),
        env: Vec::new(),
    }
}

impl Devices for Generated {
    fn screen(&self, encode: &Encode) -> Result<Input, String> {
        Ok(pattern((1920, 1080), encode.fps))
    }

    fn cameras(&self, encode: &Encode) -> Vec<Camera> {
        let input = pattern((1280, 720), encode.fps);
        vec![Camera {
            name: "Test Camera".into(),
            preferred: input.clone(),
            plain: input,
        }]
    }
}

fn studio(contest: i32, name: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/{name}")
}

/// The relay's view of `user`'s two feeds: `(cam, screen)` states.
async fn feeds_of(app: &E2eTestApp, admin: &str, contest: i32, user: i64) -> (String, String) {
    let res = app
        .get_with_token(&studio(contest, "relay/feeds"), admin)
        .await;
    let team = res.body["teams"]
        .as_array()
        .and_then(|teams| teams.iter().find(|t| t["user_id"] == user).cloned())
        .unwrap_or(Value::Null);
    let state = |feed: &str| team[feed]["state"].as_str().unwrap_or("").to_string();
    (state("cam"), state("screen"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_capture_agent_sends_its_teams_feeds_and_stops_when_told() {
    let _ports = RELAY_PORTS.lock().await;
    let (mediamtx, ffmpeg) = (mediamtx(), ffmpeg());
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("agent_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let team_token = app
        .create_authenticated_user("agent_team", "pass1234")
        .await;
    app.register_for_contest(contest, &team_token).await;

    // The relay runs, and overlays play feeds from it.
    let relay_key = make_key(&app, &admin, contest, "relay").await;
    let dir = std::env::temp_dir().join(format!("broccoli-capture-e2e-{}", std::process::id()));
    let stop = CancellationToken::new();
    tokio::spawn(relay::run(
        RelayOptions {
            server: app.base_url.clone(),
            contest,
            key: relay_key,
            mediamtx,
            dir: dir.join("relay"),
            take_over: false,
            source: "relay".into(),
        },
        stop.clone(),
    ));
    until("the relay serves WebRTC", || async {
        let addr = WEBRTC.trim_start_matches("http://");
        tokio::net::TcpStream::connect(addr).await.is_ok()
    })
    .await;
    let res = app
        .put_with_token(
            &studio(contest, "feeds"),
            &json!({ "relay_url": WEBRTC }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    // The machine enrols with the code and staff give it its team.
    let res = app
        .post_with_token(&studio(contest, "capture/code"), &json!({}), &admin)
        .await;
    let code = res.body["code"].as_str().unwrap().to_string();
    let user = res.body["teams"][0]["user_id"].as_i64().unwrap();
    let enrolment = capture::enrol(&app.base_url, &code, "lab-01")
        .await
        .unwrap();
    assert_eq!(enrolment.contest_id, contest);
    let res = app
        .get_with_token(&studio(contest, "capture"), &admin)
        .await;
    let machine = res.body["agents"][0]["id"].as_i64().unwrap();
    let assign = |stopped: bool| {
        let (app, admin) = (&app, admin.clone());
        async move {
            let res = app
                .put_with_token(
                    &studio(contest, &format!("capture/agents/{machine}")),
                    &json!({ "user_id": user, "stopped": stopped }),
                    &admin,
                )
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
        }
    };
    assign(false).await;

    let agent = tokio::spawn(capture::run(
        CaptureOptions {
            dir: dir.join("agent"),
            ffmpeg,
            devices: Box::new(Generated),
        },
        enrolment.clone(),
        stop.clone(),
    ));

    // Both feeds come up on the relay, and the setup page sees them run.
    until("both feeds are up on the relay", || async {
        feeds_of(&app, &admin, contest, user).await == ("up".into(), "up".into())
    })
    .await;
    until("the machine reports both feeds running", || async {
        let res = app
            .get_with_token(&studio(contest, "capture"), &admin)
            .await;
        let report = &res.body["agents"][0]["report"];
        report["cam_running"] == true
            && report["screen_running"] == true
            && report["cameras"] == json!(["Test Camera"])
    })
    .await;

    // A token read off the machine cannot replace its running feed.
    let res = app
        .post_without_token(
            &format!(
                "/api/v1/p/studio/api/plugins/studio/capture/beat?secret={}",
                enrolment.secret
            ),
            &json!({ "cameras": [], "screen": true, "cam_running": true,
                     "screen_running": true, "restarts": 0, "version": "test" }),
        )
        .await;
    let token = res.body["publish_token"].as_str().unwrap().to_string();
    let path = format!("c{contest}/u{user}/cam");
    let status = ask_relay(&path, "whip", &token).await;
    assert!(
        (400..500).contains(&status) && status != 401,
        "a second publisher passes the sign-in check and is refused: {status}"
    );
    assert_eq!(
        feeds_of(&app, &admin, contest, user).await,
        ("up".into(), "up".into())
    );

    // Stopped, the machine stops sending at its next beat.
    assign(true).await;
    until("both feeds are down", || async {
        feeds_of(&app, &admin, contest, user).await == ("down".into(), "down".into())
    })
    .await;
    until("the machine reports both feeds stopped", || async {
        let res = app
            .get_with_token(&studio(contest, "capture"), &admin)
            .await;
        let report = &res.body["agents"][0]["report"];
        report["cam_running"] == false && report["screen_running"] == false
    })
    .await;
    assign(false).await;
    until("both feeds are up again", || async {
        feeds_of(&app, &admin, contest, user).await == ("up".into(), "up".into())
    })
    .await;

    // Forgotten, the agent stops for good: no retry brings it back.
    let res = app
        .post_with_token(
            &studio(contest, &format!("capture/agents/{machine}/forget")),
            &json!({}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let ended = tokio::time::timeout(std::time::Duration::from_secs(30), agent)
        .await
        .expect("the forgotten agent stops")
        .unwrap();
    let error = ended.expect_err("a forgotten machine is refused");
    assert!(
        error.downcast_ref::<relay::Refused>().is_some(),
        "{error:#}"
    );
    stop.cancel();
    let _ = std::fs::remove_dir_all(dir);
}
