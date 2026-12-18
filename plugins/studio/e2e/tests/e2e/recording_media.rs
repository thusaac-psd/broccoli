//! Recording on the real relay: MediaMTX records a team's feeds once staff
//! turn it on, a recorder that cannot write leaves the live feeds alone,
//! and a delete empties the disk. Needs MediaMTX and ffmpeg, as
//! `capture_media` does.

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

/// Whether MediaMTX records the path entry for contest `contest`'s feeds
/// of `kind`, as its API says.
async fn records(contest: i32, kind: &str) -> bool {
    let route = broccoli_feeds::recording::patch_route(&path_name(contest, kind))
        .replace("/patch/", "/get/");
    let Ok(res) = reqwest::get(format!("{MEDIAMTX_API}{route}")).await else {
        return false;
    };
    let body: Value = res.json().await.unwrap_or(Value::Null);
    body["record"] == true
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

    // Off, nothing is written, and the page knows the relay's disk.
    until("the relay reports its disk", || async {
        let res = app
            .get_with_token(&studio(contest, "recording"), &admin)
            .await;
        res.body["disk"]["total_bytes"].as_u64().unwrap_or(0) > 0
    })
    .await;
    assert!(!records(contest, "cam").await);
    assert!(files(&recordings).is_empty(), "{:?}", files(&recordings));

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
        res.body["delete_pending"] == false && res.body["deleted_ms"].is_number()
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
