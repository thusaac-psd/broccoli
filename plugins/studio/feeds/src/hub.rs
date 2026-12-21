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
//!
//! A read of the set that fails (studio unreachable, or studio could not
//! tell) changes nothing: the hub keeps the set it has. Only when no set has
//! come for [`STALE_AFTER`] does it answer polls 503, so each machine falls
//! back to sending everything at its own moment, after its spread.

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
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

/// The longest an order poll is held with no change.
pub const HOLD: Duration = Duration::from_secs(25);

/// How long the hub follows its last set with no new read: past it the set
/// is stale and polls are answered 503. Reports come every 2 s, so this is
/// five missed reports in a row.
pub const STALE_AFTER: Duration = Duration::from_secs(10);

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

/// What an agent is told. It sends the orders it has back with its next
/// poll (`have`), and the poll is held while they still hold for it, so a
/// change for one machine answers that machine alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Orders {
    /// On-demand is on for the contest. Off, the agent sends everything.
    pub on: bool,
    pub cam: bool,
    pub screen: bool,
}

impl Orders {
    /// The orders as a poll's `have`: three digits, on, cam and screen.
    pub fn have(&self) -> String {
        [self.on, self.cam, self.screen]
            .iter()
            .map(|b| if *b { '1' } else { '0' })
            .collect()
    }

    fn from_have(have: &str) -> Option<Self> {
        let bit = |c: u8| match c {
            b'1' => Some(true),
            b'0' => Some(false),
            _ => None,
        };
        match have.as_bytes() {
            [on, cam, screen] => Some(Self {
                on: bit(*on)?,
                cam: bit(*cam)?,
                screen: bit(*screen)?,
            }),
            _ => None,
        }
    }
}

#[derive(Debug, Default)]
struct Held {
    set: Option<WarmSet>,
    /// Paths read while nobody publishes them, by how many demands hold.
    demand: BTreeMap<String, u32>,
    version: u64,
    /// When the last set came from studio, taken or not.
    good_at: Option<Instant>,
}

/// The hub's state, shared by its routes and the relay.
#[derive(Clone)]
pub struct Hub {
    contest: i32,
    held: Arc<Mutex<Held>>,
    changed: watch::Sender<u64>,
    polls: Arc<std::sync::atomic::AtomicUsize>,
    stale_after: Duration,
}

impl Hub {
    pub fn new(contest: i32) -> Self {
        Self {
            contest,
            held: Arc::default(),
            changed: watch::channel(0).0,
            polls: Arc::default(),
            stale_after: STALE_AFTER,
        }
    }

    fn bump(&self, held: &mut Held) {
        held.version += 1;
        self.changed.send_replace(held.version);
    }

    /// Keeps `set` when it is newer than the one held. The relay reads the
    /// set on events and with each report, and the two race, so an older
    /// set arriving late is dropped; a set that says on-demand is off is
    /// always taken, since it is studio's safe answer (version 0).
    pub fn set_warm(&self, set: WarmSet) {
        let mut held = self.held.lock().expect("hub lock");
        held.good_at = Some(Instant::now());
        if let Some(old) = held.set.as_ref()
            && (*old == set || (set.on && old.on && set.version < old.version))
        {
            return;
        }
        held.set = Some(set);
        self.bump(&mut held);
    }

    /// When the set held goes stale, with no new read before then; none
    /// before the first set.
    fn stale_at(&self) -> Option<Instant> {
        let held = self.held.lock().expect("hub lock");
        held.good_at.map(|at| at + self.stale_after)
    }

    /// Whether no set has come for [`STALE_AFTER`]: studio cannot be read,
    /// or cannot tell.
    pub fn stale(&self) -> bool {
        self.stale_at().is_some_and(|at| Instant::now() >= at)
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
    let have = match query_value(query.as_deref(), "have").map(|v| Orders::from_have(&v)) {
        None => None,
        Some(Some(have)) => Some(have),
        Some(None) => return StatusCode::BAD_REQUEST.into_response(),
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
    // Held while this machine's own orders are what it has: a change for
    // another machine wakes the check but answers nothing.
    // A set going stale answers too.
    let wait = async {
        loop {
            changed.borrow_and_update();
            if have.is_none() || hub.orders_for(&hash) != have || hub.stale() {
                return;
            }
            let stale_at = hub.stale_at().unwrap_or_else(|| Instant::now() + HOLD);
            tokio::select! {
                changed = changed.changed() => if changed.is_err() { return },
                () = tokio::time::sleep_until(stale_at) => {}
            }
        }
    };
    let _ = tokio::time::timeout(HOLD, wait).await;
    if hub.stale() {
        // No set for a while: the agent counts this as an unheard hub and
        // falls back after its own spread.
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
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
    fn an_older_set_arriving_late_is_dropped_but_off_is_always_taken() {
        let hub = Hub::new(7);
        let version = || hub.warm().map(|s| (s.on, s.version));
        hub.set_warm(set(true, 12, true));
        hub.set_warm(set(true, 11, false));
        assert_eq!(version(), Some((true, 12)));
        assert!(hub.orders_for(&hash_of("s3cret")).unwrap().cam);
        hub.set_warm(set(false, 0, false));
        assert_eq!(version(), Some((false, 0)));
        hub.set_warm(set(true, 3, false));
        assert_eq!(version(), Some((true, 3)));
        assert_eq!(hub.full_count(), Some((0, 2)));
    }

    #[test]
    fn orders_go_back_and_forth_as_have() {
        for orders in [
            Orders {
                on: true,
                cam: false,
                screen: true,
            },
            Orders {
                on: false,
                cam: true,
                screen: true,
            },
        ] {
            assert_eq!(Orders::from_have(&orders.have()), Some(orders));
        }
        assert_eq!(Orders::from_have("12"), None);
        assert_eq!(Orders::from_have("1x0"), None);
    }

    fn two(on_a: bool) -> WarmSet {
        let machine = |secret: &str, user_id: i32, cam: bool| Machine {
            secret_hash: hash_of(secret),
            user_id,
            full: Full { cam, screen: false },
        };
        WarmSet {
            version: if on_a { 2 } else { 1 },
            on: true,
            teams: Vec::new(),
            machines: vec![machine("s3cret", 4, on_a), machine("b-secret", 5, false)],
        }
    }

    #[tokio::test]
    async fn a_poll_is_answered_when_its_own_orders_change_and_held_otherwise() {
        let hub = Hub::new(7);
        hub.set_warm(two(false));
        let stop = CancellationToken::new();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let served = tokio::spawn(serve(hub.clone(), listener, stop.clone()));
        let client = reqwest::Client::new();
        let url = format!("http://127.0.0.1:{port}/orders");
        let ask = |secret: &'static str, have: Option<Orders>| {
            let mut req = client.get(&url).bearer_auth(secret);
            if let Some(have) = have {
                req = req.query(&[("have", have.have())]);
            }
            req.send()
        };
        let a: Orders = ask("s3cret", None).await.unwrap().json().await.unwrap();
        let b: Orders = ask("b-secret", None).await.unwrap().json().await.unwrap();
        assert!(!a.cam && !b.cam);
        let held_a = tokio::spawn(ask("s3cret", Some(a)));
        let held_b = tokio::spawn(ask("b-secret", Some(b)));
        while hub.listening() < 2 {
            tokio::task::yield_now().await;
        }
        // A's webcam warms: A is answered, B stays held.
        hub.set_warm(two(true));
        let next: Orders = held_a.await.unwrap().unwrap().json().await.unwrap();
        assert!(next.cam);
        while hub.listening() > 1 {
            tokio::task::yield_now().await;
        }
        assert!(!held_b.is_finished());
        assert_eq!(hub.listening(), 1);
        held_b.abort();
        // A stranger is refused; no bearer is unauthorised; a bad `have` is
        // a bad request.
        let res = client.get(&url).bearer_auth("nope").send().await.unwrap();
        assert_eq!(res.status(), 403);
        let res = client.get(&url).send().await.unwrap();
        assert_eq!(res.status(), 401);
        let res = client
            .get(&url)
            .bearer_auth("s3cret")
            .query(&[("have", "9")])
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 400);
        stop.cancel();
        served.await.unwrap().unwrap();
    }

    /// Serves `hub` on a loopback port, for the poll tests.
    async fn served(hub: &Hub) -> (String, CancellationToken) {
        let stop = CancellationToken::new();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(serve(hub.clone(), listener, stop.clone()));
        (format!("http://127.0.0.1:{port}"), stop)
    }

    #[tokio::test]
    async fn a_set_read_again_keeps_polls_held_past_the_stale_limit() {
        let hub = Hub {
            stale_after: Duration::from_millis(300),
            ..Hub::new(7)
        };
        hub.set_warm(set(true, 1, false));
        let (base, stop) = served(&hub).await;
        let have = hub.orders_for(&hash_of("s3cret")).unwrap();
        let held = tokio::spawn(
            reqwest::Client::new()
                .get(format!("{base}/orders"))
                .bearer_auth("s3cret")
                .query(&[("have", have.have())])
                .send(),
        );
        // The relay reads the same set every 100 ms, and some reads fail
        // (studio could not tell), for three times the limit: no change.
        for _ in 0..9 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            hub.set_warm(set(true, 1, false));
            assert!(crate::relay::follow_warm(&hub, None));
        }
        assert!(!held.is_finished());
        assert!(!hub.stale());
        assert_eq!(hub.orders_for(&hash_of("s3cret")), Some(have));
        held.abort();
        stop.cancel();
    }

    #[tokio::test]
    async fn with_no_set_past_the_limit_polls_are_answered_503_and_the_machine_falls_back() {
        let hub = Hub {
            stale_after: Duration::from_millis(300),
            ..Hub::new(7)
        };
        hub.set_warm(set(true, 1, false));
        let (base, stop) = served(&hub).await;
        let (out, mut heard) = watch::channel(crate::gate::Heard {
            cam: true,
            screen: true,
            held: false,
            fallback: false,
        });
        let error = Arc::new(Mutex::new(None));
        let spread = Duration::from_millis(200);
        let began = std::time::Instant::now();
        tokio::spawn(crate::gate::follow_hub(
            base,
            "s3cret".into(),
            spread,
            out,
            error.clone(),
            stop.clone(),
        ));
        // The machine follows the set: its webcam cools.
        heard.wait_for(|h| h.held && !h.cam).await.unwrap();
        // Studio answers nothing from here on. The held poll is answered
        // 503 once the set is stale, and the machine falls back after its
        // own wait and spread.
        heard
            .wait_for(|h| h.fallback && h.cam && h.screen)
            .await
            .unwrap();
        assert!(hub.stale());
        assert!(
            began.elapsed() >= Duration::from_millis(300) + crate::gate::FALLBACK_AFTER + spread
        );
        let why = error.lock().unwrap().clone().unwrap();
        assert!(why.contains("503"), "{why}");
        // The hub keeps the set it had: a real set changes orders again.
        assert_eq!(hub.warm().map(|s| s.version), Some(1));
        stop.cancel();
    }
}
