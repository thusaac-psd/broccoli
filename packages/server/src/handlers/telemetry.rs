use axum::{extract::State, http::StatusCode, response::IntoResponse};
use serde::Deserialize;
use tracing::instrument;
use utoipa::ToSchema;

use crate::error::{AppError, ErrorBody};
use crate::extractors::json::AppJson;
use crate::state::AppState;

const TELEMETRY_BODY_LIMIT_BYTES: usize = 16 * 1024;

const MAX_VITALS_PER_REQUEST: usize = 50;

#[derive(Debug, Deserialize, ToSchema)]
pub struct ClientError {
    #[schema(example = "TypeError: Cannot read properties of undefined")]
    pub message: String,
    #[serde(default)]
    #[schema(example = "at fn (https://app.example.com/assets/main.js:1:42)")]
    pub stack: Option<String>,
    #[serde(default)]
    #[schema(example = "https://app.example.com/problems/1")]
    pub url: Option<String>,
    #[serde(default)]
    #[schema(example = "req-7f3c9a")]
    pub request_id: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct WebVital {
    #[schema(example = "LCP")]
    pub name: String,
    #[schema(example = 1234.5)]
    pub value: f64,
    #[serde(default)]
    #[schema(example = "https://app.example.com/problems/1")]
    pub url: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct WebVitalsPayload {
    pub vitals: Vec<WebVital>,
}

#[utoipa::path(
    post,
    path = "/errors",
    tag = "Telemetry",
    operation_id = "reportError",
    summary = "Report a client-side error",
    description = "Public endpoint for the web frontend to report uncaught client errors. No authentication required. Bodies are capped at 16 KiB; rate limiting is intentionally deferred (see handler docs). Always returns 204 on success.",
    request_body = ClientError,
    responses(
        (status = 204, description = "Error recorded"),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 413, description = "Payload too large (PAYLOAD_TOO_LARGE)", body = ErrorBody),
        (status = 500, description = "Internal error (INTERNAL_ERROR)", body = ErrorBody),
    ),
)]
#[instrument(
    skip(_state, payload),
    fields(
        url = payload.url.as_deref().unwrap_or("unknown"),
        request_id = payload.request_id.as_deref().unwrap_or("none"),
    ),
)]
pub async fn report_error(
    State(_state): State<AppState>,
    AppJson(payload): AppJson<ClientError>,
) -> Result<impl IntoResponse, AppError> {
    tracing::warn!(
        error_message = %payload.message,
        stack = payload.stack.as_deref().unwrap_or(""),
        "Client error reported"
    );
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/vitals",
    tag = "Telemetry",
    operation_id = "reportVitals",
    summary = "Report web-vitals measurements",
    description = "Public endpoint for the web frontend to report web-vitals (LCP, CLS, INP, etc.). No authentication required. Bodies are capped at 16 KiB and at most 50 vitals are processed per request; rate limiting is intentionally deferred (see handler docs). Always returns 204 on success.",
    request_body = WebVitalsPayload,
    responses(
        (status = 204, description = "Vitals recorded"),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 413, description = "Payload too large (PAYLOAD_TOO_LARGE)", body = ErrorBody),
        (status = 500, description = "Internal error (INTERNAL_ERROR)", body = ErrorBody),
    ),
)]
#[instrument(skip(_state, payload), fields(vital_count = payload.vitals.len()))]
pub async fn report_vitals(
    State(_state): State<AppState>,
    AppJson(payload): AppJson<WebVitalsPayload>,
) -> Result<impl IntoResponse, AppError> {
    for vital in payload.vitals.iter().take(MAX_VITALS_PER_REQUEST) {
        tracing::info!(
            name = %vital.name,
            value = vital.value,
            url = vital.url.as_deref().unwrap_or("unknown"),
            "Web vital"
        );
    }
    Ok(StatusCode::NO_CONTENT)
}

pub fn telemetry_body_limit() -> usize {
    TELEMETRY_BODY_LIMIT_BYTES
}

/// Characters kept of a client issue's summary, page, request and app
/// version, and of a crash's stack; events kept of what a report attaches.
const ISSUE_SUMMARY_CHARS: usize = 500;
const ISSUE_FIELD_CHARS: usize = 512;
const ISSUE_STACK_CHARS: usize = 4000;
const ISSUE_RECENT_EVENTS: usize = 20;

fn clip(s: &str, chars: usize) -> String {
    s.trim().chars().take(chars).collect()
}

fn clip_opt(s: Option<String>, chars: usize) -> Option<String> {
    s.map(|s| clip(&s, chars)).filter(|s| !s.is_empty())
}

/// What makes two reports of `kind` the same issue, so repeats fold into
/// one entry: the failing request and its status class, the crash's
/// message, the app version; every report is its own.
fn fingerprint(
    kind: crate::services::client_issues::ClientIssueKind,
    summary: &str,
    detail: &crate::models::system::ClientIssueDetail,
) -> String {
    use crate::services::client_issues::ClientIssueKind as K;
    match kind {
        K::Crash => clip(summary, 200),
        K::RequestFailed => format!(
            "{} {}",
            detail.request.as_deref().unwrap_or(""),
            detail
                .status
                .map_or("none".to_string(), |s| format!("{}xx", s / 100)),
        ),
        K::ConnectionLost => "offline".to_string(),
        K::Outdated => detail.app_version.clone().unwrap_or_default(),
        K::Report => "report".to_string(),
    }
}

#[utoipa::path(
    post,
    path = "/issues",
    tag = "Telemetry",
    operation_id = "reportClientIssue",
    summary = "Report what the browser ran into, or a user's technical problem",
    description = "The web app reports a page crash, a request the server failed or never answered, a lost connection (once it is back) or an outdated copy of the app, and a technical problem the user describes themselves (`report`), for the operations view. Repeats fold into one entry, and a user's browser opens at most 30 entries per 10 minutes; past that, issues are dropped with 204. A user reports their own problems apart from that: every report is kept. A user sends at most 60 issues and 5 reports a minute (429 `RATE_LIMITED` past that). Requires a signed-in user.",
    request_body = crate::models::system::ReportClientIssueRequest,
    responses(
        (status = 204, description = "Recorded, folded or dropped by the quota"),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 429, description = "Too many issues or reports this minute (RATE_LIMITED)", body = ErrorBody),
        (status = 413, description = "Payload too large (PAYLOAD_TOO_LARGE)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, headers, payload), fields(user_id = auth_user.user_id, kind = ?payload.kind))]
pub async fn report_client_issue(
    auth_user: crate::extractors::auth::AuthUser,
    State(state): State<AppState>,
    crate::client_ip::ClientIp(client_ip): crate::client_ip::ClientIp,
    headers: axum::http::HeaderMap,
    AppJson(payload): AppJson<crate::models::system::ReportClientIssueRequest>,
) -> Result<impl IntoResponse, AppError> {
    let summary = clip(&payload.summary, ISSUE_SUMMARY_CHARS);
    if summary.is_empty() {
        return Err(AppError::Validation("summary must not be empty".into()));
    }
    crate::utils::rate_limit::admit_client_issue(
        &state.mq,
        auth_user.user_id,
        payload.kind == crate::services::client_issues::ClientIssueKind::Report,
    )
    .await?;
    let raw = payload.detail;
    let detail = crate::models::system::ClientIssueDetail {
        page: clip_opt(raw.page, ISSUE_FIELD_CHARS),
        app_version: clip_opt(raw.app_version, ISSUE_FIELD_CHARS),
        request: clip_opt(raw.request, ISSUE_FIELD_CHARS),
        status: raw.status,
        offline_secs: raw.offline_secs,
        stack: clip_opt(raw.stack, ISSUE_STACK_CHARS),
        user_agent: headers
            .get(axum::http::header::USER_AGENT)
            .and_then(|v| v.to_str().ok())
            .map(|v| clip(v, ISSUE_FIELD_CHARS)),
        recent: raw
            .recent
            .into_iter()
            .take(ISSUE_RECENT_EVENTS)
            .map(|e| crate::models::system::RecentClientEvent {
                summary: clip(&e.summary, ISSUE_SUMMARY_CHARS),
                ..e
            })
            .collect(),
    };
    let fingerprint = fingerprint(payload.kind, &summary, &detail);
    let detail = serde_json::to_value(&detail).map_err(|e| AppError::Internal(e.to_string()))?;
    let kept = crate::services::client_issues::record(
        &state.db,
        crate::services::client_issues::NewIssue {
            user_id: auth_user.user_id,
            contest_id: payload.contest_id,
            kind: payload.kind,
            fingerprint: &fingerprint,
            summary: &summary,
            detail,
            client_addr: client_ip.map(|ip| ip.to_string()),
        },
    )
    .await?;
    if !kept {
        tracing::debug!("A client issue past the user's quota was dropped");
    }
    Ok(StatusCode::NO_CONTENT)
}
