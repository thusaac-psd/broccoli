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
use tracing::{info, instrument, warn};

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
/// credential and dropped.
fn is_forwardable_header(name: &str, value: Option<&str>) -> bool {
    if name.eq_ignore_ascii_case("cookie") {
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

    // Every authenticated request is checked for freshness, not only routes
    // with a manifest `permission`: a plugin also gates its own actions on the
    // forwarded `auth.permissions`.
    let auth_user = authenticate(&state, &headers).await?;

    let (handler_name, access, shared, list, params) = {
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
            matched_route
                .params
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect::<HashMap<String, String>>(),
        )
    };

    let resolved = authorize(&state, auth_user.as_ref(), &access, &params).await?;
    // A listed route's handler computes the whole list; the host pages it.
    let mut query = query;
    let list = list
        .map(|list| ListRequest::take(&mut query).map(|request| (list, request)))
        .transpose()?;
    let mut params = params;
    let mut normalized_path = normalized_path;
    canonical_ids(&access, &resolved, &mut params, &mut normalized_path);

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

    info!("Forwarding request to plugin handler: {}", handler_name);

    let call = |request: PluginHttpRequest| {
        let (state, plugin_id, handler_name) = (&state, &plugin_id, &handler_name);
        async move {
            let request = serde_json::to_vec(&request).map_err(|e| {
                AppError::Internal(format!("Failed to serialize plugin request: {e}"))
            })?;
            let response = state
                .plugins
                .call_raw(plugin_id, handler_name, request, crate::route_call())
                .await?;
            serde_json::from_slice::<PluginHttpResponse>(&response).map_err(|e| {
                AppError::Internal(format!(
                    "plugin '{plugin_id}' handler '{handler_name}' answered a malformed response: {e}"
                ))
            })
        }
    };

    if let Some(shared) = shared {
        let shared_request = shared_reads::shared_request(&request, &shared.query);
        let answer = state
            .shared_reads
            .get_or_compute(
                &plugin_id,
                &handler_name,
                &shared_request,
                Duration::from_millis(shared.max_age_ms),
                state.plugin_config_cache.generation(),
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
                            });
                    }
                    let (status, body) = plugin_body(&plugin_id, &handler_name, response)?;
                    // Compressing and hashing a large board is CPU work.
                    tokio::task::spawn_blocking(move || Answer::shared(status.as_u16(), body))
                        .await
                        .map_err(|e| {
                            AppError::Internal(format!("Failed to encode a shared answer: {e}"))
                        })
                },
            )
            .await
            .map_err(|unserved| match unserved {
                Unserved::Failed(e) => e,
                Unserved::LeaderFailed | Unserved::Waited => AppError::PluginUnavailable,
            })?;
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
            return shared_response(status, bytes, encoded, &etag, header(IF_NONE_MATCH));
        }
    }

    let response = call(request).await?;
    if crate::writes(&method) && StatusCode::from_u16(response.status).is_ok_and(|s| s.is_success())
    {
        // What the plugin's shared reads show may have changed.
        state.shared_reads.forget_plugin(&plugin_id);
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

/// A shared read's answer: `bytes` (the body, or its gzip encoding when
/// `gzipped`) with the entity tag of that encoding, or a bodiless 304 when
/// the client already holds it (`if_none_match` names the tag). Every client
/// revalidates before it reuses the answer (`no-cache`), and no cache
/// between the server and the client keeps it (`private`): it was computed
/// for the caller's class of viewers. An encoded answer carries its
/// `Content-Encoding`, so the compression layer sends it as it is.
fn shared_response(
    status: u16,
    bytes: std::sync::Arc<[u8]>,
    gzipped: bool,
    etag: &str,
    if_none_match: Option<&str>,
) -> Result<Response<Body>, AppError> {
    let fresh = shared_reads::matches(if_none_match, etag);
    let builder = Response::builder()
        .header(ETAG, etag)
        .header(CACHE_CONTROL, "private, no-cache")
        .header(VARY, "Accept-Encoding");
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
