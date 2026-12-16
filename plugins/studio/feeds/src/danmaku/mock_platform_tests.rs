//! The agent against a mock live open platform and a mock studio: the
//! platform checks every request's signature, ends a session a crash left
//! behind before it starts a new one, and pushes a danmaku down the long
//! connection; studio's inbox and Operations record what reaches them.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::State as Shared;
use axum::http::{HeaderMap, Uri};
use axum::routing::post;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;

use super::Secrets;
use super::open::{App, signed_headers};
use super::run::{Options, inbox_url, run};
use super::wire;

/// What reached the mocks, in order.
#[derive(Debug)]
enum Seen {
    Platform { path: String, body: Value },
    Auth(String),
    Inbox { authorization: String, body: Value },
    Operations { what: String, body: Value },
}

#[derive(Clone)]
struct Mock {
    seen: mpsc::UnboundedSender<Seen>,
    app: App,
    /// What `/v2/app/start` answers.
    start: Arc<Mutex<Value>>,
}

fn secrets() -> Secrets {
    Secrets {
        app_id: 7,
        access_key_id: "key-id".into(),
        access_key_secret: "key-secret".into(),
        code: "STREAMER-CODE".into(),
        inbox_token: "inbox-token".into(),
        broadcast_key: "broadcast-key".into(),
    }
}

async fn platform(
    Shared(mock): Shared<Mock>,
    uri: Uri,
    headers: HeaderMap,
    body: String,
) -> axum::Json<Value> {
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string()
    };
    let timestamp: i64 = header("x-bili-timestamp").parse().unwrap_or_default();
    let (expected, authorization) = signed_headers(
        &mock.app,
        &body,
        timestamp,
        &header("x-bili-signature-nonce"),
    );
    for (name, value) in expected {
        assert_eq!(header(name), value, "header {name}");
    }
    if header("authorization") != authorization {
        return axum::Json(json!({ "code": 4002, "message": "bad signature" }));
    }
    let path = uri.path().to_string();
    mock.seen
        .send(Seen::Platform {
            path: path.clone(),
            body: serde_json::from_str(&body).unwrap(),
        })
        .unwrap();
    if path == "/v2/app/start" {
        return axum::Json(mock.start.lock().unwrap().clone());
    }
    axum::Json(json!({ "code": 0, "message": "0", "data": {} }))
}

async fn inbox(Shared(mock): Shared<Mock>, headers: HeaderMap, body: String) -> axum::Json<Value> {
    mock.seen
        .send(Seen::Inbox {
            authorization: headers
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_string(),
            body: serde_json::from_str(&body).unwrap(),
        })
        .unwrap();
    axum::Json(json!({}))
}

async fn operations(Shared(mock): Shared<Mock>, uri: Uri, body: String) -> axum::Json<Value> {
    let what = uri
        .path()
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_string();
    mock.seen
        .send(Seen::Operations {
            what,
            body: serde_json::from_str(&body).unwrap(),
        })
        .unwrap();
    axum::Json(json!({}))
}

/// The long connection: takes the authentication, answers it, pushes one
/// text danmaku and one emote, then stays open.
async fn long_connection(listener: TcpListener, seen: mpsc::UnboundedSender<Seen>) {
    let (stream, _) = listener.accept().await.unwrap();
    let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
    let Some(Ok(Message::Binary(bytes))) = socket.next().await else {
        panic!("no authentication on the long connection");
    };
    let frames = wire::decode(&bytes).unwrap();
    assert_eq!(frames[0].op, wire::OP_AUTH);
    seen.send(Seen::Auth(
        String::from_utf8(frames[0].body.clone()).unwrap(),
    ))
    .unwrap();
    socket
        .send(Message::binary(wire::encode(
            wire::OP_AUTH_REPLY,
            br#"{"code":0}"#,
        )))
        .await
        .unwrap();
    for (msg_id, dm_type) in [("m-emote", 1), ("m-1", 0)] {
        let pushed = json!({
            "cmd": wire::CMD_DANMAKU,
            "data": {
                "msg_id": msg_id, "open_id": "o-1", "uname": "viewer",
                "msg": "C 题这个做法太妙了", "timestamp": 1_765_000_000, "dm_type": dm_type,
            },
        });
        socket
            .send(Message::binary(wire::encode(
                wire::OP_MESSAGE,
                pushed.to_string().as_bytes(),
            )))
            .await
            .unwrap();
    }
    while let Some(Ok(_)) = socket.next().await {}
}

struct Harness {
    seen: mpsc::UnboundedReceiver<Seen>,
    options: Options,
    ws: Option<(TcpListener, mpsc::UnboundedSender<Seen>)>,
}

async fn harness(name: &str, start: impl FnOnce(SocketAddr) -> Value) -> Harness {
    let (sender, seen) = mpsc::unbounded_channel();
    let ws = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ws_addr = ws.local_addr().unwrap();
    let mock = Mock {
        seen: sender.clone(),
        app: secrets().app(),
        start: Arc::new(Mutex::new(start(ws_addr))),
    };
    let app = Router::new()
        .route("/v2/app/{call}", post(platform))
        .route(
            "/api/v1/p/studio/api/plugins/studio/danmaku/inbox",
            post(inbox),
        )
        .route("/api/v1/contests/{id}/broadcast/{what}", post(operations))
        .with_state(mock);
    let http = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = format!("http://{}", http.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(http, app).await.unwrap() });
    let dir = std::env::temp_dir().join(format!("danmaku-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        inbox_url(&server),
        format!("{server}/api/v1/p/studio/api/plugins/studio/danmaku/inbox")
    );
    Harness {
        seen,
        options: Options {
            server: server.clone(),
            contest: 4,
            secrets: secrets(),
            platform: server,
            dir,
            name: "danmaku".into(),
        },
        ws: Some((ws, sender)),
    }
}

/// The next thing seen that `pick` takes, within ten seconds.
async fn next<T>(seen: &mut mpsc::UnboundedReceiver<Seen>, pick: impl Fn(Seen) -> Option<T>) -> T {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(found) = pick(seen.recv().await.expect("the mocks stopped")) {
                return found;
            }
        }
    })
    .await
    .expect("nothing like it arrived in ten seconds")
}

#[tokio::test]
async fn the_agent_ends_a_leftover_session_signs_its_calls_and_posts_text_danmaku_to_the_inbox() {
    let mut h = harness("live", |ws| {
        json!({ "code": 0, "message": "0", "data": {
            "game_info": { "game_id": "game-2" },
            "websocket_info": { "auth_body": "AUTH-BODY", "wss_link": [format!("ws://{ws}/sub")] },
            "anchor_info": { "room_id": 42, "uname": "streamer" },
        }})
    })
    .await;
    let (ws, sender) = h.ws.take().unwrap();
    tokio::spawn(long_connection(ws, sender));
    crate::clics::accounts::private_dir(&h.options.dir).unwrap();
    std::fs::write(h.options.dir.join("game"), "game-1").unwrap();
    let dir = h.options.dir.clone();
    let stop = CancellationToken::new();
    let agent = tokio::spawn(run(h.options, stop.clone()));

    let platform = |seen| match seen {
        Seen::Platform { path, body } => Some((path, body)),
        _ => None,
    };
    let (path, body) = next(&mut h.seen, platform).await;
    assert_eq!(path, "/v2/app/end", "the leftover session ends first");
    assert_eq!(body, json!({ "game_id": "game-1", "app_id": 7 }));
    let (path, body) = next(&mut h.seen, platform).await;
    assert_eq!(path, "/v2/app/start");
    assert_eq!(body, json!({ "code": "STREAMER-CODE", "app_id": 7 }));

    let auth = next(&mut h.seen, |seen| match seen {
        Seen::Auth(body) => Some(body),
        _ => None,
    })
    .await;
    assert_eq!(auth, "AUTH-BODY");
    assert_eq!(
        std::fs::read_to_string(dir.join("game")).unwrap(),
        "game-2",
        "the running session is kept on disk"
    );

    let (authorization, body) = next(&mut h.seen, |seen| match seen {
        Seen::Inbox {
            authorization,
            body,
        } if !body["messages"].as_array().unwrap().is_empty() => Some((authorization, body)),
        _ => None,
    })
    .await;
    assert_eq!(
        authorization, "Inbox inbox-token",
        "the token goes in a header"
    );
    assert_eq!(body["contest_id"], 4);
    assert_eq!(body["state"]["connected"], true);
    assert_eq!(body["state"]["room_id"], 42);
    assert_eq!(
        body["messages"],
        json!([{ "msg_id": "m-1", "open_id": "o-1", "uname": "viewer",
                 "text": "C 题这个做法太妙了", "at": 1_765_000_000 }]),
        "only text danmaku is posted"
    );

    let beat = next(&mut h.seen, |seen| match seen {
        Seen::Operations { what, body } if what == "heartbeat" && body["degraded"] == false => {
            Some(body)
        }
        _ => None,
    })
    .await;
    assert_eq!(beat["showing"], "live room 42");

    stop.cancel();
    let (path, body) = next(&mut h.seen, platform).await;
    assert_eq!(path, "/v2/app/end", "stopping ends the session");
    assert_eq!(body["game_id"], "game-2");
    agent.await.unwrap().unwrap();
    assert!(!dir.join("game").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn a_wrong_code_reaches_operations_and_the_inbox_in_words_for_the_director() {
    let mut h = harness(
        "refused",
        |_| json!({ "code": 7007, "message": "invalid code" }),
    )
    .await;
    let dir = h.options.dir.clone();
    let stop = CancellationToken::new();
    let agent = tokio::spawn(run(h.options, stop.clone()));

    let issue = next(&mut h.seen, |seen| match seen {
        Seen::Operations { what, body } if what == "issues" => Some(body),
        _ => None,
    })
    .await;
    assert_eq!(issue["condition"], "danmaku-code");
    assert!(
        issue["summary"].as_str().unwrap().contains("身份码"),
        "{issue}"
    );
    let state = next(&mut h.seen, |seen| match seen {
        Seen::Inbox { body, .. } if body["state"]["error"].is_string() => Some(body),
        _ => None,
    })
    .await;
    assert_eq!(state["state"]["connected"], false);
    assert!(
        !state.to_string().contains("STREAMER-CODE") && !state.to_string().contains("key-secret"),
        "no secret leaves in a post: {state}"
    );

    stop.cancel();
    agent.await.unwrap().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}
