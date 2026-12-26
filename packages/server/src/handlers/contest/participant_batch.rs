//! Batch changes to a contest's participants, previewed and undone
//! (`services::participant_batch`). Every handler here requires
//! perm::CONTEST_MANAGE at entry, pinned by
//! `a_contestant_cannot_run_or_read_batches` (tests/integration/participant_batch.rs).

use axum::Json;
use axum::extract::State;
use broccoli_server_sdk::permissions as perm;
use sea_orm::TransactionTrait;
use tracing::instrument;

use super::find_contest_for_update;
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::extractors::query::AppQuery;
use crate::middleware::idempotency::NoStore;
use crate::models::contest::{
    ParticipantBatchListResponse, ParticipantBatchQuery, ParticipantBatchRequest,
    ParticipantBatchResponse, UndoParticipantBatchRequest, normalize_batch_action,
};
use crate::models::shared::PageWindow;
use crate::services::participant_batch::{self, Plan};
use crate::state::AppState;
use crate::utils::contest::find_contest;

/// Where a batch's plan comes from.
enum Source {
    /// The change staff asked for.
    Request(Plan),
    /// The reverse of this batch, read from its row.
    Undo(i64),
}

/// Runs the batch `source` names in `contest_id` as `auth_user`: a preview
/// reads without locks and changes nothing; an applied change holds the
/// contest row.
async fn run_plan(
    state: &AppState,
    auth_user: &AuthUser,
    contest_id: i32,
    source: Source,
    dry_run: bool,
) -> Result<ParticipantBatchResponse, AppError> {
    let txn = state.db.begin().await?;
    if dry_run {
        find_contest(&txn, contest_id).await?;
    } else {
        find_contest_for_update(&txn, contest_id).await?;
    }
    let (plan, undo_of) = match source {
        Source::Request(plan) => (plan, None),
        Source::Undo(batch_id) => (
            participant_batch::undo_plan(&txn, contest_id, batch_id).await?,
            Some(batch_id),
        ),
    };
    let response = participant_batch::run(
        &txn,
        contest_id,
        plan,
        auth_user.user_id,
        state.clock.now(),
        dry_run,
    )
    .await?;
    if dry_run {
        txn.rollback().await?;
    } else {
        txn.commit().await?;
        tracing::info!(
            contest_id,
            batch_id = response.batch_id,
            undoes = undo_of,
            changed = response.changes.len(),
            kept = response.kept.len(),
            user_id = auth_user.user_id,
            "participant batch applied"
        );
    }
    Ok(response)
}

#[utoipa::path(
    post,
    path = "/batch",
    tag = "Contest Participants",
    operation_id = "runParticipantBatch",
    summary = "Change many participants at once",
    description = "Enrols, unenrols, seats or moves to a room every user `targets` names: usernames (a pasted list), user ids (picked in the roster) or the roster search, up to 10,000. With `dry_run` it only answers what it would do, changing nothing. Otherwise it makes the change and records it as a batch that can be undone. An unenrolment keeps every participant who has submitted or run code in the contest or whose own time was changed. Clearing both the room and the seat clears the machine too, which stays at the desk for the next team; a move to a room keeps the seat and the machine. Requires `contest:manage`.",
    params(("id" = i32, Path, description = "Contest ID")),
    request_body = ParticipantBatchRequest,
    responses(
        (status = 200, description = "What the change does or did", body = ParticipantBatchResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(contest_id))]
pub async fn run_participant_batch(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppJson(payload): AppJson<ParticipantBatchRequest>,
) -> Result<NoStore<Json<ParticipantBatchResponse>>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    let action = normalize_batch_action(payload.action)?;
    let response = run_plan(
        &state,
        &auth_user,
        contest_id,
        Source::Request(Plan::requested(payload.targets, action)),
        payload.dry_run,
    )
    .await?;
    Ok(NoStore(Json(response)))
}

#[utoipa::path(
    post,
    path = "/batches/{batch_id}/undo",
    tag = "Contest Participants",
    operation_id = "undoParticipantBatch",
    summary = "Undo a batch change to participants",
    description = "Reverses a batch: enrolled participants are removed, removed ones are put back with their registration time and seat, and moved ones go back where they sat, with the machine they had. It is checked like any batch, so with `dry_run` it only answers what it would do, a participant who has since submitted is kept enrolled, and one whose room, seat or machine was changed again since stays there (`moved_since`). A batch is undone once. Requires `contest:manage`.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("batch_id" = i64, Path, description = "Batch ID"),
    ),
    request_body = UndoParticipantBatchRequest,
    responses(
        (status = 200, description = "What the undo does or did", body = ParticipantBatchResponse),
        (status = 400, description = "The batch cannot be undone (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest or batch not found (NOT_FOUND)", body = ErrorBody),
        (status = 409, description = "The batch was already undone (CONFLICT)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(contest_id, batch_id))]
pub async fn undo_participant_batch(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, batch_id)): AppPath<(i32, i64)>,
    AppJson(payload): AppJson<UndoParticipantBatchRequest>,
) -> Result<NoStore<Json<ParticipantBatchResponse>>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    let response = run_plan(
        &state,
        &auth_user,
        contest_id,
        Source::Undo(batch_id),
        payload.dry_run,
    )
    .await?;
    Ok(NoStore(Json(response)))
}

#[utoipa::path(
    get,
    path = "/batches",
    tag = "Contest Participants",
    operation_id = "listParticipantBatches",
    summary = "List a contest's batch changes to participants",
    description = "A page of the batch changes made to the contest's participants, newest first, with who made each, how many it changed and whether it can still be undone. Requires `contest:manage`.",
    params(("id" = i32, Path, description = "Contest ID"), ParticipantBatchQuery),
    responses(
        (status = 200, description = "A page of batches", body = ParticipantBatchListResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, query), fields(contest_id))]
pub async fn list_participant_batches(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppQuery(query): AppQuery<ParticipantBatchQuery>,
) -> Result<Json<ParticipantBatchListResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    find_contest(&state.db, contest_id).await?;
    let window = PageWindow::new(query.page, query.per_page)?;
    let (data, total) =
        participant_batch::list(&state.db, contest_id, window.offset(), window.limit()).await?;
    Ok(Json(ParticipantBatchListResponse {
        data,
        pagination: window.pagination(total),
    }))
}
