//! Live streams held through a workload's replay (`--live-streams`): each
//! viewer keeps its tab's event stream (`GET /events?contests=<id>`) open,
//! as the web app does while live updates are on, and announcements posted
//! during the replay (`--announce-every`) measure how long a posted change
//! takes from its send to the open pages' `change` event, and to the page's
//! read of it, which the page makes as the web app's clarifications view
//! does: after a fixed delay and a random spread ([`Pacing::read_delay`],
//! [`Pacing::read_spread`]), once for every change heard in between.
//! A `reset`, or a reopen that lost its place, reads everything again the
//! same way. The time from a stream's end (a drop, or `reauth`, which a
//! server shutting down sends too) to its next `ready` shows how a reconnect
//! storm spreads out.
//!
//! A stream is opened and reopened the way the web app's live connection
//! (`packages/web-sdk/src/live/connection.ts`) does it ([`Pacing`]): after a
//! failure, a doubling wait from two seconds up to thirty, jittered, and at
//! least a `Retry-After` stretched by up to twice it; after `reauth`, with a
//! renewed token, up to two seconds apart from the streams whose tokens
//! expired with it; a stream silent for 45 seconds counts as dropped; `off`
//! asks again after ten minutes. Every reopen sends the `Last-Event-ID` it
//! last heard.
//!
//! The workload posts its questions before the replay, so during the replay
//! a contest's `clarifications` changes are its announcements: a change is
//! counted as bringing every announcement sent to its contest before it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hdrhistogram::Histogram;
use rand::Rng;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};

use crate::client::{Client, retry_after};
use crate::error::StressError;

/// The topic of a change to a contest's clarifications, announcements
/// among them.
const CLARIFICATIONS: &str = "clarifications";

/// How a stream waits before it is opened again, as the web app waits.
#[derive(Debug, Clone, Copy)]
pub struct Pacing {
    /// The first wait after a failure, doubled per failure in a row.
    pub retry: Duration,
    /// No wait after failures is longer, but a `Retry-After`'s.
    pub retry_max: Duration,
    /// After `reauth`, a wait drawn up to this.
    pub reauth_spread: Duration,
    /// A stream that sends nothing this long (the server sends a comment
    /// every 15 seconds) counts as dropped.
    pub idle: Duration,
    /// After `off`, the wait before it asks again.
    pub off_retry: Duration,
    /// A heard change is read no sooner than this.
    pub read_delay: Duration,
    /// And up to this much later, drawn per read.
    pub read_spread: Duration,
}

impl Default for Pacing {
    fn default() -> Self {
        Self {
            retry: Duration::from_secs(2),
            retry_max: Duration::from_secs(30),
            reauth_spread: Duration::from_secs(2),
            idle: Duration::from_secs(45),
            off_retry: Duration::from_secs(600),
            // The clarifications view's `minDelayMs` and the default
            // `LIVE_SPREAD_MS` (`packages/web-sdk/src/live/use-live.ts`).
            read_delay: Duration::from_millis(2_500),
            read_spread: Duration::from_millis(2_000),
        }
    }
}

impl Pacing {
    /// The wait after `failures` failures in a row (at least one), the
    /// latest of which named `retry_after`: the web app's `nextPollDelay`.
    fn after_failures(&self, failures: u32, retry_after: Option<Duration>) -> Duration {
        let mut rng = rand::rng();
        let ceiling = self
            .retry
            .saturating_mul(2u32.saturating_pow(failures.min(16)))
            .min(self.retry_max.max(self.retry));
        let backoff = (ceiling / 2 + ceiling.mul_f64(rng.random::<f64>() / 2.0)).max(self.retry);
        match retry_after {
            Some(after) => backoff.max(after.mul_f64(1.0 + rng.random::<f64>())),
            None => backoff,
        }
    }

    /// The wait before a page reads what it heard.
    fn read_wait(&self) -> Duration {
        self.read_delay + self.read_spread.mul_f64(rand::rng().random::<f64>())
    }

    /// The wait after `reauth`.
    fn after_reauth(&self) -> Duration {
        self.reauth_spread.mul_f64(rand::rng().random::<f64>())
    }
}

/// Failures in a row of one stream, and what the latest named.
#[derive(Debug, Default)]
struct Failures {
    count: u32,
    retry_after: Option<Duration>,
    /// The latest open was refused for its token.
    refused_token: bool,
}

impl Failures {
    /// One more failure, which named `retry_after`.
    fn failed(&mut self, retry_after: Option<Duration>) {
        self.count += 1;
        self.retry_after = retry_after;
    }

    /// An open refused for its token: the first in a row renews and asks
    /// again at once, one after a renewal counts as a failure, so a token
    /// the server keeps refusing is asked about ever more slowly.
    fn unauthorized(&mut self) {
        if self.refused_token {
            self.failed(None);
        }
        self.refused_token = true;
    }

    /// An open the server answered with its stream.
    fn opened(&mut self) {
        self.refused_token = false;
    }

    /// The wait before the next open.
    fn wait(&self, pacing: &Pacing) -> Option<Duration> {
        (self.count > 0).then(|| pacing.after_failures(self.count, self.retry_after))
    }

    fn reset(&mut self) {
        self.count = 0;
        self.retry_after = None;
    }
}

/// What the open streams met, shared by every stream of a run.
pub struct LiveStreams {
    counts: tokio::sync::watch::Sender<LiveCounts>,
    /// Send to `change` event of each announcement, per stream that heard
    /// it.
    heard_us: Mutex<Histogram<u64>>,
    /// Send to answer of each announcement's POST.
    post_us: Mutex<Histogram<u64>>,
    /// Per contest, when each announcement was sent, in order; `None` for
    /// one whose POST failed.
    sent: Mutex<HashMap<i32, Vec<Option<Instant>>>>,
    /// How late a 100 ms tick of the client's runtime fires: the client's
    /// own lag, which every latency it measures includes.
    lag_us: Mutex<Histogram<u64>>,
    /// Send to the answer of the page's read that brought it, per stream
    /// that heard an announcement.
    read_us: Mutex<Histogram<u64>>,
    /// A stream's end, but `off`, to its next `ready`.
    reopen_us: Mutex<Histogram<u64>>,
    /// When each read a stream asked for went out.
    read_at: Mutex<Vec<Instant>>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LiveCounts {
    /// Streams that the server opened (200).
    pub opened: u64,
    /// Opens the server refused busy or off (503).
    pub refused: u64,
    /// Opens the server refused for the token (401), each renewed.
    pub unauthorized: u64,
    /// Opens the server answered with another status.
    pub failed_opens: u64,
    /// Opens that never left the client: it had no file descriptor
    /// (`EMFILE`, `ENFILE`) or no local port (`EADDRNOTAVAIL`). A statement
    /// about the client, not the server.
    pub client_errors: u64,
    /// Opens whose connection failed otherwise: refused, reset, timed out
    /// (a full accept backlog), TLS. Server symptoms.
    pub connect_errors: u64,
    /// Streams that ended without `reauth` or `off`, silent ones included.
    pub drops: u64,
    /// Of the drops, streams silent for [`Pacing::idle`].
    pub silent: u64,
    /// Streams the server ended with `reauth`.
    pub reauths: u64,
    /// `reset` events: the page reads everything again.
    pub resets: u64,
    /// Reopens with `Last-Event-ID` whose `ready` said `reset`: what the
    /// stream missed was no longer kept.
    pub lost_place: u64,
    /// `change` events, replayed ones included.
    pub changes: u64,
    /// Streams the server ended with `off`.
    pub offs: u64,
    /// Announcements whose POST failed.
    pub announcements_failed: u64,
    /// Reads the streams' pages made of what they heard.
    pub reads: u64,
    /// Of those, reads that failed.
    pub read_errors: u64,
    /// Streams opened again after they ended, but for `off`.
    pub reopens: u64,
}

/// What the live streams met over a run.
#[derive(Debug, Default, Serialize)]
pub struct LiveSummary {
    pub streams: u64,
    #[serde(flatten)]
    pub counts: LiveCounts,
    /// Announcements posted during the replay, over every contest.
    pub announcements: u64,
    /// Announcements heard, once per stream that heard each.
    pub announcements_heard: u64,
    /// Send to `change` event, per stream that heard an announcement.
    pub send_to_change_ms_p50: f64,
    pub send_to_change_ms_p95: f64,
    pub send_to_change_ms_p99: f64,
    pub send_to_change_ms_max: f64,
    /// The announcement POST's own send to answer.
    pub post_ms_p50: f64,
    pub post_ms_p95: f64,
    pub post_ms_max: f64,
    /// How late the client's 100 ms tick fired.
    pub client_lag_ms_p99: f64,
    pub client_lag_ms_max: f64,
    /// Send to the answer of the page's read, per stream that heard an
    /// announcement: the max is the last seat's read.
    pub send_to_read_ms_p50: f64,
    pub send_to_read_ms_p95: f64,
    pub send_to_read_ms_p99: f64,
    pub send_to_read_ms_max: f64,
    /// The most reads the streams' pages sent in any one second.
    pub reads_peak_per_s: u64,
    /// A stream's end to its next `ready`, per reopen.
    pub reopen_ms_min: f64,
    pub reopen_ms_p50: f64,
    pub reopen_ms_p95: f64,
    pub reopen_ms_max: f64,
}

fn histogram() -> Mutex<Histogram<u64>> {
    Mutex::new(Histogram::new_with_bounds(1, 3_600_000_000, 3).expect("the bounds are valid"))
}

fn record(histogram: &Mutex<Histogram<u64>>, took: Duration) {
    histogram
        .lock()
        .expect("a live histogram's lock is not poisoned")
        .record((took.as_micros() as u64).clamp(1, 3_600_000_000))
        .expect("the value is within the bounds");
}

impl Default for LiveStreams {
    fn default() -> Self {
        Self {
            counts: tokio::sync::watch::Sender::new(LiveCounts::default()),
            heard_us: histogram(),
            post_us: histogram(),
            sent: Mutex::default(),
            lag_us: histogram(),
            read_us: histogram(),
            reopen_us: histogram(),
            read_at: Mutex::default(),
        }
    }
}

/// An announcement registered before its POST went out.
pub struct Sending {
    contest_id: i32,
    index: usize,
    at: Instant,
}

impl LiveStreams {
    /// Registers an announcement to `contest_id` about to be sent now,
    /// before its POST goes out: its `change` may reach a stream before the
    /// POST's answer reaches the client.
    pub fn sending(&self, contest_id: i32) -> Sending {
        let at = Instant::now();
        let mut sent = self
            .sent
            .lock()
            .expect("the live posts' lock is not poisoned");
        let times = sent.entry(contest_id).or_default();
        times.push(Some(at));
        Sending {
            contest_id,
            index: times.len() - 1,
            at,
        }
    }

    /// Notes how `sending`'s POST went: one that failed is taken back, so
    /// no stream counts it heard, and counted.
    pub fn sent(&self, sending: Sending, posted: bool) {
        if posted {
            record(&self.post_us, sending.at.elapsed());
            return;
        }
        if let Some(slot) = self
            .sent
            .lock()
            .expect("the live posts' lock is not poisoned")
            .get_mut(&sending.contest_id)
            .and_then(|times| times.get_mut(sending.index))
        {
            *slot = None;
        }
        self.count(|c| c.announcements_failed += 1);
    }

    /// Announcements registered for `contest_id` so far.
    fn registered(&self, contest_id: i32) -> usize {
        self.sent
            .lock()
            .expect("the live posts' lock is not poisoned")
            .get(&contest_id)
            .map_or(0, Vec::len)
    }

    /// A stream of `contest_id` that had heard `heard` of its announcements
    /// learns, at `now`, of every one registered since: each still standing
    /// is counted heard, send to now. Returns when each was sent.
    fn hear(&self, contest_id: i32, heard: &mut usize, now: Instant) -> Vec<Instant> {
        let sent = self
            .sent
            .lock()
            .expect("the live posts' lock is not poisoned");
        let Some(times) = sent.get(&contest_id) else {
            return Vec::new();
        };
        let new: Vec<Instant> = times[(*heard).min(times.len())..]
            .iter()
            .flatten()
            .copied()
            .collect();
        for at in &new {
            record(&self.heard_us, now.saturating_duration_since(*at));
        }
        *heard = times.len();
        new
    }

    /// A page read that went out at `at` and brought the announcements
    /// sent at `sends`, answered `ok` at `answered`.
    fn read(&self, at: Instant, sends: &[Instant], ok: bool, answered: Instant) {
        self.read_at
            .lock()
            .expect("the live reads' lock is not poisoned")
            .push(at);
        if ok {
            for sent in sends {
                record(&self.read_us, answered.saturating_duration_since(*sent));
            }
            self.count(|c| c.reads += 1);
        } else {
            self.count(|c| {
                c.reads += 1;
                c.read_errors += 1;
            });
        }
    }

    /// A stream that ended at `dropped` and is served again at `now`.
    fn reopened(&self, dropped: Instant, now: Instant) {
        record(&self.reopen_us, now.saturating_duration_since(dropped));
        self.count(|c| c.reopens += 1);
    }

    fn count(&self, count: impl FnOnce(&mut LiveCounts)) {
        self.counts.send_modify(count);
    }

    pub fn counts(&self) -> LiveCounts {
        *self.counts.borrow()
    }

    /// Waits until the counts satisfy `done`.
    pub async fn until(&self, done: impl FnMut(&LiveCounts) -> bool) {
        self.counts
            .subscribe()
            .wait_for(done)
            .await
            .expect("the counts' sender lives as long as this");
    }

    /// Measures the client's own lag until aborted: how late each 100 ms
    /// tick fires.
    pub async fn watch_client_lag(self: Arc<Self>) {
        const TICK: Duration = Duration::from_millis(100);
        let mut due = Instant::now() + TICK;
        loop {
            tokio::time::sleep_until(due.into()).await;
            let now = Instant::now();
            record(&self.lag_us, now.saturating_duration_since(due));
            due = now + TICK;
        }
    }

    pub fn summarize(&self, streams: u64) -> LiveSummary {
        let copy = |h: &Mutex<Histogram<u64>>| {
            h.lock()
                .expect("a live histogram's lock is not poisoned")
                .clone()
        };
        let (heard, post, lag, read, reopen) = (
            copy(&self.heard_us),
            copy(&self.post_us),
            copy(&self.lag_us),
            copy(&self.read_us),
            copy(&self.reopen_us),
        );
        let reads_peak_per_s = peak_per_second(
            &self
                .read_at
                .lock()
                .expect("the live reads' lock is not poisoned"),
        );
        let ms = |h: &Histogram<u64>, q: f64| h.value_at_quantile(q) as f64 / 1000.0;
        let max = |h: &Histogram<u64>| h.max() as f64 / 1000.0;
        let announcements = self
            .sent
            .lock()
            .expect("the live posts' lock is not poisoned")
            .values()
            .map(|times| times.iter().flatten().count() as u64)
            .sum();
        LiveSummary {
            streams,
            counts: self.counts(),
            announcements,
            announcements_heard: heard.len(),
            send_to_change_ms_p50: ms(&heard, 0.50),
            send_to_change_ms_p95: ms(&heard, 0.95),
            send_to_change_ms_p99: ms(&heard, 0.99),
            send_to_change_ms_max: max(&heard),
            post_ms_p50: ms(&post, 0.50),
            post_ms_p95: ms(&post, 0.95),
            post_ms_max: max(&post),
            client_lag_ms_p99: ms(&lag, 0.99),
            client_lag_ms_max: max(&lag),
            send_to_read_ms_p50: ms(&read, 0.50),
            send_to_read_ms_p95: ms(&read, 0.95),
            send_to_read_ms_p99: ms(&read, 0.99),
            send_to_read_ms_max: max(&read),
            reads_peak_per_s,
            reopen_ms_min: reopen.min() as f64 / 1000.0,
            reopen_ms_p50: ms(&reopen, 0.50),
            reopen_ms_p95: ms(&reopen, 0.95),
            reopen_ms_max: max(&reopen),
        }
    }
}

/// The most of `times` inside any one second.
fn peak_per_second(times: &[Instant]) -> u64 {
    let mut times = times.to_vec();
    times.sort_unstable();
    let mut start = 0;
    let mut peak = 0;
    for end in 0..times.len() {
        while times[end].duration_since(times[start]) >= Duration::from_secs(1) {
            start += 1;
        }
        peak = peak.max(end - start + 1);
    }
    peak as u64
}

/// Holds `client`'s stream of contest `contest_id` open, paced by `pacing`,
/// until the task is aborted.
pub async fn keep_listening(
    client: Client,
    contest_id: i32,
    live: Arc<LiveStreams>,
    pacing: Pacing,
) {
    let mut stream = Stream::new(contest_id);
    let reader = Reader {
        client: client.clone(),
        path: format!("/api/v1/contests/{contest_id}/clarifications"),
        pacing,
        live: live.clone(),
        pending: Arc::default(),
    };
    let mut failures = Failures::default();
    loop {
        if let Some(wait) = failures.wait(&pacing) {
            tokio::time::sleep(wait).await;
        }
        let (resp, token) = match client
            .open_live_stream(contest_id, stream.last_id.as_deref())
            .await
        {
            Ok(opened) => opened,
            Err(StressError::Network(e)) => {
                if is_client_side(&e) {
                    live.count(|c| c.client_errors += 1);
                } else {
                    live.count(|c| c.connect_errors += 1);
                }
                failures.failed(None);
                continue;
            }
            Err(_) => {
                live.count(|c| c.failed_opens += 1);
                failures.failed(None);
                continue;
            }
        };
        match resp.status() {
            status if status.is_success() => failures.opened(),
            StatusCode::UNAUTHORIZED => {
                live.count(|c| c.unauthorized += 1);
                failures.unauthorized();
                if client.renew(&token).await.is_err() {
                    failures.failed(None);
                }
                continue;
            }
            StatusCode::SERVICE_UNAVAILABLE => {
                live.count(|c| c.refused += 1);
                failures.failed(retry_after(&resp));
                continue;
            }
            _ => {
                live.count(|c| c.failed_opens += 1);
                failures.failed(None);
                continue;
            }
        }
        live.count(|c| c.opened += 1);
        let (end, served) = stream.listen(resp, &live, &reader).await;
        // A connection that was serving counts no failure before it.
        if served {
            failures.reset();
        }
        match end {
            End::Reauth => {
                live.count(|c| c.reauths += 1);
                stream.dropped_at.get_or_insert_with(Instant::now);
                failures.reset();
                tokio::time::sleep(pacing.after_reauth()).await;
                if client.renew(&token).await.is_err() {
                    failures.failed(None);
                }
            }
            End::Off => {
                live.count(|c| c.offs += 1);
                failures.failed(Some(pacing.off_retry));
            }
            End::Dropped => {
                live.count(|c| c.drops += 1);
                stream.dropped_at.get_or_insert_with(Instant::now);
                failures.failed(None);
            }
            End::Silent => {
                live.count(|c| {
                    c.drops += 1;
                    c.silent += 1;
                });
                stream.dropped_at.get_or_insert_with(Instant::now);
                failures.failed(None);
            }
        }
    }
}

/// How a stream ended.
#[derive(Debug, PartialEq, Eq)]
enum End {
    Reauth,
    Off,
    Dropped,
    Silent,
}

#[derive(Deserialize)]
struct Ready {
    reset: bool,
}

#[derive(Deserialize)]
struct Change {
    topic: String,
    /// The contest of a contest's event; none for a site event.
    #[serde(default)]
    contest: Option<i32>,
}

/// The page behind one stream reading what it heard: one read at a time,
/// after [`Pacing::read_wait`], bringing every change heard until it goes
/// out.
struct Reader {
    client: Client,
    path: String,
    pacing: Pacing,
    live: Arc<LiveStreams>,
    pending: Arc<Mutex<Option<Vec<Instant>>>>,
}

impl Reader {
    /// Reads, unless a read is already due, what brought the announcements
    /// sent at `sends` (none for a read of everything).
    fn ask(&self, sends: Vec<Instant>) {
        let mut pending = self
            .pending
            .lock()
            .expect("a stream's read lock is not poisoned");
        if let Some(due) = pending.as_mut() {
            due.extend(sends);
            return;
        }
        *pending = Some(sends);
        let (client, path, live, slot) = (
            self.client.clone(),
            self.path.clone(),
            self.live.clone(),
            self.pending.clone(),
        );
        let wait = self.pacing.read_wait();
        tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            let sends = slot
                .lock()
                .expect("a stream's read lock is not poisoned")
                .take()
                .unwrap_or_default();
            let at = Instant::now();
            let ok = client.read_revalidating(&path, &mut None).await.is_ok();
            live.read(at, &sends, ok, Instant::now());
        });
    }
}

/// One viewer's stream across its reopens.
struct Stream {
    contest_id: i32,
    last_id: Option<String>,
    /// Announcements of its contest it has heard of; `None` until its first
    /// `ready`, when every announcement registered so far is part of the
    /// page's first read rather than news.
    heard: Option<usize>,
    /// When the announcements heard and not yet asked to be read were sent.
    unread: Vec<Instant>,
    /// The page must read everything again.
    read_all: bool,
    /// When it ended (dropped, or told `reauth`), until it is served again.
    dropped_at: Option<Instant>,
}

impl Stream {
    fn new(contest_id: i32) -> Self {
        Self {
            contest_id,
            last_id: None,
            heard: None,
            unread: Vec::new(),
            read_all: false,
            dropped_at: None,
        }
    }

    /// Reads one open stream to its end; also tells whether it reached
    /// `ready`.
    async fn listen(
        &mut self,
        mut resp: reqwest::Response,
        live: &LiveStreams,
        reader: &Reader,
    ) -> (End, bool) {
        let idle = reader.pacing.idle;
        let mut parser = SseParser::default();
        let reopened = self.last_id.is_some();
        let mut served = false;
        loop {
            let chunk = match tokio::time::timeout(idle, resp.chunk()).await {
                Ok(Ok(Some(chunk))) => chunk,
                Ok(Ok(None) | Err(_)) => return (End::Dropped, served),
                Err(_) => return (End::Silent, served),
            };
            for event in parser.push(&chunk) {
                served |= event.name == "ready";
                let end = self.handle(event, reopened, live, Instant::now());
                if !self.unread.is_empty() || self.read_all {
                    self.read_all = false;
                    reader.ask(std::mem::take(&mut self.unread));
                }
                if let Some(end) = end {
                    return (end, served);
                }
            }
        }
    }

    /// Acts on one event heard at `now` on a stream that was `reopened`
    /// with a `Last-Event-ID`; returns how the stream ended, if it did.
    fn handle(
        &mut self,
        event: SseEvent,
        reopened: bool,
        live: &LiveStreams,
        now: Instant,
    ) -> Option<End> {
        if let Some(id) = event.id {
            self.last_id = Some(id);
        }
        match event.name.as_str() {
            "ready" => {
                if let Some(dropped) = self.dropped_at.take() {
                    live.reopened(dropped, now);
                }
                let reset = serde_json::from_str::<Ready>(&event.data).is_ok_and(|r| r.reset);
                match &mut self.heard {
                    None => self.heard = Some(live.registered(self.contest_id)),
                    Some(heard) if reset && reopened => {
                        live.count(|c| c.lost_place += 1);
                        self.unread.extend(live.hear(self.contest_id, heard, now));
                        self.read_all = true;
                    }
                    Some(_) => {}
                }
            }
            "change" => {
                live.count(|c| c.changes += 1);
                if serde_json::from_str::<Change>(&event.data).is_ok_and(|change| {
                    change.topic == CLARIFICATIONS && change.contest == Some(self.contest_id)
                }) && let Some(heard) = &mut self.heard
                {
                    self.unread.extend(live.hear(self.contest_id, heard, now));
                }
            }
            "reset" => {
                live.count(|c| c.resets += 1);
                if let Some(heard) = &mut self.heard {
                    self.unread.extend(live.hear(self.contest_id, heard, now));
                }
                self.read_all = true;
            }
            "reauth" => return Some(End::Reauth),
            "off" => return Some(End::Off),
            _ => {}
        }
        None
    }
}

/// Whether a failed open failed on the client: somewhere in its chain of
/// causes the OS refused a file descriptor or a local port. Every other
/// connection failure is the server's symptom.
fn is_client_side(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut cause = Some(error);
    while let Some(e) = cause {
        if let Some(code) = e
            .downcast_ref::<std::io::Error>()
            .and_then(std::io::Error::raw_os_error)
            && matches!(code, libc::EMFILE | libc::ENFILE | libc::EADDRNOTAVAIL)
        {
            return true;
        }
        cause = e.source();
    }
    false
}

/// Raises this process's open-file limit to its hard limit, and returns
/// the limit it then has, to check against what the run holds open.
#[cfg(unix)]
pub fn raise_open_files() -> std::io::Result<u64> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `limit` is a valid `rlimit` for getrlimit to fill.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    if limit.rlim_cur < limit.rlim_max {
        let raised = libc::rlimit {
            rlim_cur: limit.rlim_max,
            rlim_max: limit.rlim_max,
        };
        // SAFETY: `raised` is a valid `rlimit` within the hard limit.
        if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &raised) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        limit = raised;
    }
    Ok(limit.rlim_cur)
}

/// Windows keeps no per-process open-file limit for sockets, so there is
/// nothing to raise and no limit a run could run short of.
#[cfg(not(unix))]
pub fn raise_open_files() -> std::io::Result<u64> {
    Ok(u64::MAX)
}

/// One server-sent event.
#[derive(Debug, PartialEq, Eq)]
struct SseEvent {
    name: String,
    data: String,
    id: Option<String>,
}

/// Splits a `text/event-stream` body into events as its bytes arrive, in
/// chunks cut anywhere.
#[derive(Default)]
struct SseParser {
    line: Vec<u8>,
    name: Option<String>,
    data: Option<String>,
    id: Option<String>,
}

impl SseParser {
    fn push(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        let mut events = Vec::new();
        for &byte in chunk {
            if byte != b'\n' {
                self.line.push(byte);
                continue;
            }
            let line = std::mem::take(&mut self.line);
            let line = String::from_utf8_lossy(line.strip_suffix(b"\r").unwrap_or(&line));
            if line.is_empty() {
                if let Some(data) = self.data.take() {
                    events.push(SseEvent {
                        name: self.name.take().unwrap_or_else(|| "message".into()),
                        data,
                        id: self.id.take(),
                    });
                }
                self.name = None;
                self.id = None;
                continue;
            }
            if line.starts_with(':') {
                continue;
            }
            let (field, value) = line.split_once(':').unwrap_or((&line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "event" => self.name = Some(value.to_owned()),
                "data" => match &mut self.data {
                    Some(data) => {
                        data.push('\n');
                        data.push_str(value);
                    }
                    None => self.data = Some(value.to_owned()),
                },
                "id" => self.id = Some(value.to_owned()),
                _ => {}
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::client_with_login;
    use wiremock::matchers::{header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn stream(body: &str) -> ResponseTemplate {
        ResponseTemplate::new(200)
            .insert_header("content-type", "text/event-stream")
            .set_body_string(body)
    }

    fn event(name: &str, data: &str) -> SseEvent {
        SseEvent {
            name: name.into(),
            data: data.into(),
            id: None,
        }
    }

    /// The web app's pacing with no waits after a failure or a reauth.
    fn quick() -> Pacing {
        Pacing {
            retry: Duration::ZERO,
            retry_max: Duration::ZERO,
            reauth_spread: Duration::ZERO,
            ..Pacing::default()
        }
    }

    /// Runs `keep_listening` on contest 4 until `done` holds of its counts.
    async fn listen_until(
        client: Client,
        live: &Arc<LiveStreams>,
        pacing: Pacing,
        done: impl FnMut(&LiveCounts) -> bool,
    ) {
        let task = tokio::spawn(keep_listening(client, 4, live.clone(), pacing));
        tokio::time::timeout(Duration::from_secs(30), live.until(done))
            .await
            .unwrap_or_else(|_| panic!("never reached: {:?}", live.counts()));
        task.abort();
    }

    #[test]
    fn events_are_split_wherever_their_bytes_are_cut() {
        let body = b": comment\n\nevent: ready\ndata: {\"reset\":true}\nid: 1-0\n\n\
                     event: change\r\ndata: {\"topic\":\"contest\"}\r\nid: 2-0\r\n\r\n";
        for cut in 0..body.len() {
            let mut parser = SseParser::default();
            let mut events = parser.push(&body[..cut]);
            events.extend(parser.push(&body[cut..]));
            assert_eq!(
                events,
                vec![
                    SseEvent {
                        name: "ready".into(),
                        data: "{\"reset\":true}".into(),
                        id: Some("1-0".into()),
                    },
                    SseEvent {
                        name: "change".into(),
                        data: "{\"topic\":\"contest\"}".into(),
                        id: Some("2-0".into()),
                    },
                ],
                "cut at {cut}"
            );
        }
    }

    /// The web app's waits: doubling from the first up to the cap, each in
    /// the upper half of its ceiling, a `Retry-After` stretched by up to
    /// twice it, `off` asked again after ten minutes, a reauth within two
    /// seconds.
    #[test]
    fn failures_wait_as_the_web_app_waits() {
        let pacing = Pacing::default();
        let s = Duration::from_secs;
        for _ in 0..200 {
            assert!((s(2)..=s(4)).contains(&pacing.after_failures(1, None)));
            assert!((s(15)..=s(30)).contains(&pacing.after_failures(10, None)));
            assert!((s(10)..=s(20)).contains(&pacing.after_failures(1, Some(s(10)))));
            assert!(pacing.after_failures(1, Some(pacing.off_retry)) >= s(600));
            assert!(pacing.after_reauth() <= s(2));
        }
    }

    /// A token refused once is renewed and asked about again at once; one
    /// refused again backs off, ever longer, until a stream opens.
    #[test]
    fn a_token_refused_again_backs_off() {
        let pacing = Pacing::default();
        let mut failures = Failures::default();
        failures.unauthorized();
        assert_eq!(failures.wait(&pacing), None);
        failures.unauthorized();
        assert!(
            failures
                .wait(&pacing)
                .is_some_and(|w| w >= Duration::from_secs(2))
        );
        failures.unauthorized();
        assert_eq!(failures.count, 2);
        failures.opened();
        failures.reset();
        failures.unauthorized();
        assert_eq!(failures.wait(&pacing), None);
    }

    /// A stream the server ends with `reauth` is opened again with a new
    /// token and the last event id it heard, until `off`.
    #[tokio::test]
    async fn a_stream_reopens_after_reauth_from_where_it_stood() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "tok").await;
        Mock::given(method("GET"))
            .and(path("/api/v1/events"))
            .and(query_param("contests", "4"))
            .and(header("last-event-id", "2-0"))
            .and(header("authorization", "Bearer tok"))
            .respond_with(stream(
                "event: ready\ndata: {\"reset\":false}\nid: 2-0\n\n\
                 event: reset\ndata: {}\n\nevent: off\ndata: {}\n\n",
            ))
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/events"))
            .and(query_param("contests", "4"))
            .respond_with(stream(
                "event: ready\ndata: {\"reset\":true}\nid: 1-0\n\n\
                 event: change\ndata: {\"topic\":\"clarifications\",\"contest\":4}\nid: 2-0\n\n\
                 event: change\ndata: {\"topic\":\"submission\",\"subject\":9}\nid: 2-0\n\n\
                 event: reauth\ndata: {}\n\n",
            ))
            .with_priority(2)
            .mount(&server)
            .await;

        let live = Arc::new(LiveStreams::default());
        listen_until(client, &live, quick(), |c| c.offs == 1).await;
        assert_eq!(
            live.counts(),
            LiveCounts {
                opened: 2,
                reauths: 1,
                changes: 2,
                resets: 1,
                offs: 1,
                reopens: 1,
                ..LiveCounts::default()
            }
        );
        let logins = server
            .received_requests()
            .await
            .expect("requests are recorded")
            .iter()
            .filter(|r| r.url.path() == "/api/v1/auth/login")
            .count();
        assert_eq!(logins, 2, "the reauth renewed the token");
    }

    /// An announcement registered before a stream's first `ready` is part of
    /// the page's first read. One registered after it is heard once, from
    /// its send, even when its change comes before its POST is answered,
    /// and a later change or a lost place brings only what is new. One whose
    /// POST failed is never heard.
    #[test]
    fn an_announcement_is_heard_once_per_stream_from_its_send() {
        let live = LiveStreams::default();
        let mut stream = Stream::new(4);
        let early = live.sending(4);
        live.sent(early, true);
        stream.handle(
            event("ready", r#"{"reset":true}"#),
            false,
            &live,
            Instant::now(),
        );

        let failed = live.sending(4);
        live.sent(failed, false);
        let late = live.sending(4);
        let at = late.at;
        let change = || event("change", r#"{"topic":"clarifications","contest":4}"#);
        // Its change arrives before its POST is answered.
        stream.handle(change(), false, &live, at + Duration::from_millis(40));
        live.sent(late, true);
        stream.handle(change(), false, &live, at + Duration::from_millis(90));
        stream.handle(
            event("ready", r#"{"reset":true}"#),
            true,
            &live,
            at + Duration::from_millis(95),
        );
        stream.handle(event("change", r#"{"topic":"contest"}"#), false, &live, at);

        let summary = live.summarize(1);
        assert_eq!(summary.announcements, 2);
        assert_eq!(summary.counts.announcements_failed, 1);
        assert_eq!(summary.counts.lost_place, 1);
        assert_eq!(summary.announcements_heard, 1);
        assert!(
            (39.0..=41.0).contains(&summary.send_to_change_ms_max),
            "{summary:?}"
        );
    }

    #[tokio::test]
    async fn a_refused_open_is_tried_again_after_its_retry_after() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "tok").await;
        Mock::given(method("GET"))
            .and(path("/api/v1/events"))
            .and(query_param("contests", "4"))
            .respond_with(
                ResponseTemplate::new(503)
                    .insert_header("retry-after", "0")
                    .set_body_json(serde_json::json!({"code": "LIVE_UPDATES_OFF"})),
            )
            .up_to_n_times(2)
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/events"))
            .and(query_param("contests", "4"))
            .respond_with(stream(
                "event: ready\ndata: {\"reset\":true}\n\nevent: off\ndata: {}\n\n",
            ))
            .with_priority(2)
            .mount(&server)
            .await;
        let live = Arc::new(LiveStreams::default());
        listen_until(client, &live, quick(), |c| c.offs == 1).await;
        assert_eq!(
            live.counts(),
            LiveCounts {
                refused: 2,
                opened: 1,
                offs: 1,
                ..LiveCounts::default()
            }
        );
    }

    /// A stream that goes quiet without closing (a host gone, a forgotten
    /// NAT entry) counts as dropped once it has been silent `idle` long, and
    /// is opened again.
    #[tokio::test]
    async fn a_silent_stream_counts_as_dropped_and_is_opened_again() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let address = listener.local_addr().expect("address");
        let client = Client::new(
            format!("http://{address}"),
            crate::client::AuthCreds::Token("tok".into()),
        )
        .await
        .expect("client builds");
        tokio::spawn(async move {
            let mut held = Vec::new();
            loop {
                let (mut socket, _) = listener.accept().await.expect("a connection");
                let mut request = [0u8; 4096];
                let _ = socket.read(&mut request).await;
                let ready = "event: ready\ndata: {\"reset\":true}\n\n";
                let answer = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\
                     transfer-encoding: chunked\r\n\r\n{:x}\r\n{ready}\r\n",
                    ready.len()
                );
                socket.write_all(answer.as_bytes()).await.expect("answer");
                // Holds the connection open and says nothing more.
                held.push(socket);
            }
        });
        let live = Arc::new(LiveStreams::default());
        let pacing = Pacing {
            idle: Duration::from_millis(50),
            ..quick()
        };
        listen_until(client, &live, pacing, |c| c.opened >= 2).await;
        let counts = live.counts();
        assert!(counts.silent >= 1, "{counts:?}");
        assert_eq!(counts.drops, counts.silent);
    }

    /// A cause wrapping another, as a connect error wraps the OS's.
    #[derive(Debug)]
    struct Wrapped(std::io::Error);

    impl std::fmt::Display for Wrapped {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "connect failed")
        }
    }

    impl std::error::Error for Wrapped {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            Some(&self.0)
        }
    }

    /// Out of descriptors or local ports is the client's failure, however
    /// deep in the causes; refused, reset, timed out or anything else is the
    /// server's.
    #[test]
    fn only_running_out_of_descriptors_or_ports_is_the_clients_failure() {
        let os = |code| Wrapped(std::io::Error::from_raw_os_error(code));
        for code in [libc::EMFILE, libc::ENFILE, libc::EADDRNOTAVAIL] {
            assert!(is_client_side(&os(code)), "{code}");
        }
        for code in [libc::ECONNREFUSED, libc::ECONNRESET, libc::ETIMEDOUT] {
            assert!(!is_client_side(&os(code)), "{code}");
        }
        assert!(!is_client_side(&Wrapped(std::io::Error::other("tls"))));
    }

    #[cfg(unix)]
    #[test]
    fn the_open_file_limit_is_raised_to_the_hard_limit() {
        let raised = raise_open_files().expect("the limit is read");
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: `limit` is a valid `rlimit` for getrlimit to fill.
        assert_eq!(
            unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) },
            0
        );
        assert_eq!(limit.rlim_cur, limit.rlim_max);
        assert_eq!(raised, limit.rlim_cur);
    }

    #[test]
    fn the_peak_is_the_busiest_second() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        assert_eq!(peak_per_second(&[]), 0);
        assert_eq!(
            peak_per_second(&[ms(2_500), ms(0), ms(900), ms(1_000), ms(1_400), ms(3_900)]),
            3
        );
    }

    /// The changes a page hears before its read goes out are brought by one
    /// read, each timed from its own send.
    #[tokio::test]
    async fn a_page_reads_once_for_every_change_heard_before_its_read() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "tok").await;
        Mock::given(method("GET"))
            .and(path("/api/v1/contests/4/clarifications"))
            .respond_with(ResponseTemplate::new(200).set_body_string("[]"))
            .mount(&server)
            .await;
        let live = Arc::new(LiveStreams::default());
        let reader = Reader {
            client,
            path: "/api/v1/contests/4/clarifications".into(),
            pacing: Pacing {
                read_delay: Duration::from_millis(50),
                read_spread: Duration::ZERO,
                ..Pacing::default()
            },
            live: live.clone(),
            pending: Arc::default(),
        };
        let first = Instant::now();
        reader.ask(vec![first]);
        reader.ask(vec![first + Duration::from_millis(1)]);
        tokio::time::timeout(Duration::from_secs(30), live.until(|c| c.reads == 1))
            .await
            .expect("the read went out");
        assert_eq!(live.counts().read_errors, 0);
        assert_eq!(live.read_us.lock().unwrap().len(), 2);
        // The read waits its delay from the first send; the second change,
        // sent a millisecond later, waits that much less.
        assert!(live.summarize(1).send_to_read_ms_p50 >= 49.0);
    }

    /// A stream that dropped is timed from its drop to its next `ready`,
    /// and a reopen that lost its place reads everything again.
    #[test]
    fn a_reopen_is_timed_from_the_drop_and_a_lost_place_reads_everything() {
        let live = LiveStreams::default();
        let mut stream = Stream::new(4);
        let at = Instant::now();
        stream.handle(event("ready", r#"{"reset":false}"#), false, &live, at);
        assert!(!stream.read_all);
        stream.dropped_at = Some(at);
        stream.handle(
            event("ready", r#"{"reset":true}"#),
            true,
            &live,
            at + Duration::from_millis(1_500),
        );
        assert!(stream.read_all);
        assert_eq!(stream.dropped_at, None);
        let summary = live.summarize(1);
        assert_eq!(summary.counts.reopens, 1);
        assert!((1_499.0..=1_501.0).contains(&summary.reopen_ms_max));
    }
}
