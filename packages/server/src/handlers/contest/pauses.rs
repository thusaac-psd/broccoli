use axum::Json;
use axum::extract::State;
use broccoli_server_sdk::permissions as perm;
use chrono::{DateTime, Utc};
use sea_orm::*;
use tracing::instrument;

// visibility-bypass-audited: `pause_contest`, `resume_contest` and
// `list_contest_pauses` require perm::CONTEST_MANAGE at handler entry, pinned
// by `contest_pause::a_contestant_cannot_pause_resume_or_read_the_pauses`
// (tests/integration/contest_pause.rs).
use crate::entity::contest_pause;
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::models::contest::*;
use crate::state::AppState;
use crate::utils::contest::{ContestPhase, clock, contest_phase, find_contest};

use super::find_contest_for_update;

/// The longest reason a pause keeps, in characters.
const MAX_REASON_CHARS: usize = 500;

/// `at`, to the millisecond: the precision the contest row's copy of its
/// pauses keeps (migration m0030), so the row and the table agree exactly.
fn to_ms(at: DateTime<Utc>) -> DateTime<Utc> {
    at - chrono::Duration::nanoseconds(i64::from(at.timestamp_subsec_nanos() % 1_000_000))
}

/// Whether everything `contest`'s type times follows the contest clock, so
/// a pause moves it: true for a contest with no type, and otherwise what the
/// type's plugin declared (`ContestTypeHandlers::follows_contest_clock`). A
/// type that keeps wall-clock deadlines of its own would let a pause decide
/// its outcomes. A type no plugin has registered here (its plugin is down or
/// not loaded) may be one of those, so it is refused too.
pub(crate) async fn follows_contest_clock(
    state: &AppState,
    contest: &crate::entity::contest::Model,
) -> bool {
    let Some(contest_type) = contest.contest_type.as_deref() else {
        return true;
    };
    state
        .registries
        .contest_type_registry
        .read()
        .await
        .get(contest_type)
        .is_some_and(|handlers| handlers.follows_contest_clock)
}

fn pause_response(m: contest_pause::Model) -> ContestPauseResponse {
    ContestPauseResponse {
        id: m.id,
        started_at: m.started_at,
        ended_at: m.ended_at,
        paused_by: m.paused_by,
        resumed_by: m.resumed_by,
        reason: m.reason,
    }
}

#[utoipa::path(
    post,
    path = "/{id}/pause",
    tag = "Contests",
    operation_id = "pauseContest",
    summary = "Pause a running contest",
    description = "Pauses the contest on the platform clock. While it is paused nobody submits or runs code, and its clock stands still: when it resumes, its end, its scoreboard freeze and every elapsed time move later by the time it was paused. A contest whose type's plugin did not declare that it follows the contest clock cannot be paused. Requires `contest:manage`. The pause is kept with who paused it and the reason given.",
    params(("id" = i32, Path, description = "Contest ID")),
    request_body = PauseContestRequest,
    responses(
        (status = 200, description = "Contest paused", body = ContestResponse),
        (status = 400, description = "The reason is too long (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
        (status = 409, description = "The contest is not running (CONTEST_NOT_RUNNING), already paused (CONTEST_ALREADY_PAUSED), or of a type that keeps its own time (CONTEST_CLOCK_UNSUPPORTED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(id))]
pub async fn pause_contest(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
    AppJson(payload): AppJson<PauseContestRequest>,
) -> Result<Json<ContestResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    let reason = payload.reason.trim().to_string();
    if reason.chars().count() > MAX_REASON_CHARS {
        return Err(AppError::Validation(format!(
            "reason must be at most {MAX_REASON_CHARS} characters"
        )));
    }

    // The contest row's lock orders every pause and resume of the contest,
    // so two organizers pausing at once make one pause and one refusal.
    let txn = state.db.begin().await?;
    let contest = find_contest_for_update(&txn, id).await?;
    let now = to_ms(state.clock.now());
    if contest_phase(&contest, now) != ContestPhase::Running {
        return Err(AppError::ContestNotRunning);
    }
    let clock = clock(&contest);
    if clock.open_pause().is_some() {
        return Err(AppError::ContestAlreadyPaused);
    }
    if !follows_contest_clock(&state, &contest).await {
        return Err(AppError::ContestClockUnsupported);
    }
    // Pauses never overlap: one starts no earlier than the last one ended,
    // even when this server's clock reads a moment behind the one that
    // resumed it.
    let last_end = clock
        .pauses
        .iter()
        .filter_map(|p| p.ended_ms)
        .max()
        .and_then(DateTime::<Utc>::from_timestamp_millis);
    let started_at = last_end.map_or(now, |end| std::cmp::Ord::max(end, now));
    contest_pause::ActiveModel {
        contest_id: Set(id),
        started_at: Set(started_at),
        ended_at: Set(None),
        paused_by: Set(Some(auth_user.user_id)),
        resumed_by: Set(None),
        reason: Set(reason.clone()),
        ..Default::default()
    }
    .insert(&txn)
    .await?;
    // The trigger rewrote the row's pauses.
    let contest = find_contest_for_update(&txn, id).await?;
    txn.commit().await?;
    tracing::info!(
        contest_id = id,
        user_id = auth_user.user_id,
        %started_at,
        reason = %reason,
        "contest paused"
    );
    Ok(Json(contest_response(&state, contest).await))
}

#[utoipa::path(
    post,
    path = "/{id}/resume",
    tag = "Contests",
    operation_id = "resumeContest",
    summary = "Resume a paused contest",
    description = "Ends the contest's pause on the platform clock. Its end moves later by the time it was paused. Requires `contest:manage`. The pause is kept with who resumed it.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 200, description = "Contest resumed", body = ContestResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
        (status = 409, description = "The contest is not paused (CONTEST_NOT_PAUSED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(id))]
pub async fn resume_contest(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
) -> Result<Json<ContestResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;

    let txn = state.db.begin().await?;
    find_contest_for_update(&txn, id).await?;
    let open = contest_pause::Entity::find()
        .filter(contest_pause::Column::ContestId.eq(id))
        .filter(contest_pause::Column::EndedAt.is_null())
        .one(&txn)
        .await?
        .ok_or(AppError::ContestNotPaused)?;
    let now = to_ms(state.clock.now());
    let ended_at = std::cmp::Ord::max(now, open.started_at);
    let started_at = open.started_at;
    let mut active: contest_pause::ActiveModel = open.into();
    active.ended_at = Set(Some(ended_at));
    active.resumed_by = Set(Some(auth_user.user_id));
    active.update(&txn).await?;
    let contest = find_contest_for_update(&txn, id).await?;
    txn.commit().await?;
    tracing::info!(
        contest_id = id,
        user_id = auth_user.user_id,
        %started_at,
        %ended_at,
        "contest resumed"
    );
    Ok(Json(contest_response(&state, contest).await))
}

#[utoipa::path(
    get,
    path = "/{id}/pauses",
    tag = "Contests",
    operation_id = "listContestPauses",
    summary = "List a contest's pauses",
    description = "Every pause of the contest, oldest first, with who paused and resumed it and why. Requires `contest:manage`.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 200, description = "The contest's pauses", body = Vec<ContestPauseResponse>),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(id))]
pub async fn list_contest_pauses(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
) -> Result<Json<Vec<ContestPauseResponse>>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    find_contest(&state.db, id).await?;
    let rows = contest_pause::Entity::find()
        .filter(contest_pause::Column::ContestId.eq(id))
        .order_by_asc(contest_pause::Column::StartedAt)
        .all(&state.db)
        .await?;
    Ok(Json(rows.into_iter().map(pause_response).collect()))
}
