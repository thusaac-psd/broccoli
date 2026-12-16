//! The CLICS Contest API over HTTP: one contest, two views, each behind its
//! Basic account ([`Accounts`]). Every answer comes from the view's latest
//! export and event log; the event feed streams the log, resumes after a
//! `since_token`, sends a keepalive newline when quiet, and is capped per
//! view so a misbehaving tool cannot hold every connection.

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::{HeaderValue, Request, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tracing::info;

use super::accounts::{Accounts, View};
use super::journal::{Event, Journal};
use super::model::Export;

/// The spec version served.
pub const VERSION: &str = "2026-01";

/// The longest the event feed stays quiet: CLICS asks for a newline at
/// least every 120 seconds.
pub const KEEPALIVE: Duration = Duration::from_secs(30);

/// The most event feeds open at once on one view.
pub const MAX_FEEDS: usize = 32;

/// What one view serves now.
pub struct Live {
    pub journal: Journal,
    pub export: Option<Export>,
    /// Why the view answers nothing now, if it does not.
    pub unavailable: Option<String>,
}

/// One view: its log and export, a signal that moves on each change, and
/// its open feeds.
pub struct ViewState {
    pub live: RwLock<Live>,
    pub changed: watch::Sender<u64>,
    feeds: Arc<Semaphore>,
}

impl ViewState {
    pub fn new(journal: Journal, unavailable: Option<String>) -> Arc<Self> {
        Arc::new(Self {
            live: RwLock::new(Live {
                journal,
                export: None,
                unavailable,
            }),
            changed: watch::channel(0).0,
            feeds: Arc::new(Semaphore::new(MAX_FEEDS)),
        })
    }

    /// How many event feeds are open now.
    pub fn open_feeds(&self) -> usize {
        MAX_FEEDS - self.feeds.available_permits()
    }

    /// Makes the view answer `why` (503), or serve again with `None`; its
    /// export and log stay, for when it serves again.
    pub fn set_unavailable(&self, why: Option<&str>) {
        let live = self.live.read().unwrap_or_else(|e| e.into_inner());
        if live.unavailable.as_deref() == why {
            return;
        }
        drop(live);
        self.update(|live| live.unavailable = why.map(str::to_owned));
    }

    /// Runs `change` on the view and tells its feeds.
    pub fn update<T>(&self, change: impl FnOnce(&mut Live) -> T) -> T {
        let out = {
            let mut live = self.live.write().unwrap_or_else(|e| e.into_inner());
            change(&mut live)
        };
        self.changed.send_modify(|n| *n += 1);
        out
    }
}

/// Everything the server answers from.
pub struct Bridge {
    pub accounts: Accounts,
    pub contest_id: String,
    pub views: HashMap<View, Arc<ViewState>>,
    /// Reads of the full view, which the log tells.
    pub full_reads: UseLog,
}

/// How often the log tells that the full view is read, after its first
/// read.
pub const USE_LOG_EVERY: Duration = Duration::from_secs(60);

/// The full view's reads, told in the log at its first read and then at
/// most once every [`USE_LOG_EVERY`], with how many came since.
#[derive(Default)]
pub struct UseLog {
    told: Mutex<(Option<Instant>, u64)>,
}

impl UseLog {
    /// Counts one read at `now`; the log line due, if one is.
    pub fn note(&self, now: Instant) -> Option<String> {
        let mut told = self.told.lock().unwrap_or_else(|e| e.into_inner());
        let (last, since) = &mut *told;
        *since += 1;
        let line = match last {
            None => {
                "the full view was read for the first time, results hidden by the freeze included"
                    .to_owned()
            }
            Some(at) if now.duration_since(*at) >= USE_LOG_EVERY => {
                format!("the full view was read {since} time(s) in the last minute or more")
            }
            Some(_) => return None,
        };
        *last = Some(now);
        *since = 0;
        Some(line)
    }
}

pub fn router(bridge: Arc<Bridge>) -> Router {
    Router::new().fallback(move |request: Request<Body>| {
        let bridge = bridge.clone();
        async move { answer(&bridge, request) }
    })
}

fn error(status: StatusCode, message: &str) -> Response {
    let mut response = (
        status,
        axum::Json(json!({ "code": status.as_u16(), "message": message })),
    )
        .into_response();
    if status == StatusCode::UNAUTHORIZED {
        response.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            HeaderValue::from_static("Basic realm=\"CLICS\""),
        );
    }
    if status == StatusCode::SERVICE_UNAVAILABLE {
        response
            .headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from_static("30"));
    }
    response
}

fn ok(value: &Value) -> Response {
    axum::Json(value).into_response()
}

fn answer(bridge: &Bridge, request: Request<Body>) -> Response {
    if request.method() != axum::http::Method::GET {
        return error(StatusCode::METHOD_NOT_ALLOWED, "this API is read-only");
    }
    let auth = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());
    let Some(view) = bridge.accounts.check(auth) else {
        return error(StatusCode::UNAUTHORIZED, "sign in as frozen or full");
    };
    if view == View::Full
        && let Some(line) = bridge.full_reads.note(Instant::now())
    {
        info!("{line}");
    }
    let Some(state) = bridge.views.get(&view) else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "this view is not served");
    };
    let path = request.uri().path().trim_end_matches('/');
    let query = request.uri().query().unwrap_or("");
    let parts: Vec<&str> = path.split('/').skip(1).collect();
    if parts.first() != Some(&"api") {
        return error(StatusCode::NOT_FOUND, "the API is under /api");
    }
    if parts.len() == 1 {
        return ok(&json!({
            "version": VERSION,
            "version_url": format!("https://ccs-specs.icpc.io/{VERSION}/contest_api"),
            "provider": { "name": "Broccoli", "version": env!("CARGO_PKG_VERSION") },
        }));
    }
    if parts[1] != "contests" {
        return error(StatusCode::NOT_FOUND, "no such endpoint");
    }
    let live = state.live.read().unwrap_or_else(|e| e.into_inner());
    if let Some(why) = &live.unavailable {
        return error(StatusCode::SERVICE_UNAVAILABLE, why);
    }
    let Some(export) = &live.export else {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the contest has not been read from the server yet",
        );
    };
    match &parts[2..] {
        [] => ok(&json!([export.contest])),
        [id, rest @ ..] if *id == bridge.contest_id => match rest {
            [] => ok(&export.contest),
            ["access"] => ok(&export.access),
            ["state"] => ok(&export.state),
            ["scoreboard"] => {
                if query.is_empty() {
                    ok(&export.scoreboard)
                } else {
                    error(StatusCode::BAD_REQUEST, "the scoreboard has no groups")
                }
            }
            ["event-feed"] => {
                let since = match since_token(query) {
                    Ok(since) => since,
                    Err(why) => return error(StatusCode::BAD_REQUEST, why),
                };
                let first = match since {
                    None => live.journal.events().to_vec(),
                    Some(token) => match live.journal.since(token) {
                        Some(events) => events.to_vec(),
                        None => {
                            return error(StatusCode::BAD_REQUEST, "no event has that token");
                        }
                    },
                };
                drop(live);
                let Ok(permit) = state.feeds.clone().try_acquire_owned() else {
                    return error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "too many event feeds are open on this view",
                    );
                };
                feed(state.clone(), first, permit)
            }
            [kind] => match export.collections.get(kind) {
                Some(objects) => ok(&Value::Array(objects.values().cloned().collect())),
                None => error(StatusCode::NOT_FOUND, "no such endpoint"),
            },
            [kind, object] => match export.collections.get(kind) {
                Some(objects) => match objects.get(*object) {
                    Some(value) => ok(value),
                    None => error(StatusCode::NOT_FOUND, "no such object"),
                },
                None => error(StatusCode::NOT_FOUND, "no such endpoint"),
            },
            _ => error(StatusCode::NOT_FOUND, "no such endpoint"),
        },
        _ => error(StatusCode::NOT_FOUND, "no such contest"),
    }
}

/// The event feed's `since_token`, refusing any other parameter.
fn since_token(query: &str) -> Result<Option<&str>, &'static str> {
    let mut since = None;
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        match pair.split_once('=') {
            Some(("since_token", token)) if !token.is_empty() => since = Some(token),
            _ => return Err("the event feed takes only since_token"),
        }
    }
    Ok(since)
}

fn line(event: &Event) -> Bytes {
    let mut text = serde_json::to_string(event).unwrap_or_default();
    text.push('\n');
    Bytes::from(text)
}

struct FeedState {
    state: Arc<ViewState>,
    backlog: std::collections::VecDeque<Bytes>,
    /// The token of the last event sent, or of the log's last event when
    /// the feed opened past it.
    sent: Option<String>,
    changed: watch::Receiver<u64>,
    _permit: OwnedSemaphorePermit,
}

impl FeedState {
    /// What to send next: the backlog, then what the log gained since the
    /// last event sent, or a newline after [`KEEPALIVE`] of quiet.
    async fn next(mut self) -> Option<(Result<Bytes, Infallible>, Self)> {
        if let Some(bytes) = self.backlog.pop_front() {
            return Some((Ok(bytes), self));
        }
        loop {
            tokio::select! {
                moved = self.changed.changed() => moved.ok()?,
                () = tokio::time::sleep(KEEPALIVE) => {
                    return Some((Ok(Bytes::from_static(b"\n")), self));
                }
            }
            let next: Vec<Event> = {
                let live = self.state.live.read().unwrap_or_else(|e| e.into_inner());
                // A view that stops serving (its staff signed out) ends
                // its feeds; a client reconnects once it serves again.
                if live.unavailable.is_some() {
                    return None;
                }
                match &self.sent {
                    Some(token) => live.journal.since(token)?.to_vec(),
                    None => live.journal.events().to_vec(),
                }
            };
            if let Some(last) = next.last() {
                self.sent = Some(last.token.clone());
                let mut bytes = Vec::new();
                for event in &next {
                    bytes.extend_from_slice(&line(event));
                }
                return Some((Ok(Bytes::from(bytes)), self));
            }
        }
    }
}

/// Streams `first`, then every event the view logs after them, with a
/// newline whenever the feed has been quiet for [`KEEPALIVE`].
fn feed(state: Arc<ViewState>, first: Vec<Event>, permit: OwnedSemaphorePermit) -> Response {
    let sent = first.last().map(|e| e.token.clone()).or_else(|| {
        state
            .live
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .journal
            .last_token()
            .map(str::to_owned)
    });
    let opened = FeedState {
        changed: state.changed.subscribe(),
        state,
        backlog: first.iter().map(line).collect(),
        sent,
        _permit: permit,
    };
    let stream = futures::stream::unfold(opened, FeedState::next);
    let mut response = Body::from_stream(stream).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/x-ndjson"),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_full_view_is_told_at_its_first_read_then_once_a_minute() {
        let log = UseLog::default();
        let start = Instant::now();
        let at = |secs: u64| start + Duration::from_secs(secs);
        assert!(log.note(at(0)).unwrap().contains("first time"));
        assert_eq!(log.note(at(10)), None);
        assert_eq!(log.note(at(59)), None);
        let line = log.note(at(60)).unwrap();
        assert!(line.contains("3 time(s)"), "{line}");
        assert_eq!(log.note(at(61)), None);
    }
}
