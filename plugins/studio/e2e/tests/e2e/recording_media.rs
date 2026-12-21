//! Recording on the real relay: with a relay set, MediaMTX keeps the last
//! minutes of webcams for replays until staff choose; it records a team's
//! feeds once staff turn it on, a recorder that cannot write leaves the
//! live feeds alone, and a delete empties the disk. A replay token plays a
//! short, recent clip of one team's webcam and nothing else. Needs MediaMTX
//! and ffmpeg, as `capture_media` does.

use std::path::{Path, PathBuf};

use broccoli_feeds::capture::{self, CaptureOptions};
use broccoli_feeds::recording::{RECORDINGS, path_name};
use broccoli_feeds::relay::{self, MEDIAMTX_API, RelayOptions};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::capture_media::{Generated, ffmpeg};
use crate::common::E2eTestApp;
use crate::relay_media::{RELAY_PORTS, WEBRTC, make_key, mediamtx, until, with_key};

/// The port the relay plays recordings back on, as studio's config sets it.
const PLAYBACK_PORT: u16 = 9996;

fn studio(contest: i32, name: &str) -> String {
    format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/{name}")
}

/// The segment files under `dir`.
fn files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .flat_map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                files(&path)
            } else {
                vec![path]
            }
        })
        .collect()
}

/// MediaMTX's path entry for contest `contest`'s feeds of `kind`, as its
/// API says.
async fn entry(contest: i32, kind: &str) -> Value {
    let route = broccoli_feeds::recording::patch_route(&path_name(contest, kind))
        .replace("/patch/", "/get/");
    let Ok(res) = reqwest::get(format!("{MEDIAMTX_API}{route}")).await else {
        return Value::Null;
    };
    res.json().await.unwrap_or(Value::Null)
}

/// Whether MediaMTX records the path entry for contest `contest`'s feeds
/// of `kind`.
async fn records(contest: i32, kind: &str) -> bool {
    entry(contest, kind).await["record"] == true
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

#[tokio::test(flavor = "multi_thread")]
async fn the_relay_records_when_told_keeps_live_feeds_when_it_cannot_and_deletes_on_request() {
    let _ports = RELAY_PORTS.lock().await;
    let (mediamtx, ffmpeg) = (mediamtx(), ffmpeg());
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("recm_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let team = app.create_authenticated_user("recm_team", "pass1234").await;
    app.register_for_contest(contest, &team).await;

    let relay_key = make_key(&app, &admin, contest, "relay").await;
    let overlay = make_key(&app, &admin, contest, "overlay").await;
    let dir = std::env::temp_dir().join(format!("broccoli-recording-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let relay_dir = dir.join("relay");
    let recordings = relay_dir.join(RECORDINGS);
    let stop = CancellationToken::new();
    tokio::spawn(relay::run(
        RelayOptions {
            server: app.base_url.clone(),
            contest,
            key: relay_key,
            mediamtx,
            dir: relay_dir.clone(),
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

    // A machine sends its team's feeds.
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
    let halt = CancellationToken::new();
    tokio::spawn(capture::run(
        CaptureOptions {
            dir: dir.join("agent"),
            ffmpeg: ffmpeg.clone(),
            devices: Box::new(Generated),
            tee: true,
            meter: true,
            // Beside the suite's other tests, ffmpeg at the lowest priority
            // starves and the feeds never come up.
            lowest_priority: false,
            hub_spread: None,
        },
        enrolment,
        halt.clone(),
    ));
    let (_, body) = with_key(&app, &studio(contest, "feeds/token"), &overlay).await;
    let token = body["token"].as_str().unwrap().to_string();
    let cam = format!("c{contest}/u{user}/cam");
    let screen = format!("c{contest}/u{user}/screen");
    until("both feeds read live", || async {
        reads(&ffmpeg, &cam, &token).await && reads(&ffmpeg, &screen, &token).await
    })
    .await;

    // Until staff choose, a contest with a relay keeps replays: the last
    // ten minutes of webcams, and no screen.
    until("the relay reports its disk", || async {
        let res = app
            .get_with_token(&studio(contest, "recording"), &admin)
            .await;
        res.body["disk"]["total_bytes"].as_u64().unwrap_or(0) > 0
    })
    .await;
    let res = app
        .get_with_token(&studio(contest, "recording"), &admin)
        .await;
    assert_eq!(
        (&res.body["mode"], &res.body["chosen"]),
        (&json!("replays"), &json!(false)),
        "{}",
        res.text
    );
    // MediaMTX answers durations as Go writes them.
    until("MediaMTX keeps the webcams for replays", || async {
        entry(contest, "cam").await["recordDeleteAfter"] == "10m0s" && records(contest, "cam").await
    })
    .await;
    assert!(!records(contest, "screen").await);

    // Off, as staff choose, nothing is written, and what replays kept goes.
    let res = app
        .put_with_token(
            &studio(contest, "recording"),
            &json!({ "mode": "off", "retention_days": 7 }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    until("MediaMTX stops keeping replays", || async {
        !records(contest, "cam").await
    })
    .await;
    let res = app
        .post_with_token(&studio(contest, "recording/delete"), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    until("the relay deletes what replays kept", || async {
        let res = app
            .get_with_token(&studio(contest, "recording"), &admin)
            .await;
        res.body["delete_pending"] == false && res.body["deleted_ms"].is_number()
    })
    .await;
    assert!(files(&recordings).is_empty(), "{:?}", files(&recordings));
    let first_delete = app
        .get_with_token(&studio(contest, "recording"), &admin)
        .await
        .body["deleted_ms"]
        .clone();

    // The recorder cannot write: a file stands where its directory goes.
    std::fs::create_dir_all(&relay_dir).unwrap();
    let _ = std::fs::remove_dir_all(&recordings);
    std::fs::write(&recordings, b"in the way").unwrap();
    let res = app
        .put_with_token(
            &studio(contest, "recording"),
            &json!({ "mode": "both", "retention_days": 7 }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    until("MediaMTX records both feeds", || async {
        records(contest, "cam").await && records(contest, "screen").await
    })
    .await;
    // The live feeds keep reading while it fails.
    for _ in 0..3 {
        assert!(
            reads(&ffmpeg, &cam, &token).await,
            "the webcam stopped reading"
        );
        assert!(
            reads(&ffmpeg, &screen, &token).await,
            "the screen stopped reading"
        );
    }

    // With room to write, it records both feeds.
    std::fs::remove_file(&recordings).unwrap();
    until("segments of both feeds are written", || async {
        let written = files(&recordings);
        let of = |kind: &str| {
            written.iter().any(|file| {
                file.to_string_lossy()
                    .contains(&format!("/u{user}/{kind}/"))
            })
        };
        of("cam") && of("screen")
    })
    .await;
    assert!(reads(&ffmpeg, &cam, &token).await);

    // The footage is this user's alone: no file or directory under the
    // recordings is open to anyone else on the relay machine.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode();
        assert_eq!(mode(&recordings) & 0o777, 0o700);
        for file in files(&recordings) {
            assert_eq!(mode(&file) & 0o077, 0, "{}", file.display());
            assert_eq!(
                mode(file.parent().unwrap()) & 0o077,
                0,
                "{}",
                file.display()
            );
        }
    }

    // Staff play a team's recordings back with a playback token, sent in
    // the query as a video element does; a feed token plays nothing.
    let res = app
        .post_with_token(
            &studio(contest, &format!("recording/playback/{user}")),
            &json!({}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let playback = res.body["token"].as_str().unwrap().to_string();
    let list = |token: String| {
        let cam = cam.clone();
        async move {
            reqwest::get(format!(
                "http://127.0.0.1:{}/list?path={cam}&token={token}",
                PLAYBACK_PORT
            ))
            .await
            .unwrap()
        }
    };
    assert_eq!(list(token.clone()).await.status(), 401);
    let res = list(playback.clone()).await;
    assert_eq!(res.status(), 200);
    let spans: Value = res.json().await.unwrap();
    let start = spans[0]["start"].as_str().unwrap().to_string();
    let res = reqwest::Client::new()
        .get(format!("http://127.0.0.1:{PLAYBACK_PORT}/get"))
        .query(&[
            ("path", cam.as_str()),
            ("start", start.as_str()),
            ("duration", "1"),
            ("format", "fmp4"),
            ("token", playback.as_str()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    assert!(!res.bytes().await.unwrap().is_empty());

    // A delete stops recording, empties the disk, and says so.
    let res = app
        .post_with_token(&studio(contest, "recording/delete"), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    until("the relay deletes every recording", || async {
        let res = app
            .get_with_token(&studio(contest, "recording"), &admin)
            .await;
        res.body["delete_pending"] == false
            && res.body["deleted_ms"].is_number()
            && res.body["deleted_ms"] != first_delete
    })
    .await;
    let res = app
        .put_with_token(
            &studio(contest, "recording"),
            &json!({ "mode": "off", "retention_days": 7 }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    until("MediaMTX stops recording", || async {
        !records(contest, "cam").await && !records(contest, "screen").await
    })
    .await;
    let res = app
        .post_with_token(&studio(contest, "recording/delete"), &json!({}), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    until(
        "the relay deletes again and measures an empty disk",
        || async {
            let res = app
                .get_with_token(&studio(contest, "recording"), &admin)
                .await;
            res.body["delete_pending"] == false && res.body["disk"]["recorded_bytes"] == 0
        },
    )
    .await;
    assert!(files(&recordings).is_empty(), "{:?}", files(&recordings));
    assert!(reads(&ffmpeg, &cam, &token).await);

    halt.cancel();
    stop.cancel();
    let _ = std::fs::remove_dir_all(dir);
}

/// What MediaMTX's playback server answers `route` with `token` sent as an
/// overlay sends it: a bearer header, nothing in the address.
async fn play(route: &str, query: &[(&str, &str)], token: &str) -> reqwest::Response {
    reqwest::Client::new()
        .get(format!("http://127.0.0.1:{PLAYBACK_PORT}/{route}"))
        .query(query)
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
}

/// `at` as the relay's playback server reads a start.
fn rfc3339(at: chrono::DateTime<chrono::Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replay_token_plays_a_short_recent_clip_of_one_teams_webcam_and_nothing_else() {
    let _ports = RELAY_PORTS.lock().await;
    let (mediamtx, ffmpeg) = (mediamtx(), ffmpeg());
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("replay_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let team = app
        .create_authenticated_user("replay_team", "pass1234")
        .await;
    app.register_for_contest(contest, &team).await;
    let relay_key = make_key(&app, &admin, contest, "relay").await;
    let overlay = make_key(&app, &admin, contest, "overlay").await;
    let desk = make_key(&app, &admin, contest, "desk").await;
    let dir = std::env::temp_dir().join(format!("broccoli-replay-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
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
    let res = app
        .post_with_token(&studio(contest, "capture/code"), &json!({}), &admin)
        .await;
    let code = res.body["code"].as_str().unwrap().to_string();
    let user = res.body["teams"][0]["user_id"].as_i64().unwrap();
    let enrolment = capture::enrol(&app.base_url, &code, "lab-02")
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
    let halt = CancellationToken::new();
    tokio::spawn(capture::run(
        CaptureOptions {
            dir: dir.join("agent"),
            ffmpeg: ffmpeg.clone(),
            devices: Box::new(Generated),
            tee: true,
            meter: true,
            // Beside the suite's other tests, ffmpeg at the lowest priority
            // starves and the feeds never come up.
            lowest_priority: false,
            hub_spread: None,
        },
        enrolment,
        halt.clone(),
    ));
    let cam = format!("c{contest}/u{user}/cam");
    let screen = format!("c{contest}/u{user}/screen");

    // Replays keep the webcam by default. A staff playback token lists it
    // once 12 s are recorded: a replay's 10 s and the second it waits.
    let res = app
        .post_with_token(
            &studio(contest, &format!("recording/playback/{user}")),
            &json!({}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let staff = res.body["token"].as_str().unwrap().to_string();
    let end = |spans: &Value| -> Option<chrono::DateTime<chrono::Utc>> {
        let last = spans.as_array()?.last()?;
        let start: chrono::DateTime<chrono::Utc> = last["start"].as_str()?.parse().ok()?;
        let secs = last["duration"].as_f64()?;
        (secs >= 12.0).then(|| start + chrono::Duration::milliseconds((secs * 1000.0) as i64))
    };
    let ends = std::sync::Mutex::new(None);
    until("12 s of the webcam are recorded", || async {
        let res = play("list", &[("path", cam.as_str())], &staff).await;
        if res.status() != 200 {
            return false;
        }
        let found = end(&res.json().await.unwrap_or(Value::Null));
        *ends.lock().unwrap() = found;
        found.is_some()
    })
    .await;
    let ends = ends.into_inner().unwrap().unwrap();

    // No replay on air or in preview: no token.
    let token = |key: String| {
        let app = &app;
        async move { with_key(app, &studio(contest, "replay/token"), &key).await }
    };
    let (status, body) = token(overlay.clone()).await;
    assert_eq!(
        (status, &body["code"]),
        (409, &json!("studio.NO_REPLAY")),
        "{body}"
    );

    // A replay in preview (readied as the console readies an offered one,
    // which `replay` tests): the overlay key gets a token for that team's
    // webcam; the desk's key gets none.
    let replay = json!({ "scene": "replay", "params": { "team": user } });
    crate::suggestions::as_owner(
        &app,
        &format!(
            "INSERT INTO studio_show \
               (contest_id, version, program, preview, previous, held, changed_at, changed_by) \
             VALUES ({contest}, 1, '{{\"scene\":\"blank\",\"params\":{{}}}}', '{replay}', \
                     NULL, false, now(), 'test');"
        ),
    )
    .await;
    let (status, body) = token(desk).await;
    assert_eq!(
        (status, &body["code"]),
        (409, &json!("studio.NO_REPLAY")),
        "{body}"
    );
    let (status, body) = token(overlay.clone()).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["path"], json!(cam));
    assert_eq!(
        body["base"],
        json!(format!("http://127.0.0.1:{PLAYBACK_PORT}"))
    );
    let replay_token = body["token"].as_str().unwrap().to_string();

    // A browser asks first whether it may send the header, from the
    // overlay's own address.
    let res = reqwest::Client::new()
        .request(
            reqwest::Method::OPTIONS,
            format!("http://127.0.0.1:{PLAYBACK_PORT}/get"),
        )
        .header("Origin", app.base_url.as_str())
        .header("Access-Control-Request-Method", "GET")
        .header("Access-Control-Request-Headers", "authorization")
        .send()
        .await
        .unwrap();
    assert!(res.status().is_success(), "{}", res.status());
    let allowed = |name: &str| {
        res.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase()
    };
    assert!(
        allowed("access-control-allow-origin") == "*"
            || allowed("access-control-allow-origin") == app.base_url.to_ascii_lowercase(),
        "{:?}",
        res.headers()
    );
    assert!(
        allowed("access-control-allow-headers").contains("authorization"),
        "{:?}",
        res.headers()
    );

    // The clip: the last recorded 10 s but one, whole.
    let start = rfc3339(ends - chrono::Duration::seconds(11));
    let res = play("list", &[("path", cam.as_str())], &replay_token).await;
    assert_eq!(res.status(), 200);
    let res = play(
        "get",
        &[
            ("path", cam.as_str()),
            ("start", start.as_str()),
            ("duration", "10"),
            ("format", "fmp4"),
        ],
        &replay_token,
    )
    .await;
    assert_eq!(res.status(), 200);
    let clip = dir.join("clip.mp4");
    std::fs::write(&clip, res.bytes().await.unwrap()).unwrap();
    let probe = tokio::process::Command::new(ffmpeg.with_file_name("ffprobe"))
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(&clip)
        .output()
        .await
        .unwrap();
    let secs: f64 = String::from_utf8_lossy(&probe.stdout)
        .trim()
        .parse()
        .unwrap();
    assert!((9.8..=10.2).contains(&secs), "the clip lasts {secs} s");

    // Nothing else: longer than 15 s, older than the replays keep, the
    // team's screen, another team's webcam, or the webcam live.
    let ask = |path: String, start: String, duration: &'static str| {
        let replay_token = replay_token.clone();
        async move {
            play(
                "get",
                &[
                    ("path", path.as_str()),
                    ("start", start.as_str()),
                    ("duration", duration),
                    ("format", "fmp4"),
                ],
                &replay_token,
            )
            .await
            .status()
        }
    };
    assert_eq!(ask(cam.clone(), start.clone(), "16").await, 401);
    let old = rfc3339(chrono::Utc::now() - chrono::Duration::minutes(20));
    assert_eq!(ask(cam.clone(), old, "10").await, 401);
    assert_eq!(ask(screen.clone(), start.clone(), "10").await, 401);
    let other = format!("c{contest}/u{}/cam", user + 1000);
    assert_eq!(ask(other, start.clone(), "10").await, 401);
    // A start that is no time is refused before any database reads it, and
    // the token still plays its clip after.
    for odd in ["yesterday", "2026-02-30T20:00:00Z", "1' OR '1'='1"] {
        assert_eq!(ask(cam.clone(), odd.into(), "10").await, 401, "{odd}");
    }
    assert_eq!(ask(cam.clone(), start.clone(), "10").await, 200);
    assert!(!reads(&ffmpeg, &cam, &replay_token).await);
    assert_eq!(
        play("list", &[("path", screen.as_str())], &replay_token)
            .await
            .status(),
        401
    );

    // Each replay token is logged as a replay among who opened which
    // team's recordings.
    let res = app
        .get_with_token(&studio(contest, "recording"), &admin)
        .await;
    let viewers: Vec<&str> = res.body["playbacks"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["viewer"].as_str())
        .collect();
    assert_eq!(viewers, ["replay", "replay_admin"], "{}", res.text);

    halt.cancel();
    stop.cancel();
    let _ = std::fs::remove_dir_all(dir);
}
