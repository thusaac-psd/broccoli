//! Live streams held through a workload's replay (`--live-streams`): each
//! viewer keeps its contest's event stream open, as the web app does while
//! live updates are on, and announcements posted during the replay
//! (`--announce-every`) measure how long a posted change takes to reach the
//! open pages.
//!
//! A stream is reopened the way the web app reopens it: at once with a
//! renewed token after `reauth`, with `Last-Event-ID` so the server replays
//! what it missed; after `RECONNECT` when it drops or the server refuses
//! it (after the `Retry-After` of a 503). It ends for good on `off`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hdrhistogram::Histogram;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};

use crate::client::{Client, retry_after};

/// How long a stream waits before it is opened again after it dropped or
/// its open failed.
const RECONNECT: Duration = Duration::from_secs(1);

/// The topic of a change to a contest's clarifications, announcements
/// among them.
const CLARIFICATIONS: &str = "clarifications";

/// What the open streams met, shared by every stream of a run.
pub struct LiveStreams {
    counts: Mutex<LiveCounts>,
    /// Post to arrival of each announcement, per stream that heard it.
    heard_us: Mutex<Histogram<u64>>,
    /// When each announcement was posted, per contest, in order.
    posted: Mutex<HashMap<i32, Vec<Instant>>>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LiveCounts {
    /// Streams that the server opened (200).
    pub opened: u64,
    /// Opens the server refused busy or off (503).
    pub refused: u64,
    /// Opens the server refused for the token (401), each renewed.
    pub unauthorized: u64,
    /// Opens that failed otherwise: another status, or no connection.
    pub failed_opens: u64,
    /// Streams that ended without `reauth` or `off`.
    pub drops: u64,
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
    pub announcement_ms_p50: f64,
    pub announcement_ms_p95: f64,
    pub announcement_ms_p99: f64,
    pub announcement_ms_max: f64,
}

impl Default for LiveStreams {
    fn default() -> Self {
        Self {
            counts: Mutex::default(),
            heard_us: Mutex::new(
                Histogram::new_with_bounds(1, 3_600_000_000, 3).expect("the bounds are valid"),
            ),
            posted: Mutex::default(),
        }
    }
}

impl LiveStreams {
    /// Notes an announcement to `contest_id` posted at `at`.
    pub fn announced(&self, contest_id: i32, at: Instant) {
        self.posted
            .lock()
            .expect("the live posts' lock is not poisoned")
            .entry(contest_id)
            .or_default()
            .push(at);
    }

    /// Announcements posted to `contest_id` so far.
    fn posted(&self, contest_id: i32) -> usize {
        self.posted
            .lock()
            .expect("the live posts' lock is not poisoned")
            .get(&contest_id)
            .map_or(0, Vec::len)
    }

    /// A stream of `contest_id` that had heard `heard` of its announcements
    /// learns, at `now`, of every one posted since: each is counted heard,
    /// post to now.
    fn hear(&self, contest_id: i32, heard: &mut usize, now: Instant) {
        let posted = self
            .posted
            .lock()
            .expect("the live posts' lock is not poisoned");
        let Some(times) = posted.get(&contest_id) else {
            return;
        };
        let mut histogram = self
            .heard_us
            .lock()
            .expect("the live latency's lock is not poisoned");
        for at in &times[(*heard).min(times.len())..] {
            let us = now.saturating_duration_since(*at).as_micros() as u64;
            histogram
                .record(us.clamp(1, 3_600_000_000))
                .expect("the latency is within the bounds");
        }
        *heard = times.len();
    }

    fn count(&self, count: impl FnOnce(&mut LiveCounts)) {
        count(
            &mut self
                .counts
                .lock()
                .expect("the live counts' lock is not poisoned"),
        );
    }

    pub fn counts(&self) -> LiveCounts {
        *self
            .counts
            .lock()
            .expect("the live counts' lock is not poisoned")
    }

    pub fn summarize(&self, streams: u64) -> LiveSummary {
        let histogram = self
            .heard_us
            .lock()
            .expect("the live latency's lock is not poisoned");
        let ms = |q: f64| histogram.value_at_quantile(q) as f64 / 1000.0;
        let announcements = self
            .posted
            .lock()
            .expect("the live posts' lock is not poisoned")
            .values()
            .map(|times| times.len() as u64)
            .sum();
        LiveSummary {
            streams,
            counts: self.counts(),
            announcements,
            announcements_heard: histogram.len(),
            announcement_ms_p50: ms(0.50),
            announcement_ms_p95: ms(0.95),
            announcement_ms_p99: ms(0.99),
            announcement_ms_max: histogram.max() as f64 / 1000.0,
        }
    }
}

/// Holds `client`'s stream of contest `contest_id` open until the task is
/// aborted or the server turns live updates off.
pub async fn keep_listening(client: Client, contest_id: i32, live: Arc<LiveStreams>) {
    let mut last_id: Option<String> = None;
    // Announcements posted before the stream first opened are the page's
    // first read, not news it hears.
    let mut heard = live.posted(contest_id);
    loop {
        let (resp, token) = match client
            .open_live_stream(contest_id, last_id.as_deref())
            .await
        {
            Ok(opened) => opened,
            Err(_) => {
                live.count(|c| c.failed_opens += 1);
                tokio::time::sleep(RECONNECT).await;
                continue;
            }
        };
        match resp.status() {
            status if status.is_success() => {}
            StatusCode::UNAUTHORIZED => {
                live.count(|c| c.unauthorized += 1);
                if client.renew(&token).await.is_err() {
                    tokio::time::sleep(RECONNECT).await;
                }
                continue;
            }
            StatusCode::SERVICE_UNAVAILABLE => {
                live.count(|c| c.refused += 1);
                tokio::time::sleep(retry_after(&resp).unwrap_or(RECONNECT)).await;
                continue;
            }
            _ => {
                live.count(|c| c.failed_opens += 1);
                tokio::time::sleep(RECONNECT).await;
                continue;
            }
        }
        live.count(|c| c.opened += 1);
        let reopened = last_id.is_some();
        match listen(resp, contest_id, reopened, &mut last_id, &mut heard, &live).await {
            End::Reauth => {
                live.count(|c| c.reauths += 1);
                if client.renew(&token).await.is_err() {
                    tokio::time::sleep(RECONNECT).await;
                }
            }
            End::Off => {
                live.count(|c| c.offs += 1);
                return;
            }
            End::Dropped => {
                live.count(|c| c.drops += 1);
                tokio::time::sleep(RECONNECT).await;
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
}

#[derive(Deserialize)]
struct Ready {
    reset: bool,
}

#[derive(Deserialize)]
struct Change {
    topic: String,
}

/// Reads one open stream to its end.
async fn listen(
    mut resp: reqwest::Response,
    contest_id: i32,
    reopened: bool,
    last_id: &mut Option<String>,
    heard: &mut usize,
    live: &LiveStreams,
) -> End {
    let mut parser = SseParser::default();
    loop {
        let chunk = match resp.chunk().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) | Err(_) => return End::Dropped,
        };
        for event in parser.push(&chunk) {
            if let Some(id) = event.id {
                *last_id = Some(id);
            }
            match event.name.as_str() {
                "ready" => {
                    let reset = serde_json::from_str::<Ready>(&event.data).is_ok_and(|r| r.reset);
                    if reset && reopened {
                        live.count(|c| c.lost_place += 1);
                        live.hear(contest_id, heard, Instant::now());
                    }
                }
                "change" => {
                    live.count(|c| c.changes += 1);
                    if serde_json::from_str::<Change>(&event.data)
                        .is_ok_and(|change| change.topic == CLARIFICATIONS)
                    {
                        live.hear(contest_id, heard, Instant::now());
                    }
                }
                "reset" => {
                    live.count(|c| c.resets += 1);
                    live.hear(contest_id, heard, Instant::now());
                }
                "reauth" => return End::Reauth,
                "off" => return End::Off,
                _ => {}
            }
        }
    }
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
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn stream(body: &str) -> ResponseTemplate {
        ResponseTemplate::new(200)
            .insert_header("content-type", "text/event-stream")
            .set_body_string(body)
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

    /// A stream the server ends with `reauth` is opened again with a new
    /// token and the last event id it heard; the announcement posted before
    /// its change arrived is heard once, and `off` ends it for good.
    #[tokio::test]
    async fn a_stream_reopens_after_reauth_from_where_it_stood_until_off() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "tok").await;
        Mock::given(method("GET"))
            .and(path("/api/v1/contests/4/events"))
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
            .and(path("/api/v1/contests/4/events"))
            .respond_with(stream(
                "event: ready\ndata: {\"reset\":true}\nid: 1-0\n\n\
                 event: change\ndata: {\"topic\":\"clarifications\"}\nid: 2-0\n\n\
                 event: change\ndata: {\"topic\":\"submission\",\"subject\":9}\nid: 2-0\n\n\
                 event: reauth\ndata: {}\n\n",
            ))
            .with_priority(2)
            .mount(&server)
            .await;

        let live = Arc::new(LiveStreams::default());
        live.announced(4, Instant::now());
        let listening = tokio::spawn(keep_listening(client.clone(), 4, live.clone()));
        tokio::time::timeout(Duration::from_secs(10), listening)
            .await
            .expect("off ends the stream")
            .expect("the stream task runs");

        assert_eq!(
            live.counts(),
            LiveCounts {
                opened: 2,
                reauths: 1,
                changes: 2,
                resets: 1,
                offs: 1,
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
        // Posted before the stream opened: its first read, not news.
        assert_eq!(live.summarize(1).announcements_heard, 0);
    }

    #[tokio::test]
    async fn an_announcement_is_heard_once_per_stream_from_its_post() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "tok").await;
        let live = Arc::new(LiveStreams::default());
        let body = "event: ready\ndata: {\"reset\":true}\nid: 1-0\n\n\
                    event: change\ndata: {\"topic\":\"clarifications\"}\nid: 2-0\n\n\
                    event: change\ndata: {\"topic\":\"clarifications\"}\nid: 3-0\n\n\
                    event: off\ndata: {}\n\n";
        // Posted once the stream is open, as during the replay.
        Mock::given(method("GET"))
            .and(path("/api/v1/contests/4/events"))
            .respond_with(stream(body).set_delay(Duration::from_millis(50)))
            .mount(&server)
            .await;
        let listening = tokio::spawn(keep_listening(client, 4, live.clone()));
        tokio::task::yield_now().await;
        let posted_at = Instant::now();
        live.announced(4, posted_at);
        tokio::time::timeout(Duration::from_secs(10), listening)
            .await
            .expect("off ends the stream")
            .expect("the stream task runs");

        let summary = live.summarize(1);
        assert_eq!(summary.announcements, 1);
        assert_eq!(summary.announcements_heard, 1, "heard once, not per change");
        assert!(summary.announcement_ms_max >= 50.0, "{summary:?}");
    }

    #[tokio::test]
    async fn a_refused_open_is_tried_again_after_its_retry_after() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "tok").await;
        Mock::given(method("GET"))
            .and(path("/api/v1/contests/4/events"))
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
            .and(path("/api/v1/contests/4/events"))
            .respond_with(stream("event: off\ndata: {}\n\n"))
            .with_priority(2)
            .mount(&server)
            .await;
        let live = Arc::new(LiveStreams::default());
        tokio::time::timeout(
            Duration::from_secs(10),
            keep_listening(client, 4, live.clone()),
        )
        .await
        .expect("off ends the stream");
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
}
