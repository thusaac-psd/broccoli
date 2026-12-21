//! The relay's order hub: tells each capture agent which of its feeds to
//! send at full rate, within moments of studio deciding.
//!
//! Studio computes the warm set (which machines send which feeds full) and
//! the relay keeps the latest copy here: from its 2 second report's answer,
//! and from a read made as soon as the contest's event stream says studio
//! changed something. Each agent holds a long poll, `GET /orders`, with its
//! capture secret as bearer; the hub knows machines only by their secret's
//! hash, as studio hands them over, and answers the moment the set changes,
//! or after [`HOLD`] with no change.
//!
//! A reader of a cold feed is a demand too: MediaMTX runs
//! `broccoli-feeds relay demand` for a path nobody publishes while someone
//! reads it, which holds `POST /demand` on loopback until MediaMTX stops it.
//! While it holds, that feed goes full whatever the set says.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, RawQuery, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

/// The longest an order poll is held with no change.
pub const HOLD: Duration = Duration::from_secs(25);

/// Which of a machine's feeds go at full rate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Full {
    pub cam: bool,
    pub screen: bool,
}

/// One machine of the warm set.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Machine {
    pub secret_hash: String,
    pub user_id: i32,
    pub full: Full,
}

/// One warm team, as studio names it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WarmTeam {
    pub user_id: i32,
    pub why: String,
}

/// The warm set as studio answers it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WarmSet {
    pub version: i64,
    pub on: bool,
    pub teams: Vec<WarmTeam>,
    pub machines: Vec<Machine>,
}

/// What an agent is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Orders {
    /// The hub's own count of changes: the agent sends it back as `since`,
    /// and the poll is held while it is still current.
    pub version: u64,
    /// On-demand is on for the contest. Off, the agent sends everything.
    pub on: bool,
    pub cam: bool,
    pub screen: bool,
}

#[derive(Debug, Default)]
struct Held {
    set: Option<WarmSet>,
    /// Paths read while nobody publishes them, by how many demands hold.
    demand: BTreeMap<String, u32>,
    version: u64,
}

/// The hub's state, shared by its routes and the relay.
#[derive(Clone)]
pub struct Hub {
    contest: i32,
    held: Arc<Mutex<Held>>,
    changed: watch::Sender<u64>,
    polls: Arc<std::sync::atomic::AtomicUsize>,
}

impl Hub {
    pub fn new(contest: i32) -> Self {
        Self {
            contest,
            held: Arc::default(),
            changed: watch::channel(0).0,
            polls: Arc::default(),
        }
    }

    fn bump(&self, held: &mut Held) {
        held.version += 1;
        self.changed.send_replace(held.version);
    }

    /// Keeps `set` when it is newer than the one held.
    pub fn set_warm(&self, set: WarmSet) {
        let mut held = self.held.lock().expect("hub lock");
        if held.set.as_ref().is_some_and(|old| *old == set) {
            return;
        }
        held.set = Some(set);
        self.bump(&mut held);
    }

    /// The set held, if any yet.
    pub fn warm(&self) -> Option<WarmSet> {
        self.held.lock().expect("hub lock").set.clone()
    }

    /// How many agents hold a poll now.
    pub fn listening(&self) -> usize {
        self.polls.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn demand(&self, path: &str, by: i32) {
        let mut held = self.held.lock().expect("hub lock");
        let count = held.demand.entry(path.to_string()).or_default();
        *count = count.saturating_add_signed(by);
        if *count == 0 {
            held.demand.remove(path);
        }
        self.bump(&mut held);
    }

    /// The orders for the machine whose secret hashes to `hash`; none for a
    /// machine the set does not name, or before any set came.
    pub fn orders_for(&self, hash: &str) -> Option<Orders> {
        let held = self.held.lock().expect("hub lock");
        let set = held.set.as_ref()?;
        let machine = set.machines.iter().find(|m| m.secret_hash == hash)?;
        let demanded = |kind: &str| {
            held.demand
                .contains_key(&format!("c{}/u{}/{kind}", self.contest, machine.user_id))
        };
        Some(Orders {
            version: held.version,
            on: set.on,
            cam: !set.on || machine.full.cam || demanded("cam"),
            screen: !set.on || machine.full.screen || demanded("screen"),
        })
    }

    /// How many feeds go full now, out of a webcam and a screen per machine,
    /// demands counted.
    pub fn full_count(&self) -> Option<(usize, usize)> {
        let set = self.held.lock().expect("hub lock").set.clone()?;
        let full = set
            .machines
            .iter()
            .filter_map(|m| self.orders_for(&m.secret_hash))
            .map(|o| usize::from(o.cam) + usize::from(o.screen))
            .sum();
        Some((full, set.machines.len() * 2))
    }
}

/// The hex SHA-256 of `secret`, as studio keeps a machine's secret.
pub fn hash_of(secret: &str) -> String {
    hex::encode(Sha256::digest(secret.as_bytes()))
}

/// The value of `key` in a request's query string.
fn query_value(raw: Option<&str>, key: &str) -> Option<String> {
    let url = reqwest::Url::parse(&format!("http://hub/?{}", raw?)).ok()?;
    url.query_pairs()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.into_owned())
}

async fn orders(State(hub): State<Hub>, RawQuery(query): RawQuery, headers: HeaderMap) -> Response {
    let since = match query_value(query.as_deref(), "since").map(|v| v.parse::<u64>()) {
        None => None,
        Some(Ok(since)) => Some(since),
        Some(Err(_)) => return StatusCode::BAD_REQUEST.into_response(),
    };
    let Some(secret) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let hash = hash_of(secret);
    let mut changed = hub.changed.subscribe();
    hub.polls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let _held = scopeguard(&hub.polls);
    let wait = async {
        loop {
            let current = *changed.borrow_and_update();
            if since != Some(current) {
                return;
            }
            if changed.changed().await.is_err() {
                return;
            }
        }
    };
    let _ = tokio::time::timeout(HOLD, wait).await;
    match hub.orders_for(&hash) {
        Some(orders) => axum::Json(orders).into_response(),
        // Before studio's first set, or a machine it does not name: the
        // agent keeps sending what it sends and asks again.
        None if hub.warm().is_none() => StatusCode::SERVICE_UNAVAILABLE.into_response(),
        None => StatusCode::FORBIDDEN.into_response(),
    }
}

/// Counts a held poll down when it ends, however it ends.
fn scopeguard(polls: &Arc<std::sync::atomic::AtomicUsize>) -> impl Drop + use<> {
    struct Guard(Arc<std::sync::atomic::AtomicUsize>);
    impl Drop for Guard {
        fn drop(&mut self) {
            self.0.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
    Guard(polls.clone())
}

/// A demand for `path` from MediaMTX's on-demand command, on loopback only:
/// it holds while the command runs, and ends when the command is stopped
/// and its connection drops.
async fn demand(
    State(hub): State<Hub>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    RawQuery(query): RawQuery,
) -> Response {
    if !from.ip().is_loopback() {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(path) = query_value(query.as_deref(), "path") else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if !path.ends_with("/cam") && !path.ends_with("/screen") {
        return StatusCode::NO_CONTENT.into_response();
    }
    info!(path, "a reader asks for a cold feed");
    hub.demand(&path, 1);
    struct Release(Hub, String);
    impl Drop for Release {
        fn drop(&mut self) {
            self.0.demand(&self.1, -1);
        }
    }
    let release = Release(hub, path);
    // A body that never ends and owns the release: the demand lasts as
    // long as the connection.
    let body = futures::stream::unfold(release, |release| async move {
        std::future::pending::<()>().await;
        Some((Ok::<_, std::io::Error>(axum::body::Bytes::new()), release))
    });
    Body::from_stream(body).into_response()
}

/// Serves the hub on `listener` until `stop`. The relay binds the hub's
/// port itself; one it cannot bind is reported and the relay carries on,
/// since agents that cannot reach the hub send everything.
pub async fn serve(
    hub: Hub,
    listener: tokio::net::TcpListener,
    stop: CancellationToken,
) -> anyhow::Result<()> {
    let app = Router::new()
        .route("/orders", get(orders))
        .route("/demand", post(demand))
        .with_state(hub);
    info!(addr = ?listener.local_addr().ok(), "the order hub is listening");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move { stop.cancelled().await })
    .await?;
    Ok(())
}

/// Holds a demand for `path` on the hub at loopback `port` until this
/// process is stopped: what MediaMTX runs for a path read while nobody
/// publishes it.
pub async fn hold_demand(port: u16, path: &str) -> anyhow::Result<()> {
    let client = reqwest::Client::new();
    let mut res = client
        .post(format!("http://127.0.0.1:{port}/demand"))
        .query(&[("path", path)])
        .send()
        .await?
        .error_for_status()?;
    while res.chunk().await?.is_some() {}
    warn!(path, "the hub ended a demand");
    Ok(())
}

/// The waits after each failed try to hear the contest's events, then the
/// last, repeated.
const LISTEN_RETRY: [Duration; 5] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(30),
];

/// A stream silent this long is dead: the server sends a comment every 15
/// seconds.
const STREAM_SILENT: Duration = Duration::from_secs(45);

/// Whether one event of the contest's stream, its `event` and `data`
/// fields, means studio may have changed the warm set: any studio change,
/// or a reset that says to read everything again.
pub fn wakes(event: &str, data: &str) -> bool {
    #[derive(Deserialize)]
    struct Change {
        topic: String,
    }
    match event {
        "reset" | "ready" => true,
        "change" => serde_json::from_str::<Change>(data)
            .is_ok_and(|change| change.topic.starts_with("studio.")),
        _ => false,
    }
}

/// Splits a text/event-stream into events as they complete: each call takes
/// the bytes read so far and returns every whole event's `event` and
/// `data`, keeping the rest for the next call.
#[derive(Default)]
pub struct EventReader {
    buffer: String,
}

impl EventReader {
    pub fn push(&mut self, chunk: &[u8]) -> Vec<(String, String)> {
        self.buffer.push_str(&String::from_utf8_lossy(chunk));
        self.buffer = self.buffer.replace("\r\n", "\n");
        let mut events = Vec::new();
        while let Some(end) = self.buffer.find("\n\n") {
            let block: String = self.buffer.drain(..end + 2).collect();
            let mut event = String::from("message");
            let mut data = String::new();
            for line in block.lines() {
                if let Some(value) = line.strip_prefix("event:") {
                    event = value.trim().to_string();
                } else if let Some(value) = line.strip_prefix("data:") {
                    if !data.is_empty() {
                        data.push('\n');
                    }
                    data.push_str(value.trim_start());
                }
            }
            if block
                .lines()
                .any(|line| !line.is_empty() && !line.starts_with(':'))
            {
                events.push((event, data));
            }
        }
        events
    }
}

/// Hears contest `contest`'s event stream with the relay's broadcast `key`
/// until `stop`, waking `wake` on every studio change and on each
/// (re)connect. Whatever fails, it tries again; meanwhile the relay's
/// 2 second report still brings the set.
pub async fn listen(
    server: String,
    contest: i32,
    key: String,
    wake: Arc<tokio::sync::Notify>,
    stop: CancellationToken,
) {
    let client = match reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .build()
    {
        Ok(client) => client,
        Err(e) => {
            warn!("the event stream's client: {e}");
            return;
        }
    };
    let url = format!("{server}/api/v1/contests/{contest}/events");
    let mut attempt = 0usize;
    loop {
        let heard = async {
            let mut res = client
                .get(&url)
                .header("X-Broadcast-Key", &key)
                .header(header::ACCEPT, "text/event-stream")
                .send()
                .await
                .map_err(|e| anyhow::anyhow!("{}", e.without_url()))?;
            if !res.status().is_success() {
                anyhow::bail!("the server answered {}", res.status());
            }
            let mut reader = EventReader::default();
            loop {
                let chunk = tokio::time::timeout(STREAM_SILENT, res.chunk())
                    .await
                    .map_err(|_| anyhow::anyhow!("the stream went silent"))?
                    .map_err(|e| anyhow::anyhow!("{}", e.without_url()))?;
                let Some(chunk) = chunk else {
                    anyhow::bail!("the server ended the stream");
                };
                for (event, data) in reader.push(&chunk) {
                    if event == "ready" {
                        attempt = 0;
                    }
                    if wakes(&event, &data) {
                        wake.notify_one();
                    }
                }
            }
        };
        let ended: anyhow::Result<()> = tokio::select! {
            () = stop.cancelled() => return,
            ended = heard => ended,
        };
        if let Err(e) = ended {
            warn!(
                "the contest's event stream: {e:#}; the relay's reports still bring the warm set"
            );
        }
        let wait = LISTEN_RETRY[attempt.min(LISTEN_RETRY.len() - 1)];
        attempt += 1;
        tokio::select! {
            () = stop.cancelled() => return,
            () = tokio::time::sleep(wait) => {}
        }
    }
}

/// Reads the warm set from `url` each time `wake` fires, until `stop`, and
/// keeps it on `hub`. Wakes that come while a read runs make one more read.
pub async fn follow(
    client: reqwest::Client,
    url: String,
    hub: Hub,
    wake: Arc<tokio::sync::Notify>,
    stop: CancellationToken,
) {
    loop {
        tokio::select! {
            () = stop.cancelled() => return,
            () = wake.notified() => {}
        }
        match client.get(&url).send().await {
            Ok(res) if res.status().is_success() => match res.json::<WarmSet>().await {
                Ok(set) => hub.set_warm(set),
                Err(e) => warn!("reading the warm set: {}", e.without_url()),
            },
            Ok(res) => warn!("studio answered {} to the warm set", res.status()),
            Err(e) => warn!("reading the warm set: {}", e.without_url()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(on: bool, version: i64, cam: bool) -> WarmSet {
        WarmSet {
            version,
            on,
            teams: Vec::new(),
            machines: vec![Machine {
                secret_hash: hash_of("s3cret"),
                user_id: 4,
                full: Full { cam, screen: false },
            }],
        }
    }

    #[test]
    fn the_stream_wakes_the_hub_on_studio_changes_only() {
        let mut reader = EventReader::default();
        let mut events = reader.push(b"event: ready\ndata: {\"reset\":false}\n\n: keep\n\nevent: change\nid: 1-0\ndata: {\"topic\":\"studio.warm\"}");
        assert_eq!(events.len(), 1);
        events.extend(reader.push(b"\n\nevent: change\ndata: {\"topic\":\"ioi.board\"}\n\n"));
        assert_eq!(events.len(), 3);
        let woken: Vec<bool> = events.iter().map(|(e, d)| wakes(e, d)).collect();
        assert_eq!(woken, [true, true, false]);
        assert!(wakes("reset", ""));
    }

    #[test]
    fn a_machine_is_known_by_its_secrets_hash_only() {
        let hub = Hub::new(7);
        assert_eq!(hub.orders_for(&hash_of("s3cret")), None);
        hub.set_warm(set(true, 1, true));
        let orders = hub.orders_for(&hash_of("s3cret")).unwrap();
        assert!(orders.on && orders.cam && !orders.screen);
        assert_eq!(hub.orders_for(&hash_of("other")), None);
        assert_eq!(hub.orders_for("s3cret"), None);
    }

    #[test]
    fn with_on_demand_off_every_feed_goes_full() {
        let hub = Hub::new(7);
        hub.set_warm(set(false, 1, false));
        let orders = hub.orders_for(&hash_of("s3cret")).unwrap();
        assert!(!orders.on && orders.cam && orders.screen);
    }

    #[test]
    fn a_reader_of_a_cold_feed_warms_it_while_its_demand_holds() {
        let hub = Hub::new(7);
        hub.set_warm(set(true, 1, false));
        assert!(!hub.orders_for(&hash_of("s3cret")).unwrap().screen);
        hub.demand("c7/u4/screen", 1);
        hub.demand("c7/u4/screen", 1);
        assert!(hub.orders_for(&hash_of("s3cret")).unwrap().screen);
        hub.demand("c7/u4/screen", -1);
        assert!(hub.orders_for(&hash_of("s3cret")).unwrap().screen);
        hub.demand("c7/u4/screen", -1);
        assert!(!hub.orders_for(&hash_of("s3cret")).unwrap().screen);
        // Another contest's path is not this machine's.
        hub.demand("c8/u4/screen", 1);
        assert!(!hub.orders_for(&hash_of("s3cret")).unwrap().screen);
    }

    #[test]
    fn the_version_moves_only_when_something_changed() {
        let hub = Hub::new(7);
        hub.set_warm(set(true, 1, false));
        let first = hub.orders_for(&hash_of("s3cret")).unwrap().version;
        hub.set_warm(set(true, 1, false));
        assert_eq!(hub.orders_for(&hash_of("s3cret")).unwrap().version, first);
        hub.set_warm(set(true, 2, true));
        assert!(hub.orders_for(&hash_of("s3cret")).unwrap().version > first);
        assert_eq!(hub.full_count(), Some((1, 2)));
    }

    #[tokio::test]
    async fn a_poll_is_answered_as_soon_as_the_set_changes() {
        let hub = Hub::new(7);
        hub.set_warm(set(true, 1, false));
        let stop = CancellationToken::new();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let served = tokio::spawn(serve(hub.clone(), listener, stop.clone()));
        let client = reqwest::Client::new();
        let url = format!("http://127.0.0.1:{port}/orders");
        let ask = |since: Option<u64>| {
            let mut req = client.get(&url).bearer_auth("s3cret");
            if let Some(since) = since {
                req = req.query(&[("since", since)]);
            }
            req.send()
        };
        let first: Orders = ask(None).await.unwrap().json().await.unwrap();
        assert!(!first.cam);
        let held = tokio::spawn(ask(Some(first.version)));
        // The poll is held until the set changes.
        while hub.listening() == 0 {
            tokio::task::yield_now().await;
        }
        hub.set_warm(set(true, 2, true));
        let next: Orders = held.await.unwrap().unwrap().json().await.unwrap();
        assert!(next.cam);
        assert!(next.version > first.version);
        // A stranger is refused; no bearer is unauthorised.
        let res = client.get(&url).bearer_auth("nope").send().await.unwrap();
        assert_eq!(res.status(), 403);
        let res = client.get(&url).send().await.unwrap();
        assert_eq!(res.status(), 401);
        stop.cancel();
        served.await.unwrap().unwrap();
    }
}
