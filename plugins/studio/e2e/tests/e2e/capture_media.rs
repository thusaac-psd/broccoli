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

pub(crate) fn ffmpeg() -> PathBuf {
    let path = std::env::var_os("FFMPEG").expect(
        "FFMPEG names an ffmpeg with libx264 and RTSP output: \
         FFMPEG=ffmpeg cargo test -p studio-e2e",
    );
    PathBuf::from(path)
}

/// A test pattern in place of the machine's screen and webcam.
pub(crate) struct Generated;

pub(crate) fn pattern(size: (u32, u32), fps: u32) -> Input {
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

/// Whether the relay has `path` published, from MediaMTX's own API, which
/// listens on loopback.
async fn on_relay(path: &str) -> bool {
    let Ok(res) = reqwest::get(format!("http://127.0.0.1:9997/v3/paths/get/{path}")).await else {
        return false;
    };
    let body: serde_json::Value = res.json().await.unwrap_or_default();
    body["ready"] == true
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
            director: None,
            demand: None,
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
    // The token a beat from this machine gets, as a copy of its secret would.
    let publish_token = || {
        let (app, secret) = (&app, enrolment.secret.clone());
        async move {
            let res = app
                .post_without_token(
                    &format!("/api/v1/p/studio/api/plugins/studio/capture/beat?secret={secret}"),
                    &json!({ "cameras": [], "screen": true, "cam_running": true,
                             "screen_running": true, "restarts": 0, "version": "test" }),
                )
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            res.body["publish_token"].as_str().unwrap().to_string()
        }
    };

    let run_agent_with = |halt: CancellationToken, ffmpeg: PathBuf| {
        tokio::spawn(capture::run(
            CaptureOptions {
                dir: dir.join("agent"),
                ffmpeg,
                devices: Box::new(Generated),
                tee: true,
                meter: true,
                // Beside the suite's other tests, ffmpeg at the lowest priority
                // starves and the feeds never come up.
                lowest_priority: false,
                hub_spread: None,
            },
            enrolment.clone(),
            halt,
        ))
    };
    let run_agent = |halt: CancellationToken| run_agent_with(halt, ffmpeg.clone());
    let halt = CancellationToken::new();
    let agent = run_agent(halt.clone());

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
    // Each feed's small copy for the feed wall comes from the same capture.
    for kind in ["cam-thumb", "screen-thumb"] {
        let path = format!("c{contest}/u{user}/{kind}");
        until(&format!("{path} is up on the relay"), || on_relay(&path)).await;
    }

    // A token read off the machine cannot replace its running feed.
    let token = publish_token().await;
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

    // A publisher that ignores its orders is dropped by the relay once
    // staff stop the machine: it never beats, so only the relay ends it.
    halt.cancel();
    agent.await.unwrap().unwrap();
    until("both feeds are down after the agent quits", || async {
        feeds_of(&app, &admin, contest, user).await == ("down".into(), "down".into())
    })
    .await;
    let token = publish_token().await;
    let mut rogue = tokio::process::Command::new(&ffmpeg)
        .args(pattern((640, 360), 15).args)
        .args(capture::output_args(
            &Encode {
                width: 640,
                height: 360,
                fps: 15,
                kbps: 500,
                keyframe_secs: 1,
            },
            &capture::publish_url("rtsp://127.0.0.1:8554", &path, &token),
            None,
            false,
        ))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    until("the disobedient publisher is up", || async {
        feeds_of(&app, &admin, contest, user).await.0 == "up"
    })
    .await;
    assign(true).await;
    let exited = tokio::time::timeout(std::time::Duration::from_secs(30), rogue.wait())
        .await
        .expect("the relay drops the stopped machine's publisher");
    assert!(exited.is_ok());
    until("its feed is down", || async {
        feeds_of(&app, &admin, contest, user).await.0 == "down"
    })
    .await;
    assign(false).await;
    let halt = CancellationToken::new();
    let agent = run_agent(halt.clone());
    until("both feeds are up from the agent again", || async {
        feeds_of(&app, &admin, contest, user).await == ("up".into(), "up".into())
    })
    .await;

    // Screen activity is off unless the contest turns it on: the beat
    // carries no value and the screen's ffmpeg runs no meter.
    let report = || {
        let (app, admin) = (&app, admin.clone());
        async move {
            let res = app
                .get_with_token(&studio(contest, "capture"), &admin)
                .await;
            res.body["agents"][0]["report"].clone()
        }
    };
    let switch = |on: bool| {
        let (app, admin) = (&app, admin.clone());
        async move {
            let res = app
                .put_with_token(
                    &studio(contest, "capture"),
                    &json!({ "activity": on }),
                    &admin,
                )
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            assert_eq!(res.body["activity"], on, "{}", res.text);
        }
    };
    assert_eq!(report().await["activity"], Value::Null);
    // The team's notice says the screen's changes are counted only while
    // the switch is on.
    let notice = || {
        let (app, team_token) = (&app, team_token.clone());
        async move {
            let res = app
                .get_with_token(&studio(contest, "recording/notice"), &team_token)
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            assert_eq!(res.body["capture"], true, "{}", res.text);
            res.body["activity"].clone()
        }
    };
    assert_eq!(notice().await, false);
    // On, the screen's small copy also goes through the meter; a value
    // comes once a minute of baseline is in, which takes longer than the
    // relay's checks wait.
    switch(true).await;
    assert_eq!(notice().await, true);
    let started = tokio::time::Instant::now();
    let value = loop {
        if let Some(value) = report().await["activity"].as_f64() {
            break value;
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(150),
            "the beat carries the screen's activity a minute after the meter starts"
        );
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    };
    // The test pattern moves about the same every frame: it reads as its
    // own baseline. Unloaded, its 10 s level stays within 0.92 to 1.04 of
    // its median over 15 minutes. On a loaded runner ffmpeg's fps filter
    // repeats a frame it missed (a difference of 0) and the next carries two
    // frames' change, so the level strays further: 1.22 with the suite's
    // other tests running beside it. Typing reads 2.5 and more.
    assert!((0.7..=1.5).contains(&value), "{value}");
    for kind in ["screen", "screen-thumb"] {
        let path = format!("c{contest}/u{user}/{kind}");
        until(&format!("{path} is up with the meter on"), || {
            on_relay(&path)
        })
        .await;
    }
    // Off again, the value goes with the next beat.
    switch(false).await;
    assert_eq!(notice().await, false);
    until("the beat carries no activity once it is off", || async {
        report().await["activity"].is_null()
    })
    .await;

    // An ffmpeg that refuses the meter's graph still sends the screen. The
    // agent drops the meter after two stops at once, tries it again once
    // the screen has run healthy without it, and drops it for good, saying
    // so, only when it stops at once again: that takes over half a minute.
    halt.cancel();
    agent.await.unwrap().unwrap();
    let refusing = dir.join("ffmpeg-without-meter");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        &refusing,
        format!(
            "#!/bin/sh\ncase \"$*\" in *signalstats*) echo 'No such filter: signalstats' >&2; exit 1;; esac\nexec {} \"$@\"\n",
            ffmpeg.display()
        ),
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&refusing, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    switch(true).await;
    let halt = CancellationToken::new();
    let agent = run_agent_with(halt.clone(), refusing);
    let started = tokio::time::Instant::now();
    loop {
        let report = report().await;
        if report["no_meter"] == true && report["screen_running"] == true {
            break;
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(120),
            "the screen goes without the meter, which is shown to be the cause: {report}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    let path = format!("c{contest}/u{user}/screen");
    until(&format!("{path} is up without the meter"), || {
        on_relay(&path)
    })
    .await;
    assert_eq!(report().await["activity"], Value::Null);
    switch(false).await;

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
    halt.cancel();
    stop.cancel();
    let _ = std::fs::remove_dir_all(dir);
}
