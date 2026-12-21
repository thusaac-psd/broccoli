//! On-demand feeds end to end: a machine sends its small copies all the
//! time and a full feed only while studio says it may be shown soon, through
//! the relay's order hub, and falls back to everything full when it cannot
//! hear the hub. Covers a hub that is down, a relay restart, a cut during
//! warm-up, a read of a cold feed (the relay's safety net), the event stream
//! down, an agent restart and screens kept off the air. Needs MediaMTX and
//! ffmpeg: `MEDIAMTX="$(scripts/fetch-mediamtx.sh)" FFMPEG=ffmpeg`.

use std::path::Path;
use std::time::{Duration, Instant};

use broccoli_feeds::capture::{self, CaptureOptions};
use broccoli_feeds::relay::{self, RelayOptions};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

use crate::capture_media::{Generated, ffmpeg};
use crate::common::E2eTestApp;
use crate::relay_media::{RELAY_PORTS, WEBRTC, make_key, mediamtx, until, with_key};
use crate::suggestions::{as_owner, post, send};

fn studio(contest: i32, name: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/{name}")
}

/// Whether the relay has `path` published, from MediaMTX's own API.
async fn on_relay(path: &str) -> bool {
    let Ok(res) = reqwest::get(format!("http://127.0.0.1:9997/v3/paths/get/{path}")).await else {
        return false;
    };
    let body: Value = res.json().await.unwrap_or_default();
    body["ready"] == true
}

/// Reads one frame of `path` off the relay over RTSP with `token`, as an
/// OBS media source would; true when it came.
async fn reads(ffmpeg: &Path, path: &str, token: &str) -> bool {
    tokio::process::Command::new(ffmpeg)
        .args(["-v", "error", "-rtsp_transport", "tcp", "-i"])
        .arg(format!("rtsp://read:{token}@127.0.0.1:8554/{path}"))
        .args(["-frames:v", "1", "-f", "null", "-"])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .status()
        .await
        .is_ok_and(|status| status.success())
}

/// A stand-in on the hub's port that answers every request 503, as a hub
/// that is up but broken would, until `stop`.
async fn broken_hub(stop: CancellationToken) -> tokio::task::JoinHandle<()> {
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", 8890))
        .await
        .expect("the hub's port is free");
    tokio::spawn(async move {
        loop {
            let accepted = tokio::select! {
                () = stop.cancelled() => return,
                accepted = listener.accept() => accepted,
            };
            let Ok((mut socket, _)) = accepted else {
                continue;
            };
            tokio::spawn(async move {
                let mut buffer = [0u8; 4096];
                let _ = socket.read(&mut buffer).await;
                let _ = socket
                    .write_all(
                        b"HTTP/1.1 503 Service Unavailable\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                    )
                    .await;
            });
        }
    })
}

/// What MediaMTX runs for a read of a cold feed: this test binary, running
/// [`demand_from_mediamtx`] alone.
fn demand_command() -> String {
    let exe = std::env::current_exe().unwrap();
    format!(
        "{} on_demand_media::demand_from_mediamtx --exact --ignored --test-threads=1",
        exe.display()
    )
}

/// Holds a demand for the path MediaMTX names in `MTX_PATH` on the hub, as
/// `broccoli-feeds relay demand` does, until MediaMTX stops it. Run only by
/// MediaMTX, through [`demand_command`]; run any other way it has no path and
/// returns at once.
#[tokio::test]
#[ignore = "run by MediaMTX for a demand"]
async fn demand_from_mediamtx() {
    let Ok(path) = std::env::var("MTX_PATH") else {
        return;
    };
    broccoli_feeds::hub::hold_demand(8890, &path).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_feed_goes_full_only_while_it_may_be_shown_and_everything_goes_full_without_the_hub() {
    let _ports = RELAY_PORTS.lock().await;
    let (mediamtx, ffmpeg) = (mediamtx(), ffmpeg());
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("od_admin", "pass1234", "admin")
        .await;
    let live = |on: bool| {
        let (app, admin) = (&app, admin.clone());
        async move {
            let res = app
                .put_with_token(
                    "/api/v1/admin/settings/live-updates",
                    &json!({ "on": on }),
                    &admin,
                )
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
        }
    };
    live(true).await;
    app.live_updates_serving().await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let team = app.create_authenticated_user("od_team", "pass1234").await;
    app.register_for_contest(contest, &team).await;
    // Nothing recorded, so only what may be shown goes full.
    let res = app
        .put_with_token(
            &studio(contest, "recording"),
            &json!({ "mode": "off", "retention_days": 30 }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .put_with_token(
            &studio(contest, "feeds"),
            &json!({ "relay_url": WEBRTC }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    // The machine enrols and staff give it its team; on-demand is on.
    let res = app
        .post_with_token(&studio(contest, "capture/code"), &json!({}), &admin)
        .await;
    let code = res.body["code"].as_str().unwrap().to_string();
    let user = res.body["teams"][0]["user_id"].as_i64().unwrap();
    let enrolment = capture::enrol(&app.base_url, &code, "lab-01")
        .await
        .unwrap();
    let res = app
        .get_with_token(&studio(contest, "capture"), &admin)
        .await;
    let machine = res.body["agents"][0]["id"].as_i64().unwrap();
    let res = app
        .put_with_token(
            &studio(contest, &format!("capture/agents/{machine}")),
            &json!({ "user_id": user, "stopped": false }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    as_owner(
        &app,
        &format!(
            "UPDATE plugin_studio.studio_capture SET on_demand = true WHERE contest_id = {contest};"
        ),
    )
    .await;

    let cam = format!("c{contest}/u{user}/cam");
    let screen = format!("c{contest}/u{user}/screen");
    let state = || {
        let (app, admin) = (&app, admin.clone());
        async move {
            let res = app
                .get_with_token(&studio(contest, "relay/feeds"), &admin)
                .await;
            let team = res.body["teams"]
                .as_array()
                .and_then(|teams| teams.iter().find(|t| t["user_id"] == user).cloned())
                .unwrap_or(Value::Null);
            let of = |feed: &str| team[feed]["state"].as_str().unwrap_or("").to_string();
            (of("cam"), of("screen"))
        }
    };
    let report = || {
        let (app, admin) = (&app, admin.clone());
        async move {
            let res = app
                .get_with_token(&studio(contest, "capture"), &admin)
                .await;
            res.body["agents"][0]["report"].clone()
        }
    };
    // The show, moved by hand: each move reads the show's version first.
    let director = |name: &'static str, shot: Option<Value>| {
        let (app, admin) = (&app, admin.clone());
        async move {
            let show = app.get_with_token(&studio(contest, "show"), &admin).await;
            let version = show.body["version"].as_i64().unwrap();
            let mut body = json!({ "version": version });
            if let Some(shot) = shot {
                body["shot"] = shot;
            }
            let res = app
                .post_with_token(&studio(contest, name), &body, &admin)
                .await;
            assert_eq!(res.status, 200, "{name}: {}", res.text);
        }
    };
    let team_shot = json!({ "scene": "team", "params": { "team": user } });
    let board_shot = json!({ "scene": "board" });
    // Off the show and past its linger: the team has no reason to be warm.
    let let_go = || {
        let app = &app;
        let board_shot = board_shot.clone();
        async move {
            director("preview", Some(board_shot)).await;
            director("take", None).await;
            director("preview", Some(json!({ "scene": "blank" }))).await;
            as_owner(
                app,
                &format!(
                    "UPDATE plugin_studio.studio_warm SET last_at = now() - interval '1 minute' \
                     WHERE contest_id = {contest};"
                ),
            )
            .await;
        }
    };

    let relay_key = make_key(&app, &admin, contest, "relay").await;
    let dir = std::env::temp_dir().join(format!("broccoli-on-demand-e2e-{}", std::process::id()));
    let start_relay = |stop: CancellationToken| {
        tokio::spawn(relay::run(
            RelayOptions {
                server: app.base_url.clone(),
                contest,
                key: relay_key.clone(),
                mediamtx: mediamtx.clone(),
                dir: dir.join("relay"),
                take_over: true,
                source: "relay".into(),
                director: None,
                // MediaMTX runs this test binary for a demand, which holds
                // it on the hub as `broccoli-feeds relay demand` does.
                demand: Some(demand_command()),
            },
            stop,
        ))
    };
    let start_agent = |halt: CancellationToken| {
        tokio::spawn(capture::run(
            CaptureOptions {
                dir: dir.join("agent"),
                ffmpeg: ffmpeg.clone(),
                devices: Box::new(Generated),
                tee: true,
                meter: false,
                lowest_priority: false,
                // No random spread: the waits are the fallback's own five
                // seconds each way.
                hub_spread: Some(Duration::ZERO),
            },
            enrolment.clone(),
            halt,
        ))
    };

    // The hub is down: something else answers on its port with errors. The
    // machine sends everything, and says why.
    let blocker_stop = CancellationToken::new();
    let blocker = broken_hub(blocker_stop.clone()).await;
    let relay_stop = CancellationToken::new();
    let running_relay = start_relay(relay_stop.clone());
    until("the relay serves WebRTC", || async {
        let addr = WEBRTC.trim_start_matches("http://");
        tokio::net::TcpStream::connect(addr).await.is_ok()
    })
    .await;
    let halt = CancellationToken::new();
    let agent = start_agent(halt.clone());
    until("both full feeds are up with the hub down", || async {
        on_relay(&cam).await && on_relay(&screen).await
    })
    .await;
    until("the machine says why it sends everything", || async {
        let why = report().await["fallback"]
            .as_str()
            .unwrap_or("")
            .to_string();
        why.contains(":8890") && why.contains("503")
    })
    .await;

    // The relay restarts with its hub: the machine hears it and, five
    // seconds on, sends only its small copies.
    relay_stop.cancel();
    running_relay.await.unwrap().unwrap();
    blocker_stop.cancel();
    blocker.await.unwrap();
    let relay_stop = CancellationToken::new();
    let running_relay = start_relay(relay_stop.clone());
    until("the machine holds the hub", || async {
        report().await["hub"] == true
    })
    .await;
    until("both full feeds cool", || async {
        state().await == ("cold".into(), "cold".into())
    })
    .await;
    for thumb in ["cam-thumb", "screen-thumb"] {
        assert!(
            on_relay(&format!("c{contest}/u{user}/{thumb}")).await,
            "{thumb}"
        );
    }
    until("the machine no longer says it sends everything", || async {
        report().await["fallback"].is_null()
    })
    .await;

    // A cut straight to the cold team, during its warm-up: both full feeds
    // come up within the warm-up.
    let cut = Instant::now();
    director("preview", Some(team_shot.clone())).await;
    director("take", None).await;
    until("both full feeds warm after the cut", || async {
        on_relay(&cam).await && on_relay(&screen).await
    })
    .await;
    println!("cut to full feeds up: {:?}", cut.elapsed());
    until("both feeds read up", || async {
        state().await == ("up".into(), "up".into())
    })
    .await;

    // Off the show and past its linger, it cools again.
    let_go().await;
    until("both full feeds cool after the show moves on", || async {
        state().await == ("cold".into(), "cold".into())
    })
    .await;

    // Read by hand while cold (an OBS source, a hand take before the set
    // names it): the relay's safety net warms it for the reader.
    let overlay = make_key(&app, &admin, contest, "overlay").await;
    let (_, body) = with_key(&app, &studio(contest, "feeds/token"), &overlay).await;
    let token = body["token"].as_str().unwrap().to_string();
    let asked = Instant::now();
    assert!(
        reads(&ffmpeg, &cam, &token).await,
        "a read of a cold feed waits for it"
    );
    println!("read of a cold feed answered in {:?}", asked.elapsed());
    until("the webcam cools once its reader leaves", || async {
        !on_relay(&cam).await
    })
    .await;
    until("and reads cold", || async { state().await.0 == "cold" }).await;

    // The event stream is down: the relay still hears the set with its
    // report every two seconds.
    live(false).await;
    let previewed = Instant::now();
    director("preview", Some(team_shot.clone())).await;
    until("the webcam warms by the report alone", || async {
        on_relay(&cam).await
    })
    .await;
    println!(
        "preview to full webcam with the stream down: {:?}",
        previewed.elapsed()
    );
    live(true).await;

    // Screens kept off the air: a warm team sends its webcam full and its
    // screen small.
    let director_key = make_key(&app, &admin, contest, "director").await;
    let mut held = post(json!([]));
    held["screens"] = json!(false);
    let res = send(
        &app,
        "POST",
        &studio(contest, "suggestions"),
        &director_key,
        &held,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    until("the screen cools while the webcam stays", || async {
        state().await == ("up".into(), "cold".into())
    })
    .await;

    // The agent restarts.
    let_go().await;
    until("both full feeds cool before the restart", || async {
        state().await == ("cold".into(), "cold".into())
    })
    .await;
    halt.cancel();
    agent.await.unwrap().unwrap();
    let halt = CancellationToken::new();
    let agent = start_agent(halt.clone());
    // A machine that starts sends nothing full until the hub answers, and
    // then follows it at once: a lab rebooting its machines adds only small
    // copies.
    until("the restarted machine holds the hub", || async {
        report().await["hub"] == true
    })
    .await;
    for thumb in ["cam-thumb", "screen-thumb"] {
        let path = format!("c{contest}/u{user}/{thumb}");
        until(&format!("{path} is back"), || on_relay(&path)).await;
    }
    until("and its full feeds stay cold", || async {
        state().await == ("cold".into(), "cold".into())
    })
    .await;

    halt.cancel();
    agent.await.unwrap().unwrap();
    relay_stop.cancel();
    running_relay.await.unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
