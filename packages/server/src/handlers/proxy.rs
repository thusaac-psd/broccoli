use crate::extractors::query::AppQuery;
use std::collections::HashMap;
use std::convert::Infallible;
use std::time::Duration;

use axum::http::HeaderValue;
use axum::http::header::{
    ACCEPT_ENCODING, AUTHORIZATION, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_TYPE, ETAG,
    IF_NONE_MATCH, VARY,
};
use axum::{
    body::{Body, to_bytes},
    extract::State,
    http::{HeaderMap, Method, Response, StatusCode},
    response::{
        IntoResponse, Sse,
        sse::{Event, KeepAlive},
    },
};
use plugin_core::http::{PluginHttpAuth, PluginHttpRequest, PluginHttpResponse};
use plugin_core::manifest::RouteList;

use crate::services::listed_rows::{ListRequest, Listed};

use crate::services::shared_reads::{self, Answer, Unserved};
use tracing::{debug, info, instrument, warn};

use crate::error::{AppError, ErrorBody, PluginFailure};
use crate::extractors::auth::{AuthUser, fresh_user};
use crate::extractors::path::AppPath;
use crate::services::plugin_output::PluginRefusal;
use crate::services::plugin_route_access::{authorize, canonical_ids};
use crate::state::AppState;
use crate::utils::jwt;

/// The caller of a plugin request, from its bearer token.
///
/// No `Authorization` header, or a non-Bearer scheme (a secret a client
/// addresses to the plugin itself), yields `None`: public plugin routes take
/// anonymous callers.
///
/// A Bearer token that is PRESENT but fails verification (expired, bad
/// signature, malformed) or is no longer fresh ([`fresh_user`]) is
/// `Err(TokenInvalid)`, a 401, exactly as core routes answer. Clients
/// refresh their access token on 401; treating such a token as anonymous
/// would instead show the caller a page as if they were signed out.
async fn authenticate(state: &AppState, headers: &HeaderMap) -> Result<Option<AuthUser>, AppError> {
    let Some(token) = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
    else {
        return Ok(None);
    };
    let claims = jwt::verify(token, &state.config.auth.jwt_secret, state.clock.now())
        .map_err(|_| AppError::TokenInvalid)?;
    fresh_user(state, claims)
        .await
        .map(|fresh| Some(fresh.user))
}

/// Whether a caller request header may be forwarded to a plugin handler.
///
/// Never forward the caller's *platform* credentials: a plugin receives identity
/// via the `auth` field, not raw headers. The access JWT rides `Authorization:
/// Bearer …` and the long-lived HttpOnly refresh token rides `Cookie`, so both
/// are dropped. A non-Bearer `Authorization` scheme (such as `Station <token>`)
/// is NOT a platform credential — it is a plugin-scoped secret the client
/// deliberately addresses to the plugin — so it passes through. An undecodable `Authorization` value is treated as a
/// credential and dropped. A broadcast key (`X-Broadcast-Key`) is a platform
/// credential too: the plugin learns only that the caller reads through one
/// (`contest.broadcast`).
fn is_forwardable_header(name: &str, value: Option<&str>) -> bool {
    if name.eq_ignore_ascii_case("cookie")
        || name.eq_ignore_ascii_case(crate::services::broadcast_key::HEADER)
    {
        return false;
    }
    if name.eq_ignore_ascii_case("authorization") {
        return match value {
            Some(v) => !v.trim_start().to_ascii_lowercase().starts_with("bearer "),
            None => false,
        };
    }
    true
}

async fn handle_plugin_request_impl(
    state: AppState,
    plugin_id: String,
    sub_path: String,
    method: Method,
    headers: HeaderMap,
    query: HashMap<String, String>,
    body: String,
) -> Result<Response<Body>, AppError> {
    let normalized_path = if sub_path.starts_with('/') {
        sub_path
    } else {
        format!("/{}", sub_path)
    };
    let normalized_path = normalized_path.trim_end_matches('/').to_string();

    info!(
        "Received request for plugin '{}', path '{}'",
        plugin_id, normalized_path
    );

    // A request that carries a broadcast key is the key's: its bearer token,
    // if any, is not read, so an organizer previewing an overlay sees what
    // goes on air, never their own staff view.
    let pass = crate::services::broadcast_key::authenticate(&state.db, &headers, state.clock.now())
        .await?;
    // Every authenticated request is checked for freshness, not only routes
    // with a manifest `permission`: a plugin also gates its own actions on the
    // forwarded `auth.permissions`.
    let auth_user = match pass {
        Some(_) => None,
        None => authenticate(&state, &headers).await?,
    };

    let (handler_name, access, shared, list, results_held, params) = {
        let registry = state
            .plugins
            .get_registry()
            .read()
            .map_err(|_| AppError::Internal("Failed to acquire plugin registry lock".into()))?;

        // A plugin the fleet has but this replica's files lack answers why
        // it cannot serve here, like one installed and not loaded; only a
        // plugin no replica knows is not found.
        let Some(entry) = registry.get(&plugin_id) else {
            if state.plugin_lifecycle.is_known(&plugin_id) {
                return Err(state.plugin_lifecycle.outage(&plugin_id).into());
            }
            warn!("Target plugin not found in registry");
            return Err(AppError::NotFound("Plugin not found".into()));
        };

        let matched_route = entry.router.at(&normalized_path).map_err(|_| {
            warn!("No matching route found in plugin router");
            AppError::NotFound("Route not found".into())
        })?;

        let route_info = matched_route
            .value
            .methods
            .get(&method.to_string())
            .ok_or_else(|| {
                warn!("HTTP method {} not allowed for this route", method);
                AppError::MethodNotAllowed
            })?;

        // A plugin that is installed but not loaded here (disabled, or
        // between loads) still names its routes; they answer why it cannot
        // serve them rather than a 404 that reads as "no such route".
        if entry.status != plugin_core::registry::PluginStatus::Loaded {
            return Err(state.plugin_lifecycle.outage(&plugin_id).into());
        }

        (
            route_info.handler.clone(),
            route_info.access.clone(),
            route_info.shared.clone(),
            route_info.list.clone(),
            route_info.results_held,
            matched_route
                .params
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect::<HashMap<String, String>>(),
        )
    };

    // A broadcast route's body cap, before any work on the request.
    if let plugin_core::manifest::RouteAccess::Broadcast { limits, .. } = &access
        && body.len() > limits.max_body_bytes
    {
        return Err(AppError::PayloadTooLarge(format!(
            "The body is larger than {} bytes",
            limits.max_body_bytes
        )));
    }
    let route_key = format!("{plugin_id}:{handler_name}");
    let resolved = authorize(
        &state,
        auth_user.as_ref(),
        pass,
        &access,
        &params,
        &route_key,
    )
    .await?;
    // A listed route's handler computes the whole list; the host pages it.
    let mut query = query;
    let list = list
        .map(|list| ListRequest::take(&mut query).map(|request| (list, request)))
        .transpose()?;
    let mut params = params;
    let mut normalized_path = normalized_path;
    canonical_ids(&access, &resolved, &mut params, &mut normalized_path);
    let row = resolved.row;

    let request = PluginHttpRequest {
        method: method.to_string(),
        path: normalized_path,
        params,
        query,
        headers: headers
            .iter()
            .filter(|(k, v)| is_forwardable_header(k.as_str(), v.to_str().ok()))
            .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or_default().to_string()))
            .collect(),
        body: serde_json::from_str(&body).ok(),
        auth: auth_user.map(|user| PluginHttpAuth {
            user_id: user.user_id,
            username: user.username,
            roles: user.roles,
            permissions: user.permissions,
        }),
        contest: resolved.contest,
        problem_id: resolved.problem_id,
        viewer: None,
    };
    let mut request = request;
    if results_held && let Some(contest) = request.contest.as_mut() {
        let (held, rule) = match &row {
            Some(row) => crate::services::results_hold::results_of(&state, row).await,
            None => (
                crate::services::results_hold::results_held(&state, contest.id).await,
                None,
            ),
        };
        contest.results_held = Some(held);
        contest.results_hold = rule;
    }

    info!("Forwarding request to plugin handler: {}", handler_name);

    let call = |request: PluginHttpRequest| {
        let (state, plugin_id, handler_name) = (&state, &plugin_id, &handler_name);
        async move {
            let request = serde_json::to_vec(&request).map_err(|e| {
                SharedFailure::from(AppError::Internal(format!(
                    "Failed to serialize plugin request: {e}"
                )))
            })?;
            let response = state
                .plugins
                .call_raw(plugin_id, handler_name, request, crate::route_call())
                .await
                .map_err(SharedFailure::from_plugin)?;
            serde_json::from_slice::<PluginHttpResponse>(&response).map_err(|e| {
                SharedFailure::from(AppError::Internal(format!(
                    "plugin '{plugin_id}' handler '{handler_name}' answered a malformed response: {e}"
                )))
            })
        }
    };

    if let Some(shared) = shared {
        let shared_request = shared_reads::shared_request(&request, &shared.query);
        let (answer, stale) = shared_answer(
            &state.shared_reads,
            &state.metrics,
            &plugin_id,
            &handler_name,
            &shared_request,
            Duration::from_millis(shared.max_age_ms),
            || state.plugin_config_cache.generation(),
            async || {
                let response = call(shared_request.clone()).await?;
                if response.per_viewer {
                    return Ok(Answer::PerViewer);
                }
                // A refusal is the class's answer too: shared with the
                // requests waiting for it and kept like any answer.
                if StatusCode::from_u16(response.status).is_ok_and(|s| s.is_client_error()) {
                    return Ok(Answer::Refused {
                        status: response.status,
                        body: response.body.map(std::sync::Arc::new),
                    });
                }
                if list.is_some() {
                    let (status, body) = plugin_json(&plugin_id, &handler_name, response)?;
                    // Hashing a large board is CPU work.
                    return tokio::task::spawn_blocking(move || Listed::new(body))
                        .await
                        .map_err(|e| {
                            AppError::Internal(format!("Failed to keep a listed answer: {e}"))
                        })?
                        .map(|listed| Answer::listed(status.as_u16(), listed))
                        .map_err(|e| {
                            AppError::Internal(format!("Failed to keep a listed answer: {e}"))
                                .into()
                        });
                }
                let (status, body) = plugin_body(&plugin_id, &handler_name, response)?;
                // Compressing and hashing a large board is CPU work.
                tokio::task::spawn_blocking(move || Answer::shared(status.as_u16(), body))
                    .await
                    .map_err(|e| {
                        AppError::Internal(format!("Failed to encode a shared answer: {e}")).into()
                    })
            },
        )
        .await?;
        if let Answer::Refused { status, body } = answer {
            let body = body.map(|body| (*body).clone());
            return Err(PluginRefusal::from_route_body(&plugin_id, status, body).into());
        }
        let answer = match (answer, &list) {
            (Answer::Listed { status, listed }, Some((route_list, request))) => {
                let (route_list, request) = (route_list.clone(), request.clone());
                let (plugin, handler) = (plugin_id.clone(), handler_name.clone());
                // Cutting, compressing and hashing a page of a large board is
                // CPU work.
                tokio::task::spawn_blocking(move || {
                    listed_page(&plugin, &handler, &route_list, &request, &listed)
                        .map(|page| Answer::shared(status, page))
                })
                .await
                .map_err(|e| {
                    AppError::Internal(format!("Failed to encode a shared answer: {e}"))
                })??
            }
            // An answer kept from before the route declared or dropped its
            // list, which lives until it is `max_age_ms` old.
            (Answer::Listed { .. }, None) | (Answer::Shared { .. }, Some(_)) => {
                return Err(AppError::PluginUnavailable);
            }
            (answer, _) => answer,
        };
        if let Answer::Shared {
            status,
            body,
            gzip,
            etag,
        } = answer
        {
            let header = |name| {
                headers
                    .get(name)
                    .and_then(|value: &HeaderValue| value.to_str().ok())
            };
            let (bytes, etag, encoded) = if shared_reads::accepts_gzip(header(ACCEPT_ENCODING)) {
                (gzip, shared_reads::gzip_etag(&etag), true)
            } else {
                (body, etag.to_string(), false)
            };
            return shared_response(status, bytes, encoded, &etag, header(IF_NONE_MATCH), stale);
        }
    }

    let response = call(request).await?;
    if crate::writes(&method) && StatusCode::from_u16(response.status).is_ok_and(|s| s.is_success())
    {
        // What the plugin's shared reads show may have changed.
        state.shared_reads.forget(&plugin_id);
    }
    if response.per_viewer {
        return Err(AppError::PluginFailed(PluginFailure::new(
            &plugin_id,
            "A plugin route answered per_viewer outside a shared read",
            &format!("{handler_name} answered per_viewer to a request that names its caller"),
        )));
    }
    if let Some((route_list, request)) = &list {
        let (status, body) = plugin_json(&plugin_id, &handler_name, response)?;
        let (route_list, request) = (route_list.clone(), request.clone());
        let (plugin, handler) = (plugin_id.clone(), handler_name.clone());
        let page = tokio::task::spawn_blocking(move || {
            let listed = Listed::new(body).map_err(|e| {
                AppError::Internal(format!("Failed to serialize plugin response body: {e}"))
            })?;
            listed_page(&plugin, &handler, &route_list, &request, &listed)
        })
        .await
        .map_err(|e| AppError::Internal(format!("Failed to page a listed answer: {e}")))??;
        return Response::builder()
            .status(status)
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(page))
            .map_err(|e| AppError::Internal(format!("Failed to build plugin response: {e}")));
    }
    plugin_answer(&plugin_id, &handler_name, response)
}

/// The page of a listed route's answer `body` that `request` asks for, as
/// JSON text. An answer that holds no list is the plugin's failure.
fn listed_page(
    plugin_id: &str,
    handler_name: &str,
    list: &RouteList,
    request: &ListRequest,
    listed: &Listed,
) -> Result<Vec<u8>, AppError> {
    let page = request.page(list, listed).map_err(|why| {
        AppError::PluginFailed(PluginFailure::new(
            plugin_id,
            "A listed plugin route answered no list",
            &format!("{handler_name}: {why}"),
        ))
    })?;
    serde_json::to_vec(&page)
        .map_err(|e| AppError::Internal(format!("Failed to serialize plugin response body: {e}")))
}

/// The header that marks a shared read's answer as stale: its computation
/// failed or ran out of time, and the last good answer is served in its
/// place. Its value is the answer's age in whole seconds.
pub const STALE_HEADER: &str = "x-broccoli-stale";

/// A plugin route call's failure, and whether it failed only because this
/// server was busy: the call missed its deadline, or the database was busy
/// or unreachable. A plugin that is not loaded here, is shutting down or
/// failed to build an instance is not busy, nor is a plugin's error or a
/// malformed answer.
pub(crate) struct SharedFailure {
    error: AppError,
    busy: bool,
}

impl SharedFailure {
    fn from_plugin(error: plugin_core::error::PluginError) -> Self {
        use plugin_core::error::PluginError;
        let busy = matches!(
            error,
            PluginError::Unavailable { .. }
                | PluginError::DatabaseBusy { .. }
                | PluginError::DatabaseUnavailable { .. }
                | PluginError::SqlBusy { .. }
        );
        Self {
            error: error.into(),
            busy,
        }
    }
}

impl From<AppError> for SharedFailure {
    fn from(error: AppError) -> Self {
        Self { error, busy: false }
    }
}

impl From<SharedFailure> for AppError {
    fn from(failure: SharedFailure) -> Self {
        failure.error
    }
}

impl shared_reads::Failure for SharedFailure {
    fn busy(&self) -> bool {
        self.busy
    }
}

/// The shared answer of `handler_name` of `plugin_id` to `request`, and its
/// age when it is stale: as [`shared_reads::SharedReads::get_or_compute`]
/// answers, unless no answer could be had only because the server is busy:
/// this request's computation failed busy ([`SharedFailure`]), the one it
/// waited for did, or the wait ran past [`shared_reads::WAIT_CAP`]. Then the
/// last good answer of the key, in the config generation current now
/// (`generation` is read again), is served while it is within
/// [`shared_reads::AGED_GRACE`] past its age, else the busy error. A
/// computation that failed for any other reason answers its error, to the
/// requests that waited for it too.
#[allow(clippy::too_many_arguments)]
async fn shared_answer<F>(
    reads: &shared_reads::SharedReads,
    metrics: &common::metrics::Metrics,
    plugin_id: &str,
    handler_name: &str,
    request: &PluginHttpRequest,
    max_age: Duration,
    generation: impl Fn() -> Option<u64>,
    compute: F,
) -> Result<(Answer, Option<Duration>), AppError>
where
    F: AsyncFnOnce() -> Result<Answer, SharedFailure>,
{
    let (busy, why) = match reads
        .get_or_compute(
            plugin_id,
            handler_name,
            request,
            max_age,
            generation(),
            compute,
        )
        .await
    {
        Ok(answer) => return Ok((answer, None)),
        Err(Unserved::Failed(failure)) if failure.busy => (failure.error, "failed"),
        Err(Unserved::Failed(failure)) => return Err(failure.error),
        Err(Unserved::LeaderFailed { busy: true }) => {
            (AppError::PluginUnavailable, "leader_failed")
        }
        // The computation waited for failed for a reason of the work: no
        // older answer stands in for a broken one.
        Err(Unserved::LeaderFailed { busy: false }) => return Err(AppError::PluginUnavailable),
        Err(Unserved::Waited) => (AppError::PluginUnavailable, "waited"),
    };
    let Some((answer, age)) = reads.last_good(plugin_id, handler_name, request, generation())
    else {
        return Err(busy);
    };
    metrics.shared_read_stale_total.add(
        1,
        &[
            opentelemetry::KeyValue::new("plugin_id", plugin_id.to_owned()),
            opentelemetry::KeyValue::new("why", why),
        ],
    );
    debug!(
        plugin_id,
        handler_name,
        age_ms = age.as_millis() as u64,
        why,
        "A shared read could not be computed; serving its last good answer, marked stale"
    );
    Ok((answer, Some(age)))
}

/// A shared read's answer: `bytes` (the body, or its gzip encoding when
/// `gzipped`) with the entity tag of that encoding, or a bodiless 304 when
/// the client already holds it (`if_none_match` names the tag). Every client
/// revalidates before it reuses the answer (`no-cache`), and no cache
/// between the server and the client keeps it (`private`): it was computed
/// for the caller's class of viewers. An encoded answer carries its
/// `Content-Encoding`, so the compression layer sends it as it is. A stale
/// answer (`stale` is its age) carries [`STALE_HEADER`].
fn shared_response(
    status: u16,
    bytes: std::sync::Arc<[u8]>,
    gzipped: bool,
    etag: &str,
    if_none_match: Option<&str>,
    stale: Option<Duration>,
) -> Result<Response<Body>, AppError> {
    let fresh = shared_reads::matches(if_none_match, etag);
    let mut builder = Response::builder()
        .header(ETAG, etag)
        .header(CACHE_CONTROL, "private, no-cache")
        .header(VARY, "Accept-Encoding");
    if let Some(age) = stale {
        builder = builder.header(STALE_HEADER, age.as_secs());
    }
    let built = if fresh {
        builder.status(StatusCode::NOT_MODIFIED).body(Body::empty())
    } else {
        let builder = builder
            .status(status)
            .header(CONTENT_TYPE, "application/json");
        let builder = if gzipped {
            builder.header(CONTENT_ENCODING, "gzip")
        } else {
            builder
        };
        builder.body(Body::from(axum::body::Bytes::from_owner(bytes)))
    };
    built.map_err(|e| AppError::Internal(format!("Failed to build plugin response: {e}")))
}

/// The host's response for what a plugin route handler answered. A plugin
/// sends only a status and a JSON body: the host writes every header, so a
/// plugin can neither set a cookie, redirect, widen CORS nor serve a page on
/// the host's origin. A success is the body as JSON; a client error is a
/// [`PluginRefusal`], the plugin's code under its id with a status a plugin
/// may refuse with; anything else, a server error included, is the host's
/// generic 500, so no internal detail a plugin put in the body reaches the
/// caller.
fn plugin_answer(
    plugin_id: &str,
    handler_name: &str,
    response: PluginHttpResponse,
) -> Result<Response<Body>, AppError> {
    let (status, body) = plugin_body(plugin_id, handler_name, response)?;
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(body))
        .map_err(|e| AppError::Internal(format!("Failed to build plugin response: {e}")))
}

/// The status and JSON body the host sends for a plugin route's successful
/// answer, or the error it answers instead; see [`plugin_answer`].
fn plugin_body(
    plugin_id: &str,
    handler_name: &str,
    response: PluginHttpResponse,
) -> Result<(StatusCode, Vec<u8>), AppError> {
    let (status, body) = plugin_json(plugin_id, handler_name, response)?;
    let body = serde_json::to_vec(&body).map_err(|e| {
        AppError::Internal(format!("Failed to serialize plugin response body: {e}"))
    })?;
    Ok((status, body))
}

/// [`plugin_body`] with the body as JSON.
fn plugin_json(
    plugin_id: &str,
    handler_name: &str,
    response: PluginHttpResponse,
) -> Result<(StatusCode, serde_json::Value), AppError> {
    let status = StatusCode::from_u16(response.status).ok();
    if status.is_some_and(|status| status.is_client_error()) {
        return Err(
            PluginRefusal::from_route_body(plugin_id, response.status, response.body).into(),
        );
    }
    let Some(status) = status.filter(|status| status.is_success()) else {
        return Err(AppError::PluginFailed(PluginFailure::new(
            plugin_id,
            "A plugin route answered a server error",
            &format!(
                "{handler_name} answered {}: {}",
                response.status,
                response.body.unwrap_or_default()
            ),
        )));
    };
    Ok((status, response.body.unwrap_or(serde_json::Value::Null)))
}

/// Stream changed snapshots of an existing GET route. Every read goes through
/// the ordinary proxy, including its authentication and plugin access checks.
async fn stream_plugin_request(
    state: AppState,
    plugin_id: String,
    sub_path: String,
    headers: HeaderMap,
    query: HashMap<String, String>,
    body: String,
) -> Result<Response<Body>, AppError> {
    // The stream compares and sends the reads' bodies as JSON text: a read
    // never answers it gzipped or "not modified".
    let mut headers = headers;
    headers.remove(ACCEPT_ENCODING);
    headers.remove(IF_NONE_MATCH);
    let read = move || {
        handle_plugin_request_impl(
            state.clone(),
            plugin_id.clone(),
            sub_path.clone(),
            Method::GET,
            headers.clone(),
            query.clone(),
            body.clone(),
        )
    };
    let first = read().await?;
    if !first.status().is_success() {
        return Ok(first);
    }
    let until = tokio::time::Instant::now() + Duration::from_secs(60);
    let stream =
        futures::stream::unfold((Some(first), None), move |(mut pending, mut previous)| {
            let read = read.clone();
            async move {
                loop {
                    let response = match pending.take() {
                        Some(first) => first,
                        None => {
                            tokio::time::sleep(Duration::from_secs(1)).await;
                            if tokio::time::Instant::now() >= until {
                                return None;
                            }
                            match read().await {
                                Ok(response) if response.status().is_success() => response,
                                _ => return None, // Reconnect through the normal HTTP auth flow.
                            }
                        }
                    };
                    // This is the finite JSON body produced by the proxy above,
                    // not an unbounded request or upstream network stream.
                    let bytes = to_bytes(response.into_body(), usize::MAX).await.ok()?;
                    if previous.as_ref() == Some(&bytes) {
                        continue;
                    }
                    let snapshot = std::str::from_utf8(&bytes).ok()?;
                    let event = Event::default().event("snapshot").data(snapshot);
                    previous = Some(bytes);
                    return Some((Ok::<_, Infallible>(event), (None, previous)));
                }
            }
        });
    let mut response = Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response();
    response
        .headers_mut()
        .insert("x-accel-buffering", "no".parse().unwrap());
    response
        .headers_mut()
        .insert("cache-control", "no-cache, no-transform".parse().unwrap());
    Ok(response)
}

macro_rules! proxy_handler {
    ($fn_name:ident, $method:ident, $op_id:expr, $summary:expr, request_body = $body_type:ty) => {
        #[utoipa::path(
            $method,
            path = "/{plugin_id}/{*path}",
            tag = "Plugins",
            operation_id = $op_id,
            summary = $summary,
            description = "Handles HTTP requests for plugin-defined routes. The plugin and route are determined by the path parameters. Before the request is forwarded to the plugin's Wasm handler, the host checks the access the route declares in the plugin manifest (sign-in, permission, contest participation) and resolves the contest and problem it addresses with the same visibility rules as the core routes. The plugin answers only a status and a JSON body; the host writes every header. Errors use the host error shape: a plugin's client error carries the plugin's code as `<plugin_id>.<CODE>` with status 400, 403, 404, 409, 413 or 429, and a plugin failure is a 500 INTERNAL_ERROR without detail.",
            params(
                ("plugin_id" = String, Path, description = "The unique identifier of the plugin"),
                ("path" = String, Path, description = "The sub-path defined in plugin's manifest")
            ),
            request_body = $body_type,
            responses(
                (status = 200, description = "Success", body = serde_json::Value),
                (status = 400, description = "A path parameter the route declares as an id is not one (VALIDATION_ERROR), or the plugin refused the request (`<plugin_id>.<CODE>`)", body = ErrorBody),
                (status = 401, description = "Unauthorized: no token, or an invalid or stale one (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
                (status = 403, description = "The caller lacks the route's permission (PERMISSION_DENIED), is not registered for its contest (CONTEST_NOT_REGISTERED), or the plugin refused the request (`<plugin_id>.<CODE>`)", body = ErrorBody),
                (status = 404, description = "Plugin, route, or the contest or problem the route addresses not found (NOT_FOUND), or the plugin found nothing (`<plugin_id>.<CODE>`)", body = ErrorBody),
                (status = 405, description = "Method Not Allowed", body = ErrorBody),
                (status = 409, description = "The plugin refused the request (`<plugin_id>.<CODE>`)", body = ErrorBody),
                (status = 413, description = "The plugin refused the request (`<plugin_id>.<CODE>`)", body = ErrorBody),
                (status = 429, description = "The plugin refused the request (`<plugin_id>.<CODE>`)", body = ErrorBody),
                (status = 500, description = "The plugin failed (INTERNAL_ERROR); the detail is logged, never returned", body = ErrorBody),
                (status = 503, description = "The plugin is disabled (PLUGIN_DISABLED), loaded on no server (PLUGIN_NOT_LOADED), or served by another server but not this one (PLUGIN_NOT_LOADED_HERE), each naming it in details.plugin_id and carrying Retry-After; or it or a plugin this request needs could not answer in time (PLUGIN_UNAVAILABLE, carries Retry-After)", body = ErrorBody),
            ),
            security(("jwt" = []))
        )]
        #[instrument(skip(state, headers, body), fields(plugin_id = %plugin_id, sub_path = %sub_path))]
        pub async fn $fn_name(
            State(state): State<AppState>,
            AppPath((plugin_id, sub_path)): AppPath<(String, String)>,
            method: Method,
            headers: HeaderMap,
            AppQuery(query): AppQuery<HashMap<String, String>>,
            body: String,
        ) -> Result<impl IntoResponse, AppError> {
            handle_plugin_request_impl(state, plugin_id, sub_path, method, headers, query, body).await
        }
    };

    ($fn_name:ident, $method:ident, $op_id:expr, $summary:expr) => {
        #[utoipa::path(
            $method,
            path = "/{plugin_id}/{*path}",
            tag = "Plugins",
            operation_id = $op_id,
            summary = $summary,
            description = "Handles HTTP requests for plugin-defined routes. The plugin and route are determined by the path parameters. Before the request is forwarded to the plugin's Wasm handler, the host checks the access the route declares in the plugin manifest (sign-in, permission, contest participation) and resolves the contest and problem it addresses with the same visibility rules as the core routes. The plugin answers only a status and a JSON body; the host writes every header. Errors use the host error shape: a plugin's client error carries the plugin's code as `<plugin_id>.<CODE>` with status 400, 403, 404, 409, 413 or 429, and a plugin failure is a 500 INTERNAL_ERROR without detail.",
            params(
                ("plugin_id" = String, Path, description = "The unique identifier of the plugin"),
                ("path" = String, Path, description = "The sub-path defined in plugin's manifest")
            ),
            responses(
                (status = 200, description = "Success", body = serde_json::Value),
                (status = 400, description = "A path parameter the route declares as an id is not one (VALIDATION_ERROR), or the plugin refused the request (`<plugin_id>.<CODE>`)", body = ErrorBody),
                (status = 401, description = "Unauthorized: no token, or an invalid or stale one (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
                (status = 403, description = "The caller lacks the route's permission (PERMISSION_DENIED), is not registered for its contest (CONTEST_NOT_REGISTERED), or the plugin refused the request (`<plugin_id>.<CODE>`)", body = ErrorBody),
                (status = 404, description = "Plugin, route, or the contest or problem the route addresses not found (NOT_FOUND), or the plugin found nothing (`<plugin_id>.<CODE>`)", body = ErrorBody),
                (status = 405, description = "Method Not Allowed", body = ErrorBody),
                (status = 409, description = "The plugin refused the request (`<plugin_id>.<CODE>`)", body = ErrorBody),
                (status = 413, description = "The plugin refused the request (`<plugin_id>.<CODE>`)", body = ErrorBody),
                (status = 429, description = "The plugin refused the request (`<plugin_id>.<CODE>`)", body = ErrorBody),
                (status = 500, description = "The plugin failed (INTERNAL_ERROR); the detail is logged, never returned", body = ErrorBody),
                (status = 503, description = "The plugin is disabled (PLUGIN_DISABLED), loaded on no server (PLUGIN_NOT_LOADED), or served by another server but not this one (PLUGIN_NOT_LOADED_HERE), each naming it in details.plugin_id and carrying Retry-After; or it or a plugin this request needs could not answer in time (PLUGIN_UNAVAILABLE, carries Retry-After)", body = ErrorBody),
            ),
            security(("jwt" = []))
        )]
        #[instrument(skip(state, headers, body), fields(plugin_id = %plugin_id, sub_path = %sub_path))]
        pub async fn $fn_name(
            State(state): State<AppState>,
            AppPath((plugin_id, sub_path)): AppPath<(String, String)>,
            method: Method,
            headers: HeaderMap,
            AppQuery(query): AppQuery<HashMap<String, String>>,
            body: String,
        ) -> Result<impl IntoResponse, AppError> {
            if method == Method::GET
                && headers.get("accept").is_some_and(|value| value == "text/event-stream")
            {
                return stream_plugin_request(state, plugin_id, sub_path, headers, query, body).await;
            }
            handle_plugin_request_impl(state, plugin_id, sub_path, method, headers, query, body).await
        }
    };
}

proxy_handler!(
    post_plugin_request,
    post,
    "postPluginRequest",
    "POST proxy to plugin route",
    request_body = serde_json::Value
);
proxy_handler!(
    put_plugin_request,
    put,
    "putPluginRequest",
    "PUT proxy to plugin route",
    request_body = serde_json::Value
);
proxy_handler!(
    delete_plugin_request,
    delete,
    "deletePluginRequest",
    "DELETE proxy to plugin route",
    request_body = serde_json::Value
);
proxy_handler!(
    patch_plugin_request,
    patch,
    "patchPluginRequest",
    "PATCH proxy to plugin route",
    request_body = serde_json::Value
);

proxy_handler!(
    get_plugin_request,
    get,
    "getPluginRequest",
    "GET proxy to plugin route"
);
proxy_handler!(
    head_plugin_request,
    head,
    "headPluginRequest",
    "HEAD proxy to plugin route"
);
proxy_handler!(
    options_plugin_request,
    options,
    "optionsPluginRequest",
    "OPTIONS proxy to plugin route"
);
proxy_handler!(
    trace_plugin_request,
    trace,
    "tracePluginRequest",
    "TRACE proxy to plugin route"
);

#[cfg(test)]
mod tests {
    use super::is_forwardable_header;

    /// Helpers for the stale fallback tests: a board request of one viewer
    /// class, a read of it through [`super::shared_answer`], and its
    /// response as the proxy would send it.
    mod stale {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::time::Duration;

        use axum::body::Body;
        use axum::http::Response;
        use axum::response::IntoResponse;
        use plugin_core::http::{PluginHttpAuth, PluginHttpRequest};

        use super::super::{SharedFailure, shared_answer, shared_response};
        use crate::error::AppError;
        use crate::services::shared_reads::{Answer, SharedReads, shared_request};

        pub const MAX_AGE: Duration = Duration::from_secs(2);

        /// The board request of a viewer signed in with `permissions`, or of
        /// a guest when `None`.
        pub fn board(permissions: Option<&[&str]>) -> PluginHttpRequest {
            shared_request(
                &PluginHttpRequest {
                    method: "GET".into(),
                    path: "/contests/7/standings".into(),
                    params: Default::default(),
                    query: Default::default(),
                    headers: Default::default(),
                    body: None,
                    auth: permissions.map(|permissions| PluginHttpAuth {
                        user_id: 1,
                        username: "u".into(),
                        roles: vec![],
                        permissions: permissions.iter().map(|p| p.to_string()).collect(),
                    }),
                    contest: None,
                    problem_id: None,
                    viewer: None,
                },
                &[],
            )
        }

        /// A route call that missed its deadline.
        pub fn missed() -> Result<Answer, SharedFailure> {
            Err(SharedFailure::from_plugin(
                plugin_core::error::PluginError::Unavailable {
                    plugin_id: "p".into(),
                    func_name: "standings".into(),
                },
            ))
        }

        /// A route call whose plugin answered something malformed: a failure
        /// of the work, not of load.
        pub fn broken() -> Result<Answer, SharedFailure> {
            Err(AppError::Internal("malformed".into()).into())
        }

        pub fn good(body: &'static str) -> Result<Answer, SharedFailure> {
            Ok(Answer::shared(200, body.as_bytes().to_vec()))
        }

        /// Read `request` in the generation `generation` holds when the read
        /// asks, computing it with `compute` after `delay`.
        pub async fn read(
            reads: &SharedReads,
            request: &PluginHttpRequest,
            generation: &Arc<AtomicU64>,
            delay: Option<Duration>,
            compute: fn() -> Result<Answer, SharedFailure>,
        ) -> Result<(Answer, Option<Duration>), AppError> {
            let (metrics, _provider) = common::observability::init_metrics_local("test");
            shared_answer(
                reads,
                &metrics,
                "p",
                "standings",
                request,
                MAX_AGE,
                || Some(generation.load(Ordering::SeqCst)),
                async || {
                    match delay {
                        Some(Duration::MAX) => std::future::pending::<()>().await,
                        Some(delay) => tokio::time::sleep(delay).await,
                        None => {}
                    }
                    compute()
                },
            )
            .await
        }

        /// The response the proxy sends for `served`, to a client holding
        /// `etag`.
        pub fn response(
            served: Result<(Answer, Option<Duration>), AppError>,
            etag_held: Option<&str>,
        ) -> Response<Body> {
            match served {
                Ok((
                    Answer::Shared {
                        status, body, etag, ..
                    },
                    stale,
                )) => shared_response(status, body, false, &etag, etag_held, stale).unwrap(),
                Ok((other, _)) => panic!("not a shared answer: {other:?}"),
                Err(e) => e.into_response(),
            }
        }

        pub async fn body(response: Response<Body>) -> Vec<u8> {
            axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap()
                .to_vec()
        }
    }

    /// A board whose computation misses its deadline is answered with its
    /// last good answer, marked stale with its age, while that answer is
    /// within `AGED_GRACE` past its age, even though a write made it out of
    /// date for normal reads; past the grace the request is answered busy
    /// (503). A computation that succeeds is always preferred to it, and a
    /// client that holds the stale answer's tag gets a 304, marked too.
    #[tokio::test(start_paused = true)]
    async fn a_board_whose_computation_misses_its_deadline_is_served_stale_within_grace_and_busy_past_it()
     {
        use super::STALE_HEADER;
        use crate::services::shared_reads::{AGED_GRACE, SharedReads};
        use axum::http::StatusCode;
        use stale::*;
        use std::sync::Arc;
        use std::time::Duration;

        let reads = SharedReads::default();
        let request = board(None);
        let generation = Arc::new(Default::default());
        read(&reads, &request, &generation, None, || good("good"))
            .await
            .unwrap();
        // A judged submission makes the board out of date for normal reads.
        reads.forget("p");
        tokio::time::advance(Duration::from_secs(5)).await;

        let stale = response(
            read(&reads, &request, &generation, None, missed).await,
            None,
        );
        assert_eq!(stale.status(), StatusCode::OK);
        assert_eq!(stale.headers()[STALE_HEADER], "5");
        let etag = stale.headers()["etag"].to_str().unwrap().to_owned();
        assert_eq!(body(stale).await, b"good");

        // A client that already holds it revalidates to a 304, still marked.
        let revalidated = response(
            read(&reads, &request, &generation, None, missed).await,
            Some(&etag),
        );
        assert_eq!(revalidated.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(revalidated.headers()[STALE_HEADER], "5");

        // A computation that succeeds is served fresh, with no mark.
        let fresh = response(
            read(&reads, &request, &generation, None, || good("fresh")).await,
            None,
        );
        assert_eq!(fresh.status(), StatusCode::OK);
        assert!(fresh.headers().get(STALE_HEADER).is_none());
        assert_eq!(body(fresh).await, b"fresh");

        tokio::time::advance(MAX_AGE + AGED_GRACE).await;
        let busy = response(
            read(&reads, &request, &generation, None, missed).await,
            None,
        );
        assert_eq!(busy.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(busy.headers().get(STALE_HEADER).is_none());
    }

    /// The stale answer's age counts from when its computation began, not
    /// when it finished: a board that took 3 s to compute is 3 s older than
    /// its store time says, and its grace ends 3 s sooner.
    #[tokio::test(start_paused = true)]
    async fn a_stale_answers_age_counts_from_when_its_computation_began() {
        use super::STALE_HEADER;
        use crate::services::shared_reads::{AGED_GRACE, SharedReads};
        use axum::http::StatusCode;
        use stale::*;
        use std::sync::Arc;
        use std::time::Duration;

        let reads = SharedReads::default();
        let request = board(None);
        let generation = Arc::new(Default::default());
        let slow = Some(Duration::from_secs(3));
        read(&reads, &request, &generation, slow, || good("good"))
            .await
            .unwrap();
        reads.forget("p");
        tokio::time::advance(Duration::from_secs(1)).await;

        let stale = response(
            read(&reads, &request, &generation, None, missed).await,
            None,
        );
        assert_eq!(stale.headers()[STALE_HEADER], "4");

        tokio::time::advance(MAX_AGE + AGED_GRACE - Duration::from_secs(4)).await;
        let busy = response(
            read(&reads, &request, &generation, None, missed).await,
            None,
        );
        assert_eq!(busy.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    /// A request that waits on another's computation of its board, past the
    /// wait's cap, is served the last good answer marked stale; and when the
    /// config changes while it waits (a board made private), the generation
    /// is read again and no answer of the old one is served.
    #[tokio::test(start_paused = true)]
    async fn a_request_waiting_on_a_stuck_computation_is_served_stale_but_never_across_a_config_change()
     {
        use super::STALE_HEADER;
        use crate::services::shared_reads::{SharedReads, WAIT_CAP};
        use axum::http::StatusCode;
        use stale::*;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::time::Duration;

        let reads = SharedReads::default();
        let request = board(None);
        let generation = Arc::new(AtomicU64::new(0));
        read(&reads, &request, &generation, None, || good("good"))
            .await
            .unwrap();
        reads.forget("p");

        let spawn = |delay| {
            let (reads, request, generation) = (reads.clone(), request.clone(), generation.clone());
            tokio::spawn(async move {
                read(&reads, &request, &generation, delay, || good("late")).await
            })
        };
        let _stuck_leader = spawn(Some(Duration::MAX));
        tokio::task::yield_now().await;
        let waited = response(spawn(None).await.unwrap(), None);
        assert_eq!(waited.status(), StatusCode::OK);
        assert_eq!(
            waited.headers()[STALE_HEADER],
            WAIT_CAP.as_secs().to_string()
        );

        // The board is made private while this request waits on the same
        // stuck computation: it began in generation 0, ends in 1.
        let follower = spawn(None);
        tokio::task::yield_now().await;
        generation.store(1, Ordering::SeqCst);
        let refused = response(follower.await.unwrap(), None);
        assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(refused.headers().get(STALE_HEADER).is_none());
    }

    /// A computation that fails for a reason of the work (a plugin's
    /// malformed answer, a bug), not of load, is never covered by an older
    /// answer: neither the request that ran it nor those that waited for it
    /// are served stale.
    #[tokio::test(start_paused = true)]
    async fn a_board_that_fails_for_a_reason_of_the_work_is_never_served_stale() {
        use super::STALE_HEADER;
        use crate::services::shared_reads::SharedReads;
        use axum::http::StatusCode;
        use stale::*;
        use std::sync::Arc;
        use std::time::Duration;

        let reads = SharedReads::default();
        let request = board(None);
        let generation = Arc::new(Default::default());
        read(&reads, &request, &generation, None, || good("good"))
            .await
            .unwrap();
        reads.forget("p");

        let leader = {
            let (reads, request, generation) = (reads.clone(), request.clone(), generation.clone());
            tokio::spawn(async move {
                read(
                    &reads,
                    &request,
                    &generation,
                    Some(Duration::from_secs(1)),
                    broken,
                )
                .await
            })
        };
        tokio::task::yield_now().await;
        let follower = response(
            read(&reads, &request, &generation, None, || good("x")).await,
            None,
        );
        assert_eq!(follower.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(follower.headers().get(STALE_HEADER).is_none());
        let leader = response(leader.await.unwrap(), None);
        assert_eq!(leader.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(leader.headers().get(STALE_HEADER).is_none());
    }

    /// Only a shared answer is served stale: when the last answer of the key
    /// is a refusal or "per viewer", a busy failure answers busy.
    #[tokio::test(start_paused = true)]
    async fn a_refusal_or_a_per_viewer_answer_is_never_served_stale() {
        use crate::services::shared_reads::{Answer, SharedReads};
        use axum::http::StatusCode;
        use stale::*;
        use std::sync::Arc;

        let refused: fn() -> Result<Answer, super::SharedFailure> = || {
            Ok(Answer::Refused {
                status: 403,
                body: None,
            })
        };
        let per_viewer: fn() -> Result<Answer, super::SharedFailure> = || Ok(Answer::PerViewer);
        for last in [refused, per_viewer] {
            let reads = SharedReads::default();
            let request = board(None);
            let generation = Arc::new(Default::default());
            read(&reads, &request, &generation, None, last)
                .await
                .unwrap();
            reads.forget("p");
            let busy = response(
                read(&reads, &request, &generation, None, missed).await,
                None,
            );
            assert_eq!(busy.status(), StatusCode::SERVICE_UNAVAILABLE);
        }
    }

    /// One viewer class's last good answer never stands in for another's:
    /// a guest whose board fails busy is not served the staff board.
    #[tokio::test(start_paused = true)]
    async fn one_viewer_classs_last_good_answer_is_never_served_to_another() {
        use crate::services::shared_reads::SharedReads;
        use axum::http::StatusCode;
        use stale::*;
        use std::sync::Arc;

        let reads = SharedReads::default();
        let generation = Arc::new(Default::default());
        let staff = board(Some(&["contest:manage"]));
        read(&reads, &staff, &generation, None, || good("staff board"))
            .await
            .unwrap();
        let guest = response(
            read(&reads, &board(None), &generation, None, missed).await,
            None,
        );
        assert_eq!(guest.status(), StatusCode::SERVICE_UNAVAILABLE);
        let signed_in = response(
            read(&reads, &board(Some(&[])), &generation, None, missed).await,
            None,
        );
        assert_eq!(signed_in.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    /// A route's server error answers the host's internal error, and its
    /// body, the plugin's text, goes only to a host line about the plugin.
    #[test]
    fn a_routes_server_error_body_is_the_plugins_text_never_the_hosts_error() {
        let answer = super::plugin_answer(
            "p",
            "h",
            plugin_core::http::PluginHttpResponse {
                status: 500,
                body: Some(serde_json::json!("x".repeat(100_000))),
                per_viewer: false,
            },
        );
        match answer {
            Err(crate::error::AppError::PluginFailed(failure)) => {
                assert_eq!(failure.plugin_id(), "p");
                let text = failure.text();
                assert!(text.starts_with("h answered 500: "), "{}", &text[..40]);
                assert!(
                    text.len() < plugin_core::guest_log::MAX_LINE_BYTES + 64,
                    "the failure holds one bounded line of the plugin's text: {}",
                    text.len()
                );
            }
            other => panic!("expected a plugin failure, got {other:?}"),
        }
    }

    #[test]
    fn drops_platform_bearer_token() {
        // The access JWT must never reach a plugin, in any case variant.
        assert!(!is_forwardable_header(
            "authorization",
            Some("Bearer abc.def.ghi")
        ));
        assert!(!is_forwardable_header("Authorization", Some("bearer abc")));
        assert!(!is_forwardable_header(
            "authorization",
            Some("  Bearer  abc")
        ));
    }

    #[test]
    fn always_drops_cookie() {
        // Carries the long-lived HttpOnly refresh token.
        assert!(!is_forwardable_header("cookie", Some("refresh=xyz")));
        assert!(!is_forwardable_header("Cookie", None));
    }

    #[test]
    fn always_drops_a_broadcast_key() {
        assert!(!is_forwardable_header("x-broadcast-key", Some("bk_abc")));
        assert!(!is_forwardable_header("X-Broadcast-Key", None));
    }

    #[test]
    fn forwards_non_bearer_authorization_scheme() {
        // A plugin-scoped secret is addressed to the plugin, not a platform
        // credential — it must pass through so the plugin can validate it.
        assert!(is_forwardable_header(
            "authorization",
            Some("Station tok-7f3a")
        ));
        assert!(is_forwardable_header("Authorization", Some("ApiKey k123")));
    }

    #[test]
    fn drops_undecodable_authorization() {
        // A value we cannot read as UTF-8 is treated as a credential and dropped.
        assert!(!is_forwardable_header("authorization", None));
    }

    #[test]
    fn forwards_ordinary_headers() {
        assert!(is_forwardable_header(
            "content-type",
            Some("application/json")
        ));
        assert!(is_forwardable_header("x-forwarded-for", Some("10.0.0.1")));
        assert!(is_forwardable_header("accept", Some("*/*")));
    }
}
