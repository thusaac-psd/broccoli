//! The live stream of a page (one per tab, carrying the site and the
//! contests it joins), the stream of one contest (for broadcast keys), and
//! the switch that turns live updates on (see
//! [`crate::services::live_events`]).

use std::convert::Infallible;
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use broccoli_server_sdk::permissions as perm;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::error::RecvError;
use tracing::{info, instrument};
use utoipa::ToSchema;

use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::extractors::query::AppQuery;
use crate::services::broadcast_key;
use crate::services::live_events::{self, Delivered, EntryId, Listener, Signal};
use crate::state::AppState;
use crate::utils::contest::find_contest;
use crate::utils::jwt;
use crate::visibility::{Action, Resource, Subject, VisibilityKernel};

/// How often an idle stream sends a comment, so proxies (nginx, Cloudflare
/// tunnels) and the browser keep the connection open.
pub const HEARTBEAT: Duration = Duration::from_secs(15);

/// How often a stream opened with a broadcast key checks that the key still
/// stands: a revoked key's stream ends within this.
pub const KEY_RECHECK: Duration = Duration::from_secs(10);

/// The most contests one stream joins: a tab shows one contest at a time,
/// and a few cover a page that briefly holds two while it navigates.
pub const MAX_JOINED_CONTESTS: usize = 4;

/// The body of a `change` event: what changed, never its content.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct LiveChange {
    /// `clarifications`, `contest`, `submission`, or a plugin's own topic
    /// as `<plugin_id>.<name>`.
    pub topic: String,
    /// The contest it happened in; absent for a site event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contest: Option<i32>,
    /// An id the viewer can already read, such as the viewer's own
    /// submission whose result changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<i64>,
}

/// The body of the `ready` event that opens every stream.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct LiveReady {
    /// The page must read everything it shows again: it sent no
    /// `Last-Event-ID`, or what it missed is no longer kept.
    pub reset: bool,
    /// The contests this stream hears: of those asked for, the ones the
    /// viewer may read. A contest asked for and missing here is refused:
    /// its views poll.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contests: Vec<i32>,
}

/// The query of `GET /events`.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct EventsQuery {
    /// The contests to hear besides the site, comma-separated, at most
    /// [`MAX_JOINED_CONTESTS`].
    #[serde(default)]
    pub contests: Option<String>,
}

/// The contest ids of `contests` (`1,2`), deduplicated in order.
fn parse_contests(contests: Option<&str>) -> Result<Vec<i32>, AppError> {
    let mut ids = Vec::new();
    for part in contests.unwrap_or("").split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let id: i32 = part
            .parse()
            .ok()
            .filter(|id| *id > 0)
            .ok_or_else(|| AppError::Validation(format!("not a contest id: {part:?}")))?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.len() > MAX_JOINED_CONTESTS {
        return Err(AppError::Validation(format!(
            "a stream joins at most {MAX_JOINED_CONTESTS} contests"
        )));
    }
    Ok(ids)
}

#[utoipa::path(
    get,
    path = "/events",
    tag = "Live",
    operation_id = "streamEvents",
    summary = "Hear when what a page shows changes",
    description = "A tab's one `text/event-stream`: it tells the page when what it shows has changed, so the page reads it again then instead of polling. It carries the site's events for the signed-in viewer (an admin list, the viewer's own submission outside a contest) and the events of each contest named in `contests` that the viewer may read. It opens with `ready` (`{reset, contests}`: read everything again when `reset`; `contests` lists the joined contests, and one asked for and missing is refused), then sends `change` events (`{topic, contest?, subject?}`, with an `id` to send back as `Last-Event-ID` on reconnect; every channel shares one id space, so a page that joins or leaves a contest reconnects without missing anything), `reset` (read everything again), and ends with `reauth` when the access token expires (reconnect with a fresh one) or `off` when an admin turns live updates off. An event carries no content: the page reads the change through the route that shows it. A comment is sent every 15 seconds while idle. 503 LIVE_UPDATES_OFF while live updates are off: poll, and try again after `Retry-After`.",
    params(
        EventsQuery,
        ("Last-Event-ID" = Option<String>, Header, description = "The id of the last event the page heard, to replay what it missed"),
    ),
    responses(
        (status = 200, description = "The event stream", content_type = "text/event-stream", body = String),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 503, description = "Live updates are off (LIVE_UPDATES_OFF), or this server cannot read their stream right now (QUEUE_UNAVAILABLE); carries Retry-After", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, headers, query))]
pub async fn stream_events(
    auth_user: Result<AuthUser, AppError>,
    State(state): State<AppState>,
    AppQuery(query): AppQuery<EventsQuery>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let receiver = state.live.subscribe();
    serving(&state)?;
    let asked = parse_contests(query.contests.as_deref())?;
    let auth_user = auth_user?;
    let kernel = VisibilityKernel::new(&state, Subject::from_auth_user(&auth_user));
    let mut contests = Vec::with_capacity(asked.len());
    for contest_id in asked {
        if kernel
            .decide(Action::Read, Resource::Contest(contest_id))
            .await?
            .is_denied()
        {
            continue;
        }
        contests.push(contest_id);
    }
    let listener = Listener {
        contests,
        site: true,
        user_id: Some(auth_user.user_id),
        staff: auth_user.has_permission(perm::CONTEST_MANAGE),
        permissions: auth_user.permissions.clone(),
    };
    let expires_in = token_expires_in(&state, &headers)?;
    Ok(open(&state, receiver, listener, &headers, expires_in, None).await)
}

/// Whether this server serves live updates now; otherwise the error that
/// tells the page to poll, and when to ask again.
fn serving(state: &AppState) -> Result<(), AppError> {
    // A server that has not read the switch yet does not know: the page
    // polls and asks again soon, not after the long wait an `off` asks for.
    if !state.live.switch_known() {
        return Err(AppError::QueueUnavailable);
    }
    if !state.live.switched_on() {
        return Err(AppError::LiveUpdatesOff);
    }
    // On, but this server cannot read the stream right now (Redis is not
    // answering): the page polls and asks again soon.
    if !state.live.is_on() {
        return Err(AppError::QueueUnavailable);
    }
    Ok(())
}

#[utoipa::path(
    get,
    path = "/{id}/events",
    tag = "Contests",
    operation_id = "streamContestEvents",
    summary = "Hear when a contest page's data changes",
    description = "A `text/event-stream` that tells a contest page when what it shows has changed, so it reads it again then instead of polling. It opens with `ready` (`{reset}`: read everything again when true), then sends `change` events (`{topic, subject?}`, with an `id` to send back as `Last-Event-ID` on reconnect), `reset` (read everything again), and ends with `reauth` when the access token expires (reconnect with a fresh one) or `off` when an admin turns live updates off. With a broadcast key for the contest (`X-Broadcast-Key`, see `createBroadcastKey`) instead of a token, the stream hears what the whole contest hears, whatever the contest publishes, and ends with `reauth` within 10 seconds of the key's revocation (the reconnect is answered 401 BROADCAST_KEY_INVALID). An event carries no content: the page reads the change through the route that shows it. A comment is sent every 15 seconds while idle. 503 LIVE_UPDATES_OFF while live updates are off: poll, and try again after `Retry-After`.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("Last-Event-ID" = Option<String>, Header, description = "The id of the last event the page heard, to replay what it missed"),
        ("X-Broadcast-Key" = Option<String>, Header, description = "A broadcast key for this contest, in place of a token"),
    ),
    responses(
        (status = 200, description = "The event stream", content_type = "text/event-stream", body = String),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID, BROADCAST_KEY_INVALID)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
        (status = 503, description = "Live updates are off (LIVE_UPDATES_OFF), or this server cannot read their stream right now (QUEUE_UNAVAILABLE); carries Retry-After", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, headers), fields(contest_id))]
pub async fn stream_contest_events(
    auth_user: Result<AuthUser, AppError>,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    // Subscribed before the switch is checked, so an `off` sent while this
    // request is checked still reaches its stream.
    let receiver = state.live.subscribe();
    serving(&state)?;
    // A stream opened with a broadcast key is the key's, as a plugin
    // request is: it hears what the whole contest hears, never a user's or
    // staff's events, whoever's token rides beside it.
    let pass = broadcast_key::authenticate(&state.db, &headers, state.clock.now()).await?;
    let (listener, expires_in, recheck) = match pass {
        Some(pass) => {
            if pass.contest_id != contest_id {
                return Err(AppError::NotFound("Contest not found".into()));
            }
            find_contest(&state.db, contest_id).await?;
            let listener = Listener {
                contests: vec![contest_id],
                ..Listener::default()
            };
            (listener, KEY_RECHECK, Some(state.clone()))
        }
        None => {
            let auth_user = auth_user?;
            let kernel = VisibilityKernel::new(&state, Subject::from_auth_user(&auth_user));
            if kernel
                .decide(Action::Read, Resource::Contest(contest_id))
                .await?
                .is_denied()
            {
                return Err(AppError::NotFound("Contest not found".into()));
            }
            let listener = Listener {
                contests: vec![contest_id],
                site: false,
                user_id: Some(auth_user.user_id),
                // Staff hear what only staff may read: private clarification
                // threads, which only a contest manager reads.
                staff: auth_user.has_permission(perm::CONTEST_MANAGE),
                permissions: auth_user.permissions.clone(),
            };
            // The stream lasts as long as the token that opened it: a role
            // or a contest it no longer may see takes effect at the next
            // reconnect, as for every read (`jwt::ACCESS_TOKEN_TTL`).
            (listener, token_expires_in(&state, &headers)?, None)
        }
    };
    Ok(open(&state, receiver, listener, &headers, expires_in, recheck).await)
}

/// The stream `listener` hears: its opening (`ready`, then what it missed
/// since `Last-Event-ID`), then every event it may hear, until its token
/// expires (or, with `recheck`, its broadcast key is revoked) or live
/// updates are turned off.
async fn open(
    state: &AppState,
    receiver: tokio::sync::broadcast::Receiver<Signal>,
    listener: Listener,
    headers: &HeaderMap,
    expires_in: Duration,
    recheck: Option<AppState>,
) -> Response {
    // The receiver is subscribed before the replay is read, so nothing
    // published between the two is lost; what both hold is sent once.
    let last_heard = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .and_then(EntryId::parse);
    let replayed = match last_heard {
        Some(after) => state.live.replay(after).await,
        None => None,
    };
    let reset = replayed.is_none();
    // Where the page stands once the opening is sent: after what was
    // replayed, or (reading everything again) at the stream's end. Sent
    // with `ready`, so a page that hears nothing more reconnects from here.
    let sent_through = match &replayed {
        Some(events) => events.last().map(|d| d.id).or(last_heard),
        None => state.live.last_id().await,
    };
    let mut ready = json_event(
        "ready",
        &LiveReady {
            reset,
            contests: listener.contests.clone(),
        },
    );
    if let Some(id) = sent_through {
        ready = ready.id(id.to_string());
    }

    let opening = std::iter::once(ready).chain(
        replayed
            .iter()
            .flatten()
            .filter(|delivered| listener.hears(&delivered.event))
            .map(change_event),
    );
    let opening: Vec<Event> = opening.collect();
    let live = LiveStream {
        receiver,
        listener,
        sent_through,
        expires: Box::pin(tokio::time::sleep(expires_in)),
        recheck: recheck.map(|state| KeyRecheck {
            state,
            headers: headers.clone(),
        }),
        ended: false,
    };
    let stream = futures::stream::iter(opening)
        .chain(futures::stream::unfold(live, LiveStream::next))
        .map(Ok::<_, Infallible>);

    let mut response = Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(HEARTBEAT))
        .into_response();
    let headers = response.headers_mut();
    // Proxies must pass each event on as it is written: nginx buffers a
    // response unless told not to, and a transform (compression) holds
    // bytes back.
    headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-transform"),
    );
    response
}

/// What a stream sends after its opening: the server's events this viewer
/// may hear, until its token expires or live updates are turned off.
struct LiveStream {
    receiver: tokio::sync::broadcast::Receiver<Signal>,
    listener: Listener,
    /// The last event id sent or replayed: one heard again is skipped.
    sent_through: Option<EntryId>,
    expires: std::pin::Pin<Box<tokio::time::Sleep>>,
    /// For a stream opened with a broadcast key: what to check the key
    /// with each time `expires` fires.
    recheck: Option<KeyRecheck>,
    ended: bool,
}

/// A broadcast key's stream checks its key again every [`KEY_RECHECK`].
struct KeyRecheck {
    state: AppState,
    headers: HeaderMap,
}

impl KeyRecheck {
    /// Whether the key still reads `contest_id`. A failed check (the
    /// database not answering) keeps the stream: the next check decides.
    async fn stands(&self, contest_id: i32) -> bool {
        let now = self.state.clock.now();
        match broadcast_key::authenticate(&self.state.db, &self.headers, now).await {
            Ok(pass) => pass.is_some_and(|pass| pass.contest_id == contest_id),
            Err(AppError::BroadcastKeyInvalid) => false,
            Err(_) => true,
        }
    }
}

impl LiveStream {
    async fn next(mut self) -> Option<(Event, Self)> {
        if self.ended {
            return None;
        }
        loop {
            let event = tokio::select! {
                () = &mut self.expires => {
                    if let Some(recheck) = &self.recheck
                        && let Some(&contest_id) = self.listener.contests.first()
                        && recheck.stands(contest_id).await
                    {
                        self.expires
                            .as_mut()
                            .reset(tokio::time::Instant::now() + KEY_RECHECK);
                        continue;
                    }
                    self.ended = true;
                    Event::default().event("reauth").data("{}")
                }
                signal = self.receiver.recv() => match signal {
                    Ok(Signal::Event(delivered)) => {
                        if self.sent_through.is_some_and(|through| delivered.id <= through) {
                            continue;
                        }
                        self.sent_through = Some(delivered.id);
                        if !self.listener.hears(&delivered.event) {
                            continue;
                        }
                        change_event(&delivered)
                    }
                    // This stream fell behind the server's buffer, or the
                    // server may have missed events: read everything again.
                    Ok(Signal::Reset) | Err(RecvError::Lagged(_)) => {
                        self.sent_through = None;
                        Event::default().event("reset").data("{}")
                    }
                    Ok(Signal::Off) | Err(RecvError::Closed) => {
                        self.ended = true;
                        Event::default().event("off").data("{}")
                    }
                    // The page reconnects with backoff, and polls meanwhile.
                    Ok(Signal::Down) => return None,
                    // The page reconnects at once, to another server.
                    Ok(Signal::ShuttingDown) => {
                        self.ended = true;
                        Event::default().event("reauth").data("{}")
                    }
                },
            };
            return Some((event, self));
        }
    }
}

fn json_event<T: Serialize>(name: &str, body: &T) -> Event {
    Event::default()
        .event(name)
        .data(serde_json::to_string(body).expect("a live event body serializes"))
}

fn change_event(delivered: &Delivered) -> Event {
    json_event(
        "change",
        &LiveChange {
            topic: delivered.event.topic.clone(),
            contest: delivered.event.contest_id,
            subject: delivered.event.subject,
        },
    )
    .id(delivered.id.to_string())
}

/// How long the request's access token has left, by the platform clock.
fn token_expires_in(state: &AppState, headers: &HeaderMap) -> Result<Duration, AppError> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or(AppError::TokenMissing)?;
    let now = state.clock.now();
    let claims = jwt::verify(token, &state.config.auth.jwt_secret, now)
        .map_err(|_| AppError::TokenInvalid)?;
    let left = claims.exp.saturating_sub(now.timestamp().max(0) as u64);
    Ok(Duration::from_secs(left))
}

/// Whether live updates are on, fleet-wide.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct LiveUpdatesStatus {
    pub on: bool,
}

#[utoipa::path(
    get,
    path = "/settings/live-updates",
    tag = "Admin",
    operation_id = "getLiveUpdates",
    summary = "Whether live updates are on",
    description = "Requires `system:admin`.",
    responses(
        (status = 200, description = "Whether live updates are on", body = LiveUpdatesStatus),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(user_id = auth_user.user_id))]
pub async fn get_live_updates(
    auth_user: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<LiveUpdatesStatus>, AppError> {
    auth_user.require_permission(perm::SYSTEM_ADMIN)?;
    let on = live_events::read_switch(&state.db).await?;
    Ok(Json(LiveUpdatesStatus { on }))
}

#[utoipa::path(
    put,
    path = "/settings/live-updates",
    tag = "Admin",
    operation_id = "setLiveUpdates",
    summary = "Turn live updates on or off",
    description = "Requires `system:admin`. Turns live updates on or off for every server at once, with no restart; on on a fresh install. While on, contest pages hear of changes over `GET /contests/{id}/events` and poll only at a slow safety pace; turning them off ends every open stream within seconds, and pages go back to polling.",
    request_body = LiveUpdatesStatus,
    responses(
        (status = 200, description = "Whether live updates are on now", body = LiveUpdatesStatus),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(user_id = auth_user.user_id, on = payload.on))]
pub async fn set_live_updates(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppJson(payload): AppJson<LiveUpdatesStatus>,
) -> Result<Json<LiveUpdatesStatus>, AppError> {
    auth_user.require_permission(perm::SYSTEM_ADMIN)?;
    live_events::write_switch(&state.db, payload.on).await?;
    // This server follows at once; the others within `SETTING_REFRESH`.
    state.live.set_on(payload.on);
    info!(on = payload.on, "Live updates switched");
    Ok(Json(payload))
}
