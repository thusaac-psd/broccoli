//! Broadcast sources: each overlay page reports, with its broadcast key, what
//! it shows and how fresh it is (`report_broadcast_heartbeat`), and organizers
//! read how every source stands (`list_broadcast_sources`), so the director
//! sees which are live before cutting to them.

use std::collections::HashMap;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use chrono::{DateTime, Utc};
use sea_orm::sea_query::OnConflict;
use sea_orm::*;
use tracing::instrument;

// visibility-bypass-audited: `report_broadcast_heartbeat` requires a valid
// broadcast key of the contest in its path (`broadcast_key::authenticate`)
// and writes only that contest's source row; it reads nothing back.
// `report_broadcast_issue` likewise writes only an issue row of the key's
// contest, with the key and address fragments dropped from its text.
// `read_broadcast_health` requires a key of the contest in its path too and
// reads only that contest's sources, without their addresses or key labels.
// `list_broadcast_sources` requires perm::CONTEST_MANAGE (the
// `Authorized<ContestManage>` extractor) and reads only the sources of the
// contest in its path, and `forget_broadcast_source` likewise deletes only a
// source of the contest in its path. `list_watched_broadcast_sources`
// requires perm::CONTEST_MANAGE too and reads the sources of contests not
// yet ended, with each key's label, never a key. Pinned by
// tests/integration/broadcast_source.rs.
use crate::entity::{broadcast_issue, broadcast_key as key_entity, broadcast_source, contest};
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::{Authorized, ContestManage};
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::extractors::query::AppQuery;
use crate::models::broadcast_source::*;
use crate::models::shared::PageWindow;
use crate::services::account_activity::RequestClient;
use crate::services::{broadcast_issue as issues, broadcast_key};
use crate::state::AppState;
use crate::utils::contest::{contest_phase, find_contest};
use crate::utils::soft_delete::SoftDeletable;

/// A source that has not reported for this long shows its last frame.
pub const SILENT_AFTER: chrono::Duration = chrono::Duration::seconds(10);

/// A source whose data is older than this is behind the feed.
pub const BEHIND_AFTER_MS: i32 = 2_000;

/// The most sources one contest keeps: room for an overlay page per OBS
/// source and a capture agent per team of a 200-team final, with a margin.
pub const SOURCES_PER_CONTEST: u64 = 500;

const SOURCE_MAX: usize = 64;
const KIND_MAX: usize = 20;
const SHOWING_MAX: usize = 200;
const RELEASE_MAX: usize = 64;

fn valid_source(source: &str) -> bool {
    (1..=SOURCE_MAX).contains(&source.len())
        && source
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:@-".contains(c))
}

fn valid_kind(kind: &str) -> bool {
    (1..=KIND_MAX).contains(&kind.len())
        && kind
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// How `source` stands at `now`.
pub fn health(source: &broadcast_source::Model, now: DateTime<Utc>) -> BroadcastSourceHealth {
    if now - source.last_seen_at >= SILENT_AFTER {
        BroadcastSourceHealth::Silent
    } else if source.degraded_since.is_some() {
        BroadcastSourceHealth::Degraded
    } else if source.data_age_ms.is_some_and(|age| age > BEHIND_AFTER_MS) {
        BroadcastSourceHealth::Behind
    } else {
        BroadcastSourceHealth::Live
    }
}

#[utoipa::path(
    post,
    path = "/heartbeat",
    tag = "Broadcast",
    operation_id = "reportBroadcastHeartbeat",
    summary = "Report a broadcast source's state",
    description = "An overlay page, or another broadcast source, reports with its broadcast key (`X-Broadcast-Key`) what it shows, the show version it follows and how old its data is. Send it every few seconds: a source silent for 10 seconds is listed `silent` (`listBroadcastSources`). A source that runs but does part of its work only says `degraded`; one that sets `watched` is watched by Operations as an overlay is. Only a key of this contest is taken; a user's token is not.",
    params(("id" = i32, Path, description = "Contest ID")),
    request_body = BroadcastHeartbeatRequest,
    responses(
        (status = 204, description = "Recorded"),
        (status = 400, description = "A field is missing, malformed or too long (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "No key, or an invalid or revoked one (BROADCAST_KEY_INVALID)", body = ErrorBody),
        (status = 404, description = "The key is another contest's (NOT_FOUND)", body = ErrorBody),
        (status = 409, description = "A new source past the contest's 500 (CONFLICT)", body = ErrorBody),
    ),
    params(("X-Broadcast-Key" = String, Header, description = "A broadcast key of the contest")),
)]
#[instrument(skip(state, headers, client, payload), fields(contest_id))]
pub async fn report_broadcast_heartbeat(
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    headers: HeaderMap,
    client: RequestClient,
    AppJson(payload): AppJson<BroadcastHeartbeatRequest>,
) -> Result<StatusCode, AppError> {
    let now = state.clock.now();
    let pass = broadcast_key::authenticate(&state.db, &headers, now)
        .await?
        .ok_or(AppError::BroadcastKeyInvalid)?;
    if pass.contest_id != contest_id {
        return Err(AppError::NotFound("Contest not found".into()));
    }
    if !valid_source(&payload.source) {
        return Err(AppError::Validation(format!(
            "A source is 1 to {SOURCE_MAX} of letters, digits, '.', '_', ':', '@' and '-'"
        )));
    }
    if !valid_kind(&payload.kind) {
        return Err(AppError::Validation(format!(
            "A kind is 1 to {KIND_MAX} of a-z, 0-9, '_' and '-'"
        )));
    }
    if payload.showing.chars().count() > SHOWING_MAX {
        return Err(AppError::Validation(format!(
            "What a source shows is at most {SHOWING_MAX} characters"
        )));
    }
    if payload.release.chars().count() > RELEASE_MAX {
        return Err(AppError::Validation(format!(
            "A release is at most {RELEASE_MAX} characters"
        )));
    }
    let known = broadcast_source::Entity::find()
        .filter(broadcast_source::Column::ContestId.eq(contest_id))
        .filter(broadcast_source::Column::Source.eq(payload.source.as_str()))
        .count(&state.db)
        .await?
        > 0;
    if !known
        && broadcast_source::Entity::find()
            .filter(broadcast_source::Column::ContestId.eq(contest_id))
            .count(&state.db)
            .await?
            >= SOURCES_PER_CONTEST
    {
        return Err(AppError::Conflict(format!(
            "The contest already has {SOURCES_PER_CONTEST} broadcast sources; forget the ones no longer used (forgetBroadcastSource)"
        )));
    }
    let data_age_ms = payload
        .data_age_ms
        .map(|age| age.clamp(0, i64::from(i32::MAX)) as i32);
    let row = broadcast_source::ActiveModel {
        contest_id: Set(contest_id),
        key_id: Set(pass.key_id),
        source: Set(payload.source),
        kind: Set(payload.kind),
        showing: Set(payload.showing),
        show_version: Set(payload.show_version),
        data_age_ms: Set(data_age_ms),
        release: Set(payload.release),
        address: Set(client.addr),
        first_seen_at: Set(now),
        last_seen_at: Set(now),
        last_streamed_at: Set((payload.streaming == Some(true)).then_some(now)),
        watched: Set(payload.watched),
        degraded_since: Set(payload.degraded.then_some(now)),
        ..Default::default()
    };
    broadcast_source::Entity::insert(row)
        .on_conflict(
            OnConflict::columns([
                broadcast_source::Column::ContestId,
                broadcast_source::Column::Source,
            ])
            .update_columns([
                broadcast_source::Column::KeyId,
                broadcast_source::Column::Kind,
                broadcast_source::Column::Showing,
                broadcast_source::Column::ShowVersion,
                broadcast_source::Column::DataAgeMs,
                broadcast_source::Column::Release,
                broadcast_source::Column::Address,
                broadcast_source::Column::LastSeenAt,
                broadcast_source::Column::Watched,
            ])
            // Only a report that it is sending moves when it last streamed.
            .value(
                broadcast_source::Column::LastStreamedAt,
                sea_query::Expr::cust(
                    "COALESCE(excluded.last_streamed_at, broadcast_source.last_streamed_at)",
                ),
            )
            // A source still degraded keeps when it became so.
            .value(
                broadcast_source::Column::DegradedSince,
                sea_query::Expr::cust(
                    "CASE WHEN excluded.degraded_since IS NULL THEN NULL \
                     ELSE COALESCE(broadcast_source.degraded_since, excluded.degraded_since) END",
                ),
            )
            .to_owned(),
        )
        .exec_without_returning(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/issues",
    tag = "Broadcast",
    operation_id = "reportBroadcastIssue",
    summary = "Report what went wrong on a broadcast source's page",
    description = "An overlay page, or another broadcast source, reports with its broadcast key (`X-Broadcast-Key`) a condition on its own page, such as a crash or a feed that stopped answering, for the operations view. Send a condition once when it starts, and again only after it has cleared. A repeat counts on the condition's entry. The server drops the key, anything shaped like one and every address fragment from the text, keeps 300 characters of the summary and 4000 of the detail, and takes at most 30 reports a minute from one key (429 `RATE_LIMITED` past that). Past 2000 conditions in a contest, a new one is dropped with 204. Bodies are capped at 16 KiB.",
    params(("id" = i32, Path, description = "Contest ID")),
    request_body = BroadcastIssueRequest,
    responses(
        (status = 204, description = "Recorded, counted or dropped past the contest's cap"),
        (status = 400, description = "A field is missing, malformed or too long (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "No key, or an invalid or revoked one (BROADCAST_KEY_INVALID)", body = ErrorBody),
        (status = 404, description = "The key is another contest's (NOT_FOUND)", body = ErrorBody),
        (status = 413, description = "Payload too large (PAYLOAD_TOO_LARGE)", body = ErrorBody),
        (status = 429, description = "Too many reports from this key this minute (RATE_LIMITED)", body = ErrorBody),
    ),
    params(("X-Broadcast-Key" = String, Header, description = "A broadcast key of the contest")),
)]
#[instrument(skip(state, headers, payload), fields(contest_id))]
pub async fn report_broadcast_issue(
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    headers: HeaderMap,
    AppJson(payload): AppJson<BroadcastIssueRequest>,
) -> Result<StatusCode, AppError> {
    let now = state.clock.now();
    let pass = broadcast_key::authenticate(&state.db, &headers, now)
        .await?
        .ok_or(AppError::BroadcastKeyInvalid)?;
    if pass.contest_id != contest_id {
        return Err(AppError::NotFound("Contest not found".into()));
    }
    crate::services::window_quota::admit(
        &state.mq,
        &format!("broadcast-issue:key:{}", pass.key_id),
        issues::REPORTS_PER_KEY_PER_MINUTE,
        std::time::Duration::from_secs(60),
    )
    .await?;
    if !valid_source(&payload.source) {
        return Err(AppError::Validation(format!(
            "A source is 1 to {SOURCE_MAX} of letters, digits, '.', '_', ':', '@' and '-'"
        )));
    }
    if !issues::valid_condition(&payload.condition) {
        return Err(AppError::Validation(
            "A condition is 1 to 32 of a-z, 0-9, '_' and '-'".into(),
        ));
    }
    if payload.release.chars().count() > RELEASE_MAX {
        return Err(AppError::Validation(format!(
            "A release is at most {RELEASE_MAX} characters"
        )));
    }
    // The text is the page's own: it never keeps the key it came with.
    let key = headers
        .get(broadcast_key::HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .trim();
    let summary = issues::redact(&payload.summary, key, issues::SUMMARY_CHARS);
    if summary.is_empty() {
        return Err(AppError::Validation("A summary must not be empty".into()));
    }
    let detail = payload
        .detail
        .map(|d| issues::redact(&d, key, issues::DETAIL_CHARS))
        .filter(|d| !d.is_empty());
    let release = issues::redact(&payload.release, key, RELEASE_MAX);

    let known = broadcast_issue::Entity::find()
        .filter(broadcast_issue::Column::ContestId.eq(contest_id))
        .filter(broadcast_issue::Column::Source.eq(payload.source.as_str()))
        .filter(broadcast_issue::Column::Condition.eq(payload.condition.as_str()))
        .count(&state.db)
        .await?
        > 0;
    if !known
        && broadcast_issue::Entity::find()
            .filter(broadcast_issue::Column::ContestId.eq(contest_id))
            .count(&state.db)
            .await?
            >= issues::ISSUES_PER_CONTEST
    {
        tracing::debug!("A broadcast issue past the contest's cap was dropped");
        return Ok(StatusCode::NO_CONTENT);
    }
    let row = broadcast_issue::ActiveModel {
        contest_id: Set(contest_id),
        key_id: Set(pass.key_id),
        source: Set(payload.source),
        condition: Set(payload.condition),
        summary: Set(summary),
        detail: Set(detail),
        release: Set(release),
        count: Set(1),
        first_at: Set(now),
        last_at: Set(now),
        ..Default::default()
    };
    broadcast_issue::Entity::insert(row)
        .on_conflict(
            OnConflict::columns([
                broadcast_issue::Column::ContestId,
                broadcast_issue::Column::Source,
                broadcast_issue::Column::Condition,
            ])
            .update_columns([
                broadcast_issue::Column::KeyId,
                broadcast_issue::Column::Summary,
                broadcast_issue::Column::Detail,
                broadcast_issue::Column::Release,
                broadcast_issue::Column::LastAt,
            ])
            .value(
                broadcast_issue::Column::Count,
                sea_query::Expr::cust("broadcast_issue.count + 1"),
            )
            .to_owned(),
        )
        .exec_without_returning(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/health",
    tag = "Broadcast",
    operation_id = "readBroadcastHealth",
    summary = "Read how a contest's broadcast sources stand, with a broadcast key",
    description = "Every source that has reported for the contest, by name, with its kind, how it stands (`live`, `behind`, `degraded` or `silent`, as `listBroadcastSources` says), its release and when it last reported: what the OBS dock reads to refresh a source that went silent. Read with a broadcast key of the contest (`X-Broadcast-Key`); it carries no address and no key label.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 200, description = "The contest's sources", body = BroadcastHealthResponse),
        (status = 401, description = "No key, or an invalid or revoked one (BROADCAST_KEY_INVALID)", body = ErrorBody),
        (status = 404, description = "The key is another contest's (NOT_FOUND)", body = ErrorBody),
    ),
    params(("X-Broadcast-Key" = String, Header, description = "A broadcast key of the contest")),
)]
#[instrument(skip(state, headers), fields(contest_id))]
pub async fn read_broadcast_health(
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    headers: HeaderMap,
) -> Result<Json<BroadcastHealthResponse>, AppError> {
    let now = state.clock.now();
    let pass = broadcast_key::authenticate(&state.db, &headers, now)
        .await?
        .ok_or(AppError::BroadcastKeyInvalid)?;
    if pass.contest_id != contest_id {
        return Err(AppError::NotFound("Contest not found".into()));
    }
    let sources = broadcast_source::Entity::find()
        .filter(broadcast_source::Column::ContestId.eq(contest_id))
        .order_by_asc(broadcast_source::Column::Source)
        .all(&state.db)
        .await?;
    Ok(Json(BroadcastHealthResponse {
        sources: sources
            .into_iter()
            .map(|source| BroadcastSourceHealthEntry {
                health: health(&source, now),
                source: source.source,
                kind: source.kind,
                release: source.release,
                last_seen_at: source.last_seen_at,
            })
            .collect(),
    }))
}

#[utoipa::path(
    get,
    path = "/sources",
    tag = "Broadcast",
    operation_id = "listBroadcastSources",
    summary = "List a contest's broadcast sources",
    description = "Every source that has reported for the contest (`reportBroadcastHeartbeat`), by name, with how it stands: `live`, `behind` (its data is more than 2 seconds old), `degraded` (it reports doing part of its work only) or `silent` (no report for 10 seconds: it shows its last frame). Requires `contest:manage`.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 200, description = "The contest's sources", body = BroadcastSourceListResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(_auth, state), fields(contest_id))]
pub async fn list_broadcast_sources(
    _auth: Authorized<ContestManage>,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
) -> Result<Json<BroadcastSourceListResponse>, AppError> {
    find_contest(&state.db, contest_id).await?;
    let now = state.clock.now();
    let sources = broadcast_source::Entity::find()
        .filter(broadcast_source::Column::ContestId.eq(contest_id))
        .order_by_asc(broadcast_source::Column::Source)
        .all(&state.db)
        .await?;
    let labels: HashMap<i32, (String, String)> = key_entity::Entity::find()
        .filter(key_entity::Column::ContestId.eq(contest_id))
        .all(&state.db)
        .await?
        .into_iter()
        .map(|k| (k.id, (k.label, k.hint)))
        .collect();
    let mut reported = reported(&state.db, [contest_id]).await?;
    Ok(Json(BroadcastSourceListResponse {
        sources: sources
            .into_iter()
            .map(|s| respond(s, &labels, &mut reported, now))
            .collect(),
    }))
}

/// `source` as the lists show it, with its key's label and hint from
/// `labels`.
fn respond(
    source: broadcast_source::Model,
    labels: &HashMap<i32, (String, String)>,
    reported: &mut Reported,
    now: DateTime<Utc>,
) -> BroadcastSourceResponse {
    let issues = reported
        .remove(&(source.contest_id, source.source.clone()))
        .unwrap_or_default();
    let (key_label, key_hint) = labels.get(&source.key_id).cloned().unwrap_or_default();
    BroadcastSourceResponse {
        health: health(&source, now),
        key_label,
        key_hint,
        source: source.source,
        kind: source.kind,
        showing: source.showing,
        show_version: source.show_version,
        data_age_ms: source.data_age_ms,
        release: source.release,
        address: source.address,
        first_seen_at: source.first_seen_at,
        last_seen_at: source.last_seen_at,
        issues,
    }
}

/// The issues reported in some contests, by contest and source, the latest
/// first.
type Reported = HashMap<(i32, String), Vec<BroadcastIssueResponse>>;

async fn reported(
    db: &impl ConnectionTrait,
    contests: impl IntoIterator<Item = i32>,
) -> Result<Reported, AppError> {
    let rows = broadcast_issue::Entity::find()
        .filter(broadcast_issue::Column::ContestId.is_in(contests))
        .order_by_desc(broadcast_issue::Column::LastAt)
        .order_by_asc(broadcast_issue::Column::Condition)
        .all(db)
        .await?;
    let mut by_source: Reported = HashMap::new();
    for row in rows {
        by_source
            .entry((row.contest_id, row.source))
            .or_default()
            .push(BroadcastIssueResponse {
                condition: row.condition,
                summary: row.summary,
                detail: row.detail,
                release: row.release,
                count: row.count,
                first_at: row.first_at,
                last_at: row.last_at,
            });
    }
    Ok(by_source)
}

/// How much `health` needs someone: the lists sort by it, most first.
fn urgency(health: BroadcastSourceHealth) -> u8 {
    match health {
        BroadcastSourceHealth::Silent => 0,
        BroadcastSourceHealth::Degraded => 1,
        BroadcastSourceHealth::Behind => 2,
        BroadcastSourceHealth::Live => 3,
    }
}

#[utoipa::path(
    get,
    path = "/broadcast-sources",
    tag = "Broadcast",
    operation_id = "listWatchedBroadcastSources",
    summary = "List the broadcast sources of every running contest",
    description = "The sources of every contest not yet ended (`listBroadcastSources` for each), silent first, then degraded, then behind, then live, with a count of each per contest, for the operations view. Requires `contest:manage`.",
    params(WatchedSourcesQuery),
    responses(
        (status = 200, description = "The sources", body = WatchedSourcesResponse),
        (status = 400, description = "A bad page (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(_auth, state, query))]
pub async fn list_watched_broadcast_sources(
    _auth: Authorized<ContestManage>,
    State(state): State<AppState>,
    AppQuery(query): AppQuery<WatchedSourcesQuery>,
) -> Result<Json<WatchedSourcesResponse>, AppError> {
    let window = PageWindow::new(query.page, query.per_page)?;
    let now = state.clock.now();
    let sources = broadcast_source::Entity::find().all(&state.db).await?;
    let ids: std::collections::HashSet<i32> = sources.iter().map(|s| s.contest_id).collect();
    let contests: HashMap<i32, String> = contest::Entity::find_active()
        .filter(contest::Column::Id.is_in(ids))
        .all(&state.db)
        .await?
        .into_iter()
        .filter(|c| !contest_phase(c, now).has_ended())
        .map(|c| (c.id, c.title))
        .collect();
    let labels: HashMap<i32, (String, String)> = key_entity::Entity::find()
        .filter(key_entity::Column::ContestId.is_in(contests.keys().copied()))
        .all(&state.db)
        .await?
        .into_iter()
        .map(|k| (k.id, (k.label, k.hint)))
        .collect();

    let mut reported = reported(&state.db, contests.keys().copied()).await?;
    let mut watched: Vec<WatchedSource> = sources
        .into_iter()
        .filter(|s| contests.contains_key(&s.contest_id))
        .map(|s| WatchedSource {
            contest_id: s.contest_id,
            source: respond(s, &labels, &mut reported, now),
        })
        .collect();
    let mut summaries: HashMap<i32, WatchedContest> = HashMap::new();
    for row in &watched {
        let summary = summaries
            .entry(row.contest_id)
            .or_insert_with(|| WatchedContest {
                id: row.contest_id,
                title: contests[&row.contest_id].clone(),
                silent: 0,
                degraded: 0,
                behind: 0,
                live: 0,
            });
        match row.source.health {
            BroadcastSourceHealth::Silent => summary.silent += 1,
            BroadcastSourceHealth::Degraded => summary.degraded += 1,
            BroadcastSourceHealth::Behind => summary.behind += 1,
            BroadcastSourceHealth::Live => summary.live += 1,
        }
    }
    let mut summaries: Vec<WatchedContest> = summaries.into_values().collect();
    summaries.sort_by(|a, b| {
        (b.silent, b.degraded, b.behind, &a.title, a.id)
            .cmp(&(a.silent, a.degraded, a.behind, &b.title, b.id))
    });

    if let Some(contest_id) = query.contest_id {
        watched.retain(|s| s.contest_id == contest_id);
    }
    watched.sort_by(|a, b| {
        (
            urgency(a.source.health),
            &contests[&a.contest_id],
            a.contest_id,
            &a.source.source,
        )
            .cmp(&(
                urgency(b.source.health),
                &contests[&b.contest_id],
                b.contest_id,
                &b.source.source,
            ))
    });
    let pagination = window.pagination(watched.len() as u64);
    let sources = watched
        .into_iter()
        .skip(usize::try_from(window.offset()).unwrap_or(usize::MAX))
        .take(usize::try_from(window.limit()).unwrap_or(usize::MAX))
        .collect();
    Ok(Json(WatchedSourcesResponse {
        contests: summaries,
        sources,
        pagination,
    }))
}

#[utoipa::path(
    delete,
    path = "/sources/{source}",
    tag = "Broadcast",
    operation_id = "forgetBroadcastSource",
    summary = "Forget a broadcast source",
    description = "Removes a source from the list, such as an overlay no longer used, with the issues it reported. A source that reports again is listed again. Requires `contest:manage`.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("source" = String, Path, description = "The source's name"),
    ),
    responses(
        (status = 204, description = "Forgotten"),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest or source not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(_auth, state), fields(contest_id))]
pub async fn forget_broadcast_source(
    _auth: Authorized<ContestManage>,
    State(state): State<AppState>,
    AppPath((contest_id, source)): AppPath<(i32, String)>,
) -> Result<StatusCode, AppError> {
    find_contest(&state.db, contest_id).await?;
    let removed = broadcast_source::Entity::delete_many()
        .filter(broadcast_source::Column::ContestId.eq(contest_id))
        .filter(broadcast_source::Column::Source.eq(source.as_str()))
        .exec(&state.db)
        .await?
        .rows_affected;
    let cleared = broadcast_issue::Entity::delete_many()
        .filter(broadcast_issue::Column::ContestId.eq(contest_id))
        .filter(broadcast_issue::Column::Source.eq(source))
        .exec(&state.db)
        .await?
        .rows_affected;
    let removed = removed + cleared;
    if removed == 0 {
        return Err(AppError::NotFound("Broadcast source not found".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}
