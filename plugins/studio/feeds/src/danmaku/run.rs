//! The agent's loops: a session on the live room, its HTTP heartbeat and
//! its long connection, kept up until stopped, and the posts to the studio
//! inbox. A session that fails is ended and started again with backoff, so
//! the agent rides out a dropped connection, a Bilibili outage or a server
//! restart on its own. The session's id is kept on disk until it is ended,
//! so a session a crash left behind is ended before the next one starts.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use futures::{SinkExt, StreamExt};
use serde::Serialize;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use super::Secrets;
use super::open::{BEAT_EVERY, OpenPlatform, Refused, Started};
use super::wire::{self, AuthReply, Danmaku};
use crate::operations::{Conditions, Operations};

/// The waits after each failed session in a row, then the last, repeated.
const BACKOFF: [Duration; 4] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
];

/// How long a connection holds before the failure that ends it counts as a
/// new one rather than one more in the row.
const STEADY_AFTER: Duration = Duration::from_secs(60);

/// How long the long connection may say nothing, not even a heartbeat
/// reply, before it counts as lost.
const SILENT_AFTER: Duration = Duration::from_secs(60);

/// How often the inbox hears from the agent while no danmaku arrives: its
/// state, which studio counts as lost after 30 seconds without.
pub const STATE_EVERY: Duration = Duration::from_secs(5);

/// The most danmaku one post carries, and the most held while the inbox
/// cannot be reached; past that the oldest are dropped.
pub const BATCH_MAX: usize = 100;
const HELD_MAX: usize = 500;

/// The file in the agent's directory that names the session it runs.
const GAME_FILE: &str = "game";

/// The waits between sessions: longer with each failure in a row.
#[derive(Default)]
struct Backoff {
    failures: usize,
}

impl Backoff {
    /// The wait after a session that failed, having been connected for
    /// `held` (none when it never was).
    fn next(&mut self, held: Option<Duration>) -> Duration {
        if held.is_some_and(|held| held >= STEADY_AFTER) {
            self.failures = 0;
        }
        let wait = BACKOFF[self.failures.min(BACKOFF.len() - 1)];
        self.failures += 1;
        wait
    }
}

/// Where and as what the agent runs.
pub struct Options {
    /// The server's address, such as `http://10.0.0.2:3000`.
    pub server: String,
    pub contest: i32,
    pub secrets: Secrets,
    /// The live open platform's address.
    pub platform: String,
    /// Where the agent keeps the id of the session it runs.
    pub dir: PathBuf,
    /// The name it shows in Operations.
    pub name: String,
}

/// How the agent stands, as the inbox and Operations hear it.
#[derive(Debug, Clone, Default, Serialize)]
pub struct State {
    /// The long connection is up and authenticated.
    pub connected: bool,
    pub room_id: Option<i64>,
    /// The streamer's name, as Bilibili gives it.
    pub anchor: Option<String>,
    /// Why it is not connected, in words for the director.
    pub error: Option<String>,
    /// The Operations condition `error` raises.
    #[serde(skip)]
    pub condition: Option<&'static str>,
    /// When the session running now, or the last one, connected.
    #[serde(skip)]
    connected_at: Option<Instant>,
}

/// One danmaku as the inbox takes it.
#[derive(Debug, Clone, Serialize)]
pub struct Posted {
    pub msg_id: String,
    pub open_id: String,
    pub uname: String,
    pub text: String,
    /// Unix seconds, as Bilibili stamped it.
    pub at: i64,
}

impl From<Danmaku> for Posted {
    fn from(d: Danmaku) -> Self {
        Self {
            msg_id: d.msg_id,
            open_id: d.open_id,
            uname: d.uname,
            text: d.msg,
            at: d.timestamp,
        }
    }
}

/// What went wrong, as an Operations condition and the words the director
/// reads.
fn condition_of(error: &anyhow::Error) -> (&'static str, String) {
    match error.downcast_ref::<Refused>() {
        Some(refused) if refused.bad_code() => (
            "danmaku-code",
            format!(
                "Bilibili does not take the 身份码 ({}): ask the streamer for the current one, then run `danmaku init` and `danmaku install` again",
                refused.code
            ),
        ),
        Some(refused) if refused.bad_clock() => (
            "danmaku-clock",
            "Bilibili refused the request's time: set this machine's clock right".to_string(),
        ),
        Some(refused) if refused.bad_keys() => (
            "danmaku-keys",
            format!(
                "Bilibili refused the app's keys ({}): check the app id and access keys",
                refused.code
            ),
        ),
        Some(refused) => ("danmaku-refused", refused.to_string()),
        None => ("danmaku-unreachable", format!("{error:#}")),
    }
}

/// Runs the agent until `stop` is cancelled.
pub async fn run(options: Options, stop: CancellationToken) -> anyhow::Result<()> {
    crate::clics::accounts::private_dir(&options.dir)?;
    let client = reqwest::Client::new();
    let platform = OpenPlatform::new(client.clone(), &options.platform, options.secrets.app());
    let ops = Operations::new(
        client.clone(),
        &options.server,
        options.contest,
        &options.secrets.broadcast_key,
        &options.name,
    );
    let state = Arc::new(Mutex::new(State::default()));
    let (sender, received) = mpsc::channel(HELD_MAX);
    let inbox = Inbox {
        client,
        url: inbox_url(&options.server),
        token: options.secrets.inbox_token.trim().to_string(),
        contest: options.contest,
    };
    let posting = tokio::spawn(post_loop(inbox, ops, received, state.clone(), stop.clone()));

    end_leftover(&platform, &options.dir).await;
    let mut backoff = Backoff::default();
    while !stop.is_cancelled() {
        let ran = session(&platform, &options, &sender, &state, &stop).await;
        match ran {
            Ok(()) => break,
            Err(e) => {
                let (condition, words) = condition_of(&e);
                warn!("the danmaku session stopped: {words}");
                let held = {
                    let mut state = state.lock().unwrap_or_else(|p| p.into_inner());
                    state.connected = false;
                    state.error = Some(words);
                    state.condition = Some(condition);
                    state.connected_at.take().map(|at| at.elapsed())
                };
                let wait = backoff.next(held);
                tokio::select! {
                    () = tokio::time::sleep(wait) => {}
                    () = stop.cancelled() => {}
                }
            }
        }
    }
    drop(sender);
    posting.await.context("the inbox posts stopped")?;
    Ok(())
}

/// Ends the session a crash left behind, if any, so the room takes a new
/// one at once.
async fn end_leftover(platform: &OpenPlatform, dir: &Path) {
    let path = dir.join(GAME_FILE);
    let Ok(game_id) = std::fs::read_to_string(&path) else {
        return;
    };
    let game_id = game_id.trim();
    if !game_id.is_empty() {
        match platform.end(game_id).await {
            Ok(()) => info!("ended the session the last run left"),
            Err(e) => warn!("ending the session the last run left: {e:#}"),
        }
    }
    if let Err(e) = std::fs::remove_file(&path) {
        warn!("removing {}: {e}", path.display());
    }
}

/// One session: started, kept alive and read until it fails or `stop`;
/// ended either way.
async fn session(
    platform: &OpenPlatform,
    options: &Options,
    sender: &mpsc::Sender<Posted>,
    state: &Mutex<State>,
    stop: &CancellationToken,
) -> anyhow::Result<()> {
    let started = tokio::select! {
        started = platform.start(options.secrets.code.trim()) => started?,
        () = stop.cancelled() => return Ok(()),
    };
    let game_id = started.game_info.game_id.clone();
    let game_file = options.dir.join(GAME_FILE);
    crate::clics::accounts::write_private(&game_file, game_id.as_bytes())?;
    {
        let mut state = state.lock().unwrap_or_else(|p| p.into_inner());
        state.room_id = started.anchor_info.as_ref().map(|a| a.room_id);
        state.anchor = started.anchor_info.as_ref().map(|a| a.uname.clone());
    }
    info!(
        "started a danmaku session on room {}",
        started.anchor_info.as_ref().map_or(0, |a| a.room_id)
    );
    let ran = tokio::select! {
        ran = keep_alive(platform, &game_id) => ran,
        ran = read_room(&started, sender, state) => ran,
        () = stop.cancelled() => Ok(()),
    };
    state.lock().unwrap_or_else(|p| p.into_inner()).connected = false;
    if let Err(e) = platform.end(&game_id).await {
        warn!("ending the danmaku session: {e:#}");
    }
    if let Err(e) = std::fs::remove_file(&game_file) {
        warn!("removing {}: {e}", game_file.display());
    }
    ran
}

/// Beats session `game_id` over HTTP until a beat fails.
async fn keep_alive(platform: &OpenPlatform, game_id: &str) -> anyhow::Result<()> {
    let mut every = tokio::time::interval(BEAT_EVERY);
    every.tick().await;
    loop {
        every.tick().await;
        platform
            .heartbeat(game_id)
            .await
            .context("the session's heartbeat")?;
    }
}

/// Reads the room's long connection, trying each address the start gave
/// in turn, until it fails.
async fn read_room(
    started: &Started,
    sender: &mpsc::Sender<Posted>,
    state: &Mutex<State>,
) -> anyhow::Result<()> {
    let links = &started.websocket_info.wss_link;
    if links.is_empty() {
        bail!("Bilibili gave no address for the long connection");
    }
    let mut last = None;
    for link in links {
        match read_link(link, &started.websocket_info.auth_body, sender, state).await {
            Ok(()) => return Ok(()),
            Err(e) => {
                warn!("the long connection failed: {e:#}");
                last = Some(e);
            }
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("no long connection")))
}

async fn read_link(
    link: &str,
    auth_body: &str,
    sender: &mpsc::Sender<Posted>,
    state: &Mutex<State>,
) -> anyhow::Result<()> {
    let (mut socket, _) = tokio::time::timeout(
        Duration::from_secs(10),
        tokio_tungstenite::connect_async(link),
    )
    .await
    .context("connecting the long connection timed out")?
    .context("connecting the long connection")?;
    socket
        .send(Message::binary(wire::encode(
            wire::OP_AUTH,
            auth_body.as_bytes(),
        )))
        .await
        .context("authenticating the long connection")?;
    let mut beat = tokio::time::interval(BEAT_EVERY);
    let mut heard = Instant::now();
    let mut authed = false;
    loop {
        tokio::select! {
            _ = beat.tick() => {
                if heard.elapsed() > SILENT_AFTER {
                    bail!("the long connection went silent");
                }
                if authed {
                    socket
                        .send(Message::binary(wire::encode(wire::OP_HEARTBEAT, b"")))
                        .await
                        .context("beating the long connection")?;
                }
            }
            message = socket.next() => {
                let bytes = match message {
                    Some(Ok(Message::Binary(bytes))) => bytes,
                    Some(Ok(Message::Close(_))) | None => bail!("Bilibili closed the long connection"),
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return Err(e).context("reading the long connection"),
                };
                heard = Instant::now();
                for frame in wire::decode(&bytes)? {
                    match frame.op {
                        wire::OP_AUTH_REPLY => {
                            let reply: AuthReply = serde_json::from_slice(&frame.body)
                                .context("the long connection's answer to its authentication")?;
                            if reply.code != 0 {
                                bail!("the long connection refused its authentication ({})", reply.code);
                            }
                            authed = true;
                            let mut state = state.lock().unwrap_or_else(|p| p.into_inner());
                            state.connected = true;
                            state.connected_at = Some(Instant::now());
                            state.error = None;
                            state.condition = None;
                        }
                        wire::OP_MESSAGE => match wire::danmaku(&frame.body) {
                            Ok(Some(danmaku)) => {
                                if sender.try_send(danmaku.into()).is_err() {
                                    warn!("the inbox is behind; a danmaku was dropped");
                                }
                            }
                            Ok(None) => {}
                            Err(e) => warn!("an unreadable message: {e:#}"),
                        },
                        _ => {}
                    }
                }
            }
        }
    }
}

/// The studio inbox of one contest.
struct Inbox {
    client: reqwest::Client,
    url: String,
    token: String,
    contest: i32,
}

/// The inbox's address on `server`.
pub fn inbox_url(server: &str) -> String {
    format!(
        "{}/api/v1/p/studio/api/plugins/studio/danmaku/inbox",
        server.trim_end_matches('/')
    )
}

/// What the inbox did with a post.
enum Posting {
    Taken,
    /// Danmaku is off for the contest: what was sent is dropped.
    Off,
    /// The token is not the contest's current one.
    Refused(String),
    /// Studio will never take this post: one of its danmaku is refused, or
    /// together they are too large.
    Invalid(String),
    /// The server could not be reached or answered with an error: try again.
    Failed(String),
}

impl Inbox {
    async fn post(&self, state: &State, messages: &[Posted]) -> Posting {
        let res = self
            .client
            .post(&self.url)
            .header("Authorization", format!("Inbox {}", self.token))
            .timeout(Duration::from_secs(10))
            .json(&serde_json::json!({
                "contest_id": self.contest,
                "state": state,
                "messages": messages,
            }))
            .send()
            .await;
        match res {
            Ok(res) if res.status().is_success() => Posting::Taken,
            Ok(res) if res.status() == reqwest::StatusCode::CONFLICT => Posting::Off,
            Ok(res) if res.status() == reqwest::StatusCode::UNAUTHORIZED => {
                Posting::Refused(format!("studio refused the inbox token ({})", res.status()))
            }
            Ok(res)
                if matches!(
                    res.status(),
                    reqwest::StatusCode::BAD_REQUEST | reqwest::StatusCode::PAYLOAD_TOO_LARGE
                ) =>
            {
                Posting::Invalid(format!("studio answered {}", res.status()))
            }
            Ok(res) => Posting::Failed(format!("studio answered {}", res.status())),
            Err(e) => Posting::Failed(format!("reaching studio: {}", e.without_url())),
        }
    }
}

/// Posts what arrives to the inbox, at once, and the agent's state every
/// [`STATE_EVERY`] besides; tells Operations how the agent stands.
async fn post_loop(
    inbox: Inbox,
    ops: Operations,
    mut received: mpsc::Receiver<Posted>,
    state: Arc<Mutex<State>>,
    stop: CancellationToken,
) {
    let mut held: VecDeque<Posted> = VecDeque::new();
    let mut raised = Conditions::default();
    let mut every = tokio::time::interval(Duration::from_secs(1));
    let mut last_post: Option<Instant> = None;
    let mut off_said = false;
    // How many danmaku the next post carries: halved while studio refuses
    // the post, so only one refused alone is dropped.
    let mut carry = BATCH_MAX;
    let mut open = true;
    loop {
        tokio::select! {
            got = received.recv(), if open => match got {
                Some(posted) => {
                    held.push_back(posted);
                    while held.len() > HELD_MAX {
                        held.pop_front();
                    }
                    if held.len() < BATCH_MAX {
                        continue;
                    }
                }
                None => open = false,
            },
            _ = every.tick() => {}
            () = stop.cancelled() => {}
        }
        let due = !held.is_empty() || last_post.is_none_or(|at| at.elapsed() >= STATE_EVERY);
        if !due && !stop.is_cancelled() {
            continue;
        }
        let now = state.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let batch: Vec<Posted> = held.iter().take(carry).cloned().collect();
        match inbox.post(&now, &batch).await {
            Posting::Taken => {
                held.drain(..batch.len());
                carry = BATCH_MAX;
                off_said = false;
            }
            Posting::Off => {
                held.clear();
                if !off_said {
                    info!(
                        "danmaku is off for this contest in studio; nothing is kept until it is on"
                    );
                    off_said = true;
                }
            }
            Posting::Refused(why) => {
                warn!("{why}");
                if raised.due("danmaku-inbox", Instant::now()) {
                    ops.issue("danmaku-inbox", &format!("{why}: issue a new one on the broadcast setup page and run `danmaku init` and `danmaku install` again")).await;
                }
            }
            Posting::Invalid(_) if batch.len() > 1 => {
                carry = batch.len() / 2;
                every.reset_immediately();
            }
            Posting::Invalid(why) => {
                warn!("dropping {} danmaku: {why}", batch.len());
                held.drain(..batch.len());
                carry = BATCH_MAX;
            }
            Posting::Failed(why) => warn!("posting to the inbox: {why}"),
        }
        last_post = Some(Instant::now());
        report(&ops, &now, &mut raised).await;
        if stop.is_cancelled() || (!open && held.is_empty()) {
            return;
        }
    }
}

/// The agent's heartbeat to Operations, and an issue for what is wrong.
async fn report(ops: &Operations, state: &State, raised: &mut Conditions) {
    let showing = match (&state.room_id, &state.error) {
        (_, Some(error)) => error.clone(),
        (Some(room), None) if state.connected => format!("live room {room}"),
        _ => "connecting".to_string(),
    };
    ops.heartbeat("danmaku", &showing, !state.connected, None)
        .await;
    if let (Some(error), Some(condition)) = (&state.error, state.condition)
        && raised.due(condition, Instant::now())
    {
        ops.issue(condition, error).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_failure_names_its_condition_in_words_for_the_director() {
        let refused = |code| {
            anyhow::Error::from(Refused {
                code,
                message: "no".into(),
            })
        };
        let (condition, words) = condition_of(&refused(7007));
        assert_eq!(condition, "danmaku-code");
        assert!(words.contains("身份码"), "{words}");
        let (condition, words) = condition_of(&refused(4002));
        assert_eq!(condition, "danmaku-keys");
        assert!(words.contains("access keys"), "{words}");
        let (condition, _) = condition_of(&anyhow::anyhow!("reaching Bilibili: refused"));
        assert_eq!(condition, "danmaku-unreachable");
    }

    #[test]
    fn a_connection_that_held_starts_the_waits_over() {
        let mut backoff = Backoff::default();
        for wait in BACKOFF {
            assert_eq!(backoff.next(None), wait);
        }
        assert_eq!(backoff.next(None), BACKOFF[3], "the last wait repeats");
        assert_eq!(
            backoff.next(Some(Duration::from_secs(1))),
            BACKOFF[3],
            "a connection dropped at once is one more failure in the row"
        );
        assert_eq!(backoff.next(Some(STEADY_AFTER)), BACKOFF[0]);
        assert_eq!(backoff.next(None), BACKOFF[1]);
    }

    #[tokio::test]
    async fn a_danmaku_studio_calls_invalid_is_dropped_alone() {
        let (seen, mut posts) = mpsc::unbounded_channel();
        let app = axum::Router::new().fallback(
            move |axum::Json(body): axum::Json<serde_json::Value>| async move {
                let ids: Vec<String> = body["messages"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|m| m["msg_id"].as_str().unwrap_or_default().to_string())
                    .collect();
                let bad = ids.iter().any(|id| id == "bad");
                if !ids.is_empty() {
                    let _ = seen.send(ids);
                }
                if bad {
                    axum::http::StatusCode::BAD_REQUEST
                } else {
                    axum::http::StatusCode::OK
                }
            },
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = reqwest::Client::new();
        let (sender, received) = mpsc::channel(HELD_MAX);
        let stop = CancellationToken::new();
        let posting = tokio::spawn(post_loop(
            Inbox {
                client: client.clone(),
                url: inbox_url(&server),
                token: "token".into(),
                contest: 4,
            },
            Operations::new(client, &server, 4, "key", "danmaku"),
            received,
            Arc::default(),
            stop.clone(),
        ));
        let posted = |id: &str| Posted {
            msg_id: id.into(),
            open_id: String::new(),
            uname: "viewer".into(),
            text: "hello".into(),
            at: 0,
        };
        for id in ["one", "bad", "two", "three"] {
            sender.send(posted(id)).await.unwrap();
        }
        let mut arrived = Vec::new();
        while arrived.len() < 3 {
            let ids = tokio::time::timeout(Duration::from_secs(10), posts.recv())
                .await
                .expect("the good ones never arrived")
                .unwrap();
            if !ids.iter().any(|id| id == "bad") {
                arrived.extend(ids);
            }
        }
        assert_eq!(arrived, ["one", "two", "three"]);
        stop.cancel();
        posting.await.unwrap();
    }
}
