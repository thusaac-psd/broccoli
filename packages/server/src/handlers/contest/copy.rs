//! A new contest from one that ran: the same settings, problems and plugin
//! settings at another time, with none of its people or their work.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use broccoli_server_sdk::permissions as perm;
use chrono::{DateTime, Utc};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set, TransactionTrait};
use tracing::instrument;

// visibility-bypass-audited: `copy_contest` requires `contest:manage`, which
// reads every contest and its problems.
use crate::entity::{contest, contest_problem, problem};
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::models::contest::*;
use crate::models::shared::validate_title;
use crate::services::config_issues::ConfigChecker;
use crate::services::plugin_config::{Reads, SchemaSource, copy_configs_of_contest};
use crate::state::AppState;
use crate::utils::soft_delete::SoftDeletable;

use super::find_contest_for_update;

#[utoipa::path(
    post,
    path = "/{id}/copy",
    tag = "Contests",
    operation_id = "copyContest",
    summary = "Copy a contest",
    description = "Creates a contest with the settings, problems and plugin settings of another, starting at `start_time`: its end, activation and deactivation move by as much. The copy and its results are private, whatever the contest it comes from, and the copy has no contestants, submissions, questions or attachments. A plugin's secrets are never copied, and the settings of a plugin this server does not serve are left out; the response names both. Requires `contest:create` and `contest:manage`.",
    params(("id" = i32, Path, description = "The contest to copy")),
    request_body = CopyContestRequest,
    responses(
        (status = 201, description = "Contest created", body = CopyContestResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload))]
pub async fn copy_contest(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
    AppJson(payload): AppJson<CopyContestRequest>,
) -> Result<impl IntoResponse, AppError> {
    auth_user.require_permission(perm::CONTEST_CREATE)?;
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    validate_title(&payload.title)?;

    let txn = state.db.begin().await?;
    let from = find_contest_for_update(&txn, id).await?;
    let moved = payload.start_time - from.start_time;
    let shifted = |at: DateTime<Utc>| {
        at.checked_add_signed(moved)
            .ok_or_else(|| AppError::Validation("start_time is out of range".into()))
    };
    let now = state.clock.now();
    let copy = contest::ActiveModel {
        title: Set(payload.title.trim().to_string()),
        description: Set(from.description),
        activate_time: Set(from.activate_time.map(shifted).transpose()?),
        start_time: Set(payload.start_time),
        end_time: Set(shifted(from.end_time)?),
        deactivate_time: Set(from.deactivate_time.map(shifted).transpose()?),
        is_public: Set(false),
        submissions_visible: Set(from.submissions_visible),
        show_compile_output: Set(from.show_compile_output),
        show_participants_list: Set(from.show_participants_list),
        // Its results are for its own contestants until staff publish them.
        public_results: Set(false),
        contest_type: Set(from.contest_type),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&txn)
    .await?;

    let problems: Vec<_> = contest_problem::Entity::find()
        .filter(contest_problem::Column::ContestId.eq(id))
        .inner_join(problem::Entity)
        .filter(problem::Entity::deleted_at().is_null())
        .all(&txn)
        .await?
        .into_iter()
        .map(|row| contest_problem::ActiveModel {
            contest_id: Set(copy.id),
            problem_id: Set(row.problem_id),
            label: Set(row.label),
            position: Set(row.position),
        })
        .collect();
    if !problems.is_empty() {
        contest_problem::Entity::insert_many(problems)
            .exec(&txn)
            .await?;
    }
    let copied = copy_configs_of_contest(&txn, SchemaSource::of(&state), id, copy.id).await?;
    txn.commit().await?;
    // The contest type's checks now reach the problems here too.
    copied
        .change
        .recheck(&state.db, &ConfigChecker::of(&state), Reads::Committed)
        .await;

    Ok((
        StatusCode::CREATED,
        Json(CopyContestResponse {
            contest: contest_response(&state, copy).await?,
            secrets_unset: copied.secrets_unset.into_iter().collect(),
            settings_left_out: copied.left_out.into_iter().collect(),
        }),
    ))
}
