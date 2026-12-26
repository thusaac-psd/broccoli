//! The media relay end to end: `broccoli-feeds relay` runs MediaMTX on the
//! config studio generates, and MediaMTX asks studio before every read and
//! publish. Needs MediaMTX: `MEDIAMTX="$(scripts/fetch-mediamtx.sh)"`.

use std::path::PathBuf;
use std::time::Duration;

use broccoli_feeds::relay::{self, Ended, RelayOptions};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::common::E2eTestApp;

/// Where MediaMTX serves WHEP and WHIP, as studio's config sets it.
pub(crate) const WEBRTC: &str = "http://127.0.0.1:8889";

/// How long the relay may take to start, report and come up.
pub(crate) const READY_WITHIN: Duration = Duration::from_secs(30);

/// MediaMTX listens on fixed ports, so one relay test runs at a time.
pub(crate) static RELAY_PORTS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(crate) fn mediamtx() -> PathBuf {
    let path = std::env::var_os("MEDIAMTX").expect(
        "MEDIAMTX names the MediaMTX executable: \
         MEDIAMTX=\"$(scripts/fetch-mediamtx.sh)\" cargo test -p studio-e2e",
    );
    PathBuf::from(path)
}

pub(crate) async fn make_key(app: &E2eTestApp, admin: &str, contest: i32, scope: &str) -> String {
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

pub(crate) async fn with_key(app: &E2eTestApp, path: &str, key: &str) -> (u16, Value) {
    let res = app
        .client
        .get(format!("{}{path}", app.base_url))
        .header("X-Broadcast-Key", key)
        .send()
        .await
        .unwrap();
    let status = res.status().as_u16();
    (status, res.json().await.unwrap_or(Value::Null))
}

/// Asks the relay for `path` over WebRTC (`whep` to read, `whip` to
/// publish) with `token`, answering its status. The offer is never played:
/// the sign-in check comes first, and with no team publishing a read that
/// passes it finds no stream.
pub(crate) async fn ask_relay(path: &str, how: &str, token: &str) -> u16 {
    let mut ask = reqwest::Client::new()
        .post(format!("{WEBRTC}/{path}/{how}"))
        .header("Content-Type", "application/sdp")
        .body("v=0\r\n");
    if !token.is_empty() {
        ask = ask.bearer_auth(token);
    }
    ask.send().await.unwrap().status().as_u16()
}

/// Polls `check` until it holds, failing past [`READY_WITHIN`]: the relay is
/// another process, which starts in its own time.
pub(crate) async fn until<F, Fut>(what: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let started = tokio::time::Instant::now();
    while !check().await {
        assert!(started.elapsed() < READY_WITHIN, "{what}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_relay_lets_only_a_current_feed_token_read_and_stops_once_taken_over() {
    let _ports = RELAY_PORTS.lock().await;
    let mediamtx = mediamtx();
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("media_admin", "pass1234", "admin")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let other = app
        .create_typed_contest(&admin, "Warm-up", "ioi", true, false)
        .await;
    let overlay = make_key(&app, &admin, contest, "overlay").await;
    let relay_key = make_key(&app, &admin, contest, "relay").await;
    let other_overlay = make_key(&app, &admin, other, "overlay").await;
    let dir = std::env::temp_dir().join(format!("broccoli-feeds-e2e-{}", std::process::id()));

    let stop = CancellationToken::new();
    let running = tokio::spawn(relay::run(
        RelayOptions {
            server: app.base_url.clone(),
            contest,
            key: relay_key.clone(),
            mediamtx,
            dir: dir.clone(),
            take_over: false,
            source: "relay".into(),
            director: None,
            demand: None,
        },
        stop.clone(),
    ));

    // It reports to Broccoli as a source of kind `relay`.
    let health = format!("/api/v1/contests/{contest}/broadcast/health");
    until("the relay reports as a live source", || async {
        let (_, body) = with_key(&app, &health, &overlay).await;
        body["sources"].as_array().is_some_and(|sources| {
            sources.iter().any(|source| {
                source["source"] == "relay"
                    && source["kind"] == "relay"
                    && source["health"] == "live"
            })
        })
    })
    .await;

    // MediaMTX answers its API before its WebRTC listener is up.
    until("the relay serves WebRTC", || async {
        let addr = WEBRTC.trim_start_matches("http://");
        tokio::net::TcpStream::connect(addr).await.is_ok()
    })
    .await;

    // Its report reaches the setup page, with the machine's own addresses
    // as WHEP addresses to pick from.
    let feeds = format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/relay/feeds");
    let res = app.get_with_token(&feeds, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(res.body["heard_secs_ago"].is_number(), "{}", res.text);
    let addresses = res.body["addresses"].as_array().expect("addresses");
    assert!(
        addresses.iter().all(|address| address
            .as_str()
            .is_some_and(|a| a.starts_with("http://") && a.ends_with(":8889"))),
        "{}",
        res.text
    );

    // A feed token of the contest passes the sign-in check; with no team
    // publishing, MediaMTX then finds no stream.
    let feed = format!("c{contest}/u7/cam");
    let (_, body) = with_key(
        &app,
        &format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/feeds/token"),
        &overlay,
    )
    .await;
    let token = body["token"].as_str().unwrap().to_string();
    let (_, body) = with_key(
        &app,
        &format!("/api/v1/p/studio/api/plugins/studio/contests/{other}/feeds/token"),
        &other_overlay,
    )
    .await;
    let other_token = body["token"].as_str().unwrap().to_string();
    until("MediaMTX answers reads", || async {
        ask_relay(&feed, "whep", &token).await == 404
    })
    .await;

    // Everything else is refused at the check.
    for (what, path, how, token) in [
        ("no token", feed.as_str(), "whep", ""),
        ("a forged token", &feed, "whep", "0123456789abcdef"),
        ("another contest's token", &feed, "whep", &other_token),
        ("a publish", &feed, "whip", &token),
    ] {
        assert_eq!(ask_relay(path, how, token).await, 401, "{what}");
    }
    // A path that is no team feed is not served at all.
    for path in [
        "all",
        &format!("c{other}/u7/cam"),
        &format!("c{contest}/team/cam"),
    ] {
        assert_eq!(ask_relay(path, "whep", &token).await, 400, "{path}");
    }

    // While this relay reports, another is refused. The same relay
    // restarted on its machine, which sends the instance id it keeps in its
    // directory, gets back in at once; this run, now stale, stops.
    let config = format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/relay/config");
    let own = std::fs::read_to_string(dir.join("instance")).unwrap();
    let other = "0123456789abcdef0123456789abcdef";
    assert_ne!(own, other);
    let (status, body) = with_key(&app, &config, &relay_key).await;
    assert_eq!(status, 409, "{body}");
    let (status, body) = with_key(&app, &format!("{config}?instance={other}"), &relay_key).await;
    assert_eq!(status, 409, "{body}");
    let (status, body) = with_key(&app, &format!("{config}?instance={own}"), &relay_key).await;
    assert_eq!(status, 200, "{body}");
    let ended = tokio::time::timeout(READY_WITHIN, running)
        .await
        .expect("the stale relay stops")
        .unwrap()
        .unwrap();
    assert_eq!(ended, Ended::Replaced);

    // Another machine still waits, unless it takes over.
    let (status, body) = with_key(&app, &format!("{config}?instance={other}"), &relay_key).await;
    assert_eq!(status, 409, "{body}");
    let (status, body) = with_key(
        &app,
        &format!("{config}?instance={other}&take_over=1"),
        &relay_key,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    stop.cancel();
    let _ = std::fs::remove_dir_all(dir);
}

/// A practice contest's relay left on the machine holds the ports: this
/// contest's relay neither reads that one's feeds nor reads as healthy, and
/// serves by itself once the other is gone.
#[tokio::test(flavor = "multi_thread")]
async fn a_relay_never_takes_another_relays_mediamtx_for_its_own() {
    let _ports = RELAY_PORTS.lock().await;
    let mediamtx = mediamtx();
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("ports_admin", "pass1234", "admin")
        .await;
    let practice = app
        .create_typed_contest(&admin, "Practice", "ioi", true, false)
        .await;
    let contest = app
        .create_typed_contest(&admin, "Finals", "ioi", true, false)
        .await;
    let overlay = make_key(&app, &admin, contest, "overlay").await;
    let relay_key = make_key(&app, &admin, contest, "relay").await;
    let practice_key = make_key(&app, &admin, practice, "relay").await;
    let dir = std::env::temp_dir().join(format!("broccoli-ports-e2e-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    // The practice relay's MediaMTX, on its own config.
    let config = format!("/api/v1/p/studio/api/plugins/studio/contests/{practice}/relay/config");
    let (status, body) = with_key(&app, &config, &practice_key).await;
    assert_eq!(status, 200, "{body}");
    let file = dir.join("practice.yml");
    std::fs::write(&file, body["mediamtx"].as_str().unwrap()).unwrap();
    let auth = format!("{}{}", app.base_url, body["auth_path"].as_str().unwrap());
    let mut left_behind = tokio::process::Command::new(&mediamtx)
        .arg(&file)
        .env("MTX_AUTHHTTPADDRESS", auth)
        .stdout(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    until("the practice relay holds the ports", || async {
        reqwest::get(format!("{}/v3/paths/list", relay::MEDIAMTX_API))
            .await
            .is_ok()
    })
    .await;

    let stop = CancellationToken::new();
    let running = tokio::spawn(relay::run(
        RelayOptions {
            server: app.base_url.clone(),
            contest,
            key: relay_key,
            mediamtx,
            dir: dir.clone(),
            take_over: false,
            source: "relay".into(),
            director: None,
            demand: None,
        },
        stop.clone(),
    ));
    let health = format!("/api/v1/contests/{contest}/broadcast/health");
    let stands = || async {
        let (_, body) = with_key(&app, &health, &overlay).await;
        body["sources"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|source| source["source"] == "relay")
            .map(|source| source["health"].as_str().unwrap().to_string())
    };
    until("the relay says it cannot serve", || async {
        stands().await.as_deref() == Some("degraded")
    })
    .await;
    // It has reported nothing, which its disk shows: the claim of the
    // contest at its start already counts as hearing it.
    let recording = format!("/api/v1/p/studio/api/plugins/studio/contests/{contest}/recording");
    let res = app.get_with_token(&recording, &admin).await;
    assert_eq!(res.body["disk"], Value::Null, "{}", res.text);

    left_behind.kill().await.unwrap();
    until("the relay serves once the ports are free", || async {
        stands().await.as_deref() == Some("live")
    })
    .await;
    let res = app.get_with_token(&recording, &admin).await;
    assert!(res.body["disk"].is_object(), "{}", res.text);
    stop.cancel();
    running.await.unwrap().unwrap();
    let _ = std::fs::remove_dir_all(dir);
}
