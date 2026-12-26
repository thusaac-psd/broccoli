//! A replay's clip end to end: a team's machine keeps its webcam in memory,
//! the relay's hub orders the seconds around a verdict from it, and the clip
//! that comes back is those seconds by the server's clock. Needs MediaMTX and
//! ffmpeg: `MEDIAMTX="$(scripts/fetch-mediamtx.sh)" FFMPEG=ffmpeg`.

use std::path::Path;
use std::time::Duration;

use broccoli_feeds::capture::{self, CaptureOptions, Encode};
use broccoli_feeds::devices::{Camera, Devices, Input};
use broccoli_feeds::relay::{self, RelayOptions};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::capture_media::{ffmpeg, pattern};
use crate::common::E2eTestApp;
use crate::relay_media::{RELAY_PORTS, WEBRTC, make_key, mediamtx, until};
use crate::suggestions::as_owner;

fn studio(contest: i32, name: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/{name}")
}

/// A webcam that films a clock: white in even seconds of this machine's
/// time and black in odd ones. Each frame carries the time it was filmed, as
/// a webcam's do, so a busy machine films late but never stamps a frame wrong.
struct Clock;

impl Devices for Clock {
    fn screen(&self, encode: &Encode) -> Result<Input, String> {
        Ok(pattern((1920, 1080), encode.fps))
    }

    fn cameras(&self, encode: &Encode) -> Vec<Camera> {
        let film = format!(
            "color=c=gray:size=1280x720:rate={},realtime,\
             setpts='(RTCTIME-RTCSTART)/(TB*1000000)',\
             eq=eval=frame:brightness='if(lt(mod(time(0),2),1),1,-1)'",
            encode.fps
        );
        let input = Input {
            args: ["-f", "lavfi", "-i", &film].map(String::from).to_vec(),
            env: Vec::new(),
        };
        vec![Camera {
            name: "Clock".into(),
            preferred: input.clone(),
            plain: input,
        }]
    }
}

/// The brightness of each frame `clip` shows, with when it shows it, in
/// milliseconds: a player skips the frames before 0, which only carry the
/// first keyframe.
async fn film_of(ffmpeg: &Path, clip: &Path) -> Vec<(f64, bool)> {
    let out = tokio::process::Command::new(ffmpeg)
        .args(["-v", "error", "-copyts", "-i"])
        .arg(clip)
        .args([
            "-vf",
            "scale=2:2,signalstats,metadata=mode=print:key=lavfi.signalstats.YAVG:file=-",
            "-fps_mode",
            "passthrough",
            "-f",
            "null",
            "-",
        ])
        .output()
        .await
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    let after = |line: &str, mark: &str| -> Option<f64> {
        line.split_once(mark)?
            .1
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    };
    let mut film = Vec::new();
    let mut at = 0.0;
    for line in text.lines() {
        if let Some(seconds) = after(line, "pts_time:") {
            at = seconds * 1000.0;
        } else if let Some(luma) = after(line, "YAVG=")
            && at >= 0.0
        {
            film.push((at, luma > 128.0));
        }
    }
    film
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replays_clip_is_the_seconds_around_the_verdict_by_the_servers_clock() {
    let _ports = RELAY_PORTS.lock().await;
    let (mediamtx, ffmpeg) = (mediamtx(), ffmpeg());
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("clip_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let team = app.create_authenticated_user("clip_team", "pass1234").await;
    app.register_for_contest(contest, &team).await;
    let res = app
        .put_with_token(
            &studio(contest, "feeds"),
            &json!({ "relay_url": WEBRTC }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .post_with_token(&studio(contest, "capture/code"), &json!({}), &admin)
        .await;
    let code = res.body["code"].as_str().unwrap().to_string();
    let user = res.body["teams"][0]["user_id"].as_i64().unwrap();
    let enrolment = capture::enrol(&app.base_url, &code, "lab-01", None)
        .await
        .unwrap();
    let capture_route = studio(contest, "capture");
    let capture = || app.get_with_token(&capture_route, &admin);
    let machine = capture().await.body["agents"][0]["id"].as_i64().unwrap();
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

    let dir = std::env::temp_dir().join(format!("broccoli-replay-e2e-{}", std::process::id()));
    let stop = CancellationToken::new();
    let relay = tokio::spawn(relay::run(
        RelayOptions {
            server: app.base_url.clone(),
            contest,
            key: make_key(&app, &admin, contest, "relay").await,
            mediamtx,
            dir: dir.join("relay"),
            take_over: true,
            source: "relay".into(),
            director: None,
            demand: Some("true".into()),
        },
        stop.clone(),
    ));
    // The relay is up first, so the small copy is never lost: getting it back
    // restarts the feed, which breaks the kept footage.
    until("the relay serves WebRTC", || async {
        let addr = WEBRTC.trim_start_matches("http://");
        tokio::net::TcpStream::connect(addr).await.is_ok()
    })
    .await;
    let agent = tokio::spawn(capture::run(
        CaptureOptions {
            dir: dir.join("agent"),
            ffmpeg: ffmpeg.clone(),
            devices: Box::new(Clock),
            tee: true,
            meter: false,
            hub_spread: Some(Duration::ZERO),
        },
        enrolment,
        stop.clone(),
    ));
    until("the machine keeps ten seconds of its webcam", || async {
        let report = capture().await.body["agents"][0]["report"].clone();
        report["hub"] == true && report["replay_secs"].as_f64().is_some_and(|s| s > 10.0)
    })
    .await;

    // The story goes on air before the clip's end was filmed.
    let version = app
        .get_with_token(&studio(contest, "show"), &admin)
        .await
        .body["version"]
        .as_i64()
        .unwrap();
    let res = app
        .post_with_token(
            &studio(contest, "preview"),
            &json!({ "version": version, "shot": { "scene": "board" } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let verdict = chrono::Utc::now().timestamp_millis() - 1_500;
    let replay = json!({
        "scene": "replay", "params": { "team": user, "verdict_at_ms": verdict },
    });
    as_owner(
        &app,
        &format!(
            "UPDATE plugin_studio.studio_show SET preview = '{replay}' \
             WHERE contest_id = {contest};"
        ),
    )
    .await;
    let token = app
        .get_with_token(&studio(contest, "replay/token"), &admin)
        .await
        .body["token"]
        .as_str()
        .unwrap()
        .to_string();
    let client = reqwest::Client::new();
    let clip = || {
        client
            .get("http://127.0.0.1:8890/clip")
            .query(&[("user", user), ("verdict", verdict)])
            .bearer_auth(&token)
            .send()
    };
    until("the clip is on the relay", || async {
        clip().await.is_ok_and(|res| res.status().is_success())
    })
    .await;
    let late = chrono::Utc::now().timestamp_millis() - (verdict + 7_000);
    println!("the clip was on the relay {late} ms after its end");
    let bytes = clip().await.unwrap().bytes().await.unwrap();
    println!("the clip is {} bytes", bytes.len());
    let file = dir.join("clip.mp4");
    std::fs::write(&file, &bytes).unwrap();

    // Each change of the clock's second, by the clip's own time from 3 s
    // before the verdict, falls on a whole second of the server's. The
    // agent takes a frame to be filmed 80 ms before its packets arrive, so a
    // turn is at most that early; encoding on a busy machine makes it later.
    let film = film_of(&ffmpeg, &file).await;
    let (first, last) = (film[0].0, film[film.len() - 1].0);
    assert!(
        first.abs() < 50.0 && (last - 10_000.0).abs() < 100.0,
        "from {first} to {last} ms"
    );
    let turns: Vec<(f64, bool)> = film
        .windows(2)
        .filter(|pair| pair[0].1 != pair[1].1)
        .map(|pair| (pair[1].0, pair[1].1))
        .collect();
    assert!((9..=11).contains(&turns.len()), "{turns:?}");
    for (at, white) in turns {
        let server = (verdict - 3_000) as f64 + at;
        let second = (server / 1000.0).round();
        let off = server - second * 1000.0;
        println!("a second turned {off:.0} ms off");
        assert!(
            (-100.0..400.0).contains(&off),
            "a second turned {off} ms off"
        );
        assert_eq!((second as i64) % 2 == 0, white, "the wrong second");
    }

    // The machine wrote none of it to its disk.
    let left: Vec<_> = std::fs::read_dir(dir.join("agent"))
        .map(|files| files.flatten().map(|f| f.path()).collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "{left:?}");

    stop.cancel();
    agent.await.unwrap().unwrap();
    relay.await.unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
