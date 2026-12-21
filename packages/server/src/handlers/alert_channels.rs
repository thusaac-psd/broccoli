//! The chat group bots the staff alerts are pushed to
//! (`services::alert_channels`). Their webhooks carry the bot's key, so
//! only system admins manage them and nobody reads a webhook back whole.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::{Extension, Json};
use broccoli_server_sdk::permissions as perm;
use sea_orm::{ActiveModelTrait, EntityTrait, QueryOrder, Set};
use tracing::{info, instrument};

use crate::client_ip::ForwardedHop;
// visibility-bypass-audited: `alert_channel` holds platform settings (chat
// group bots and their webhooks), no contest or user data the visibility
// kernel governs; every handler here requires `system:admin` first and
// returns a webhook only masked.
use crate::entity::alert_channel;
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::models::system::{
    AlertChannelResponse, CreateAlertChannelRequest, UpdateAlertChannelRequest,
};
use crate::services::alert_channels;
use crate::state::AppState;

/// The longest name an alert channel may have, in characters.
pub const NAME_MAX: usize = 100;
const WEBHOOK_MAX: usize = 2048;

fn response(model: alert_channel::Model) -> AlertChannelResponse {
    AlertChannelResponse {
        id: model.id,
        name: model.name,
        webhook: alert_channels::masked(&model.webhook_url),
        system_alerts: model.system_alerts,
        question_alerts: model.question_alerts,
        locale: model.locale,
        created_at: model.created_at,
    }
}

/// The address the admin reached the app at, for the links in a
/// channel's messages: the admin manages channels from the app, so it routes
/// back for the staff reading them.
fn site_url(
    state: &AppState,
    headers: &HeaderMap,
    forwarded: Option<Extension<ForwardedHop>>,
) -> String {
    crate::handlers::auth::resolve_public_origin(
        &state.config.server,
        headers,
        forwarded.map(|Extension(hop)| hop),
    )
}

fn check_name(name: &str) -> Result<String, AppError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > NAME_MAX {
        return Err(AppError::Validation(format!(
            "A channel's name is 1 to {NAME_MAX} characters"
        )));
    }
    Ok(name.to_string())
}

fn check_locale(state: &AppState, locale: &str) -> Result<(), AppError> {
    if state
        .plugins
        .get_i18n_registry()
        .get_locales()
        .iter()
        .any(|l| l == locale)
    {
        Ok(())
    } else {
        Err(AppError::Validation(format!(
            "No language pack serves the locale {locale:?}"
        )))
    }
}

fn check_topics(system: bool, questions: bool) -> Result<(), AppError> {
    if system || questions {
        Ok(())
    } else {
        Err(AppError::Validation(
            "A channel takes the system alerts, the question alerts or both".into(),
        ))
    }
}

async fn find(state: &AppState, id: i32) -> Result<alert_channel::Model, AppError> {
    alert_channel::Entity::find_by_id(id)
        .one(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Alert channel not found".into()))
}

#[utoipa::path(
    get,
    path = "/alert-channels",
    tag = "System",
    operation_id = "listAlertChannels",
    summary = "List the alert channels",
    description = "The chat group bots the staff alerts are pushed to, oldest first, each webhook with its key hidden. Requires `system:admin` permission.",
    responses(
        (status = 200, description = "The channels", body = Vec<AlertChannelResponse>),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user))]
pub async fn list_alert_channels(
    auth_user: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<AlertChannelResponse>>, AppError> {
    auth_user.require_permission(perm::SYSTEM_ADMIN)?;
    let channels = alert_channel::Entity::find()
        .order_by_asc(alert_channel::Column::Id)
        .all(&state.db)
        .await?;
    Ok(Json(channels.into_iter().map(response).collect()))
}

#[utoipa::path(
    post,
    path = "/alert-channels",
    tag = "System",
    operation_id = "createAlertChannel",
    summary = "Add an alert channel",
    description = "Adds a WeCom group bot the staff alerts of the chosen topics are pushed to, in the chosen language. The server pushes from its own network, so it needs a route to the webhook's host. The address the caller reached the app at becomes the base of the links in the channel's messages, unless `server.public_base_url` is set. Requires `system:admin` permission.",
    request_body = CreateAlertChannelRequest,
    responses(
        (status = 201, description = "The channel", body = AlertChannelResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, headers, forwarded, payload), fields(user_id = auth_user.user_id))]
pub async fn create_alert_channel(
    auth_user: AuthUser,
    State(state): State<AppState>,
    headers: HeaderMap,
    forwarded: Option<Extension<ForwardedHop>>,
    AppJson(payload): AppJson<CreateAlertChannelRequest>,
) -> Result<(StatusCode, Json<AlertChannelResponse>), AppError> {
    auth_user.require_permission(perm::SYSTEM_ADMIN)?;
    let name = check_name(&payload.name)?;
    let webhook = payload.webhook_url.trim();
    let is_url = reqwest::Url::parse(webhook)
        .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some());
    if !is_url || webhook.len() > WEBHOOK_MAX {
        return Err(AppError::Validation(
            "The webhook is the group bot's http(s) address".into(),
        ));
    }
    check_topics(payload.system_alerts, payload.question_alerts)?;
    check_locale(&state, &payload.locale)?;
    let model = alert_channel::ActiveModel {
        name: Set(name),
        webhook_url: Set(webhook.to_string()),
        system_alerts: Set(payload.system_alerts),
        question_alerts: Set(payload.question_alerts),
        locale: Set(payload.locale),
        site_url: Set(Some(site_url(&state, &headers, forwarded))),
        created_at: Set(state.clock.now()),
        ..Default::default()
    }
    .insert(&state.db)
    .await?;
    info!(channel = model.id, "Alert channel added");
    Ok((StatusCode::CREATED, Json(response(model))))
}

#[utoipa::path(
    patch,
    path = "/alert-channels/{id}",
    tag = "System",
    operation_id = "updateAlertChannel",
    summary = "Change an alert channel",
    description = "Renames a channel, or changes its topics or language. Its webhook stays: add a new channel for another bot. The address the caller reached the app at becomes the base of the links in the channel's messages, unless `server.public_base_url` is set. Requires `system:admin` permission.",
    params(("id" = i32, Path, description = "Channel id")),
    request_body = UpdateAlertChannelRequest,
    responses(
        (status = 200, description = "The channel", body = AlertChannelResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, headers, forwarded, payload), fields(user_id = auth_user.user_id))]
pub async fn update_alert_channel(
    auth_user: AuthUser,
    State(state): State<AppState>,
    headers: HeaderMap,
    forwarded: Option<Extension<ForwardedHop>>,
    AppPath(id): AppPath<i32>,
    AppJson(payload): AppJson<UpdateAlertChannelRequest>,
) -> Result<Json<AlertChannelResponse>, AppError> {
    auth_user.require_permission(perm::SYSTEM_ADMIN)?;
    let existing = find(&state, id).await?;
    let system = payload.system_alerts.unwrap_or(existing.system_alerts);
    let questions = payload.question_alerts.unwrap_or(existing.question_alerts);
    check_topics(system, questions)?;
    let mut model: alert_channel::ActiveModel = existing.into();
    if let Some(name) = &payload.name {
        model.name = Set(check_name(name)?);
    }
    if let Some(locale) = payload.locale {
        check_locale(&state, &locale)?;
        model.locale = Set(locale);
    }
    model.system_alerts = Set(system);
    model.question_alerts = Set(questions);
    model.site_url = Set(Some(site_url(&state, &headers, forwarded)));
    let model = model.update(&state.db).await?;
    Ok(Json(response(model)))
}

#[utoipa::path(
    delete,
    path = "/alert-channels/{id}",
    tag = "System",
    operation_id = "deleteAlertChannel",
    summary = "Remove an alert channel",
    description = "Stops pushing alerts to the channel. Requires `system:admin` permission.",
    params(("id" = i32, Path, description = "Channel id")),
    responses(
        (status = 204, description = "Removed"),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(user_id = auth_user.user_id))]
pub async fn delete_alert_channel(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
) -> Result<StatusCode, AppError> {
    auth_user.require_permission(perm::SYSTEM_ADMIN)?;
    let result = alert_channel::Entity::delete_by_id(id)
        .exec(&state.db)
        .await?;
    if result.rows_affected == 0 {
        return Err(AppError::NotFound("Alert channel not found".into()));
    }
    info!(channel = id, "Alert channel removed");
    Ok(StatusCode::NO_CONTENT)
}

/// What a test push answered.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct AlertChannelTestResponse {
    /// Whether the bot took the message.
    pub delivered: bool,
    /// Why not, as the network or WeCom said it.
    pub error: Option<String>,
}

#[utoipa::path(
    post,
    path = "/alert-channels/{id}/test",
    tag = "System",
    operation_id = "testAlertChannel",
    summary = "Send a test message to an alert channel",
    description = "Pushes a short message to the channel now, from this server, and says whether the bot took it. The address the caller reached the app at becomes the base of the links in the channel's messages, unless `server.public_base_url` is set. Requires `system:admin` permission.",
    params(("id" = i32, Path, description = "Channel id")),
    responses(
        (status = 200, description = "What the bot answered", body = AlertChannelTestResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, headers, forwarded), fields(user_id = auth_user.user_id))]
pub async fn test_alert_channel(
    auth_user: AuthUser,
    State(state): State<AppState>,
    headers: HeaderMap,
    forwarded: Option<Extension<ForwardedHop>>,
    AppPath(id): AppPath<i32>,
) -> Result<Json<AlertChannelTestResponse>, AppError> {
    auth_user.require_permission(perm::SYSTEM_ADMIN)?;
    let channel = find(&state, id).await?;
    // A channel added before its messages carried links learns its address
    // here, as on any change.
    let site = site_url(&state, &headers, forwarded);
    if channel.site_url.as_deref() != Some(site.as_str()) {
        let mut model: alert_channel::ActiveModel = channel.clone().into();
        model.site_url = Set(Some(site));
        model.update(&state.db).await?;
    }
    let text = state
        .plugins
        .get_i18n_registry()
        .get_translations(&channel.locale)
        .and_then(|m| m.get("ops.channels.testMessage").cloned())
        .unwrap_or_else(|| "ops.channels.testMessage".into());
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| AppError::Internal(e.to_string()))?;
    let outcome = alert_channels::push(&client, &channel.webhook_url, &text).await;
    Ok(Json(AlertChannelTestResponse {
        delivered: outcome.is_ok(),
        error: outcome.err(),
    }))
}
