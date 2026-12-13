use axum::Json;
use axum::extract::State;
use broccoli_server_sdk::permissions as perm;
use sea_orm::*;
use tracing::instrument;

// visibility-bypass-audited: `disqualify_participants`,
// `get_participant_disqualification` and `list_disqualifications` require
// perm::CONTEST_MANAGE at handler entry, pinned by
// `a_contestant_cannot_disqualify_or_read_disqualifications`
// (tests/integration/disqualification.rs).
use crate::entity::{contest_disqualification as dq, contest_user, user};
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::extractors::query::AppQuery;
use crate::models::contest::*;
use crate::models::shared::PageWindow;
use crate::state::AppState;
use crate::utils::contest::find_contest;

use super::find_contest_for_update;
use super::participants::{actors_of, disqualification_of};

#[utoipa::path(
    post,
    path = "/disqualification",
    tag = "Contest Participants",
    operation_id = "disqualifyParticipants",
    summary = "Disqualify or reinstate contestants",
    description = "Disqualifies (`disqualified: true`) or reinstates (`disqualified: false`) one or more participants. A disqualified contestant stays enrolled and keeps their submissions; their contest's type takes them off its ranking (the shipped boards show them unranked and marked, and count none of their results). Contestants already in the state asked for are left as they are, so a repeated call changes nothing. Every change is logged with who made it, when and why, and applies to every participant named or to none. Allowed in any phase, after the contest too. Requires `contest:manage`.",
    params(("id" = i32, Path, description = "Contest ID")),
    request_body = DisqualifyParticipantsRequest,
    responses(
        (status = 200, description = "The participants as the change left them", body = DisqualifyParticipantsResponse),
        (status = 400, description = "No participant named, too many, or a reason missing or too long (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found, or a user named is not a participant (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(contest_id))]
pub async fn disqualify_participants(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppJson(payload): AppJson<DisqualifyParticipantsRequest>,
) -> Result<Json<DisqualifyParticipantsResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;

    // The contest row's lock orders this with every other change to its
    // participants' rows. Lock order: the contest row, then the
    // participants' rows.
    let txn = state.db.begin().await?;
    find_contest_for_update(&txn, contest_id).await?;
    let done = crate::services::disqualification::set(
        &txn,
        contest_id,
        &payload.user_ids,
        payload.disqualified,
        &payload.reason,
        auth_user.user_id,
        state.clock.now(),
    )
    .await?;
    let users: std::collections::HashMap<i32, user::Model> = user::Entity::find()
        .filter(user::Column::Id.is_in(done.rows.iter().map(|r| r.user_id)))
        .all(&txn)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();
    let actors = actors_of(&txn, &done.rows).await?;
    txn.commit().await?;
    if done.changed > 0 {
        // Every board this server keeps is computed again on its next read,
        // so the change shows at once here; other servers' copies age out
        // within their routes' `max_age`. Open pages read the contest again.
        state.shared_reads.clear();
        state.live.contest_changed(contest_id);
        tracing::info!(
            contest_id,
            by = auth_user.user_id,
            disqualified = payload.disqualified,
            changed = done.changed,
            "participants disqualified or reinstated"
        );
    }
    Ok(Json(DisqualifyParticipantsResponse {
        changed: done.changed,
        participants: done
            .rows
            .iter()
            .map(|cu| status(cu, users.get(&cu.user_id), &actors))
            .collect(),
    }))
}

#[utoipa::path(
    get,
    path = "/{user_id}/disqualification",
    tag = "Contest Participants",
    operation_id = "getParticipantDisqualification",
    summary = "Read a contestant's disqualification",
    description = "Whether the participant is disqualified now, and why, when and by whom. Their whole history of disqualifications and reinstatements is `/disqualification-log?user_id=`. Requires `contest:manage`.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("user_id" = i32, Path, description = "User ID"),
    ),
    responses(
        (status = 200, description = "The participant's state", body = DisqualificationStatus),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest or participant not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(contest_id, user_id))]
pub async fn get_participant_disqualification(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, user_id)): AppPath<(i32, i32)>,
) -> Result<Json<DisqualificationStatus>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    find_contest(&state.db, contest_id).await?;
    let (cu, usr) = contest_user::Entity::find_by_id((contest_id, user_id))
        .find_also_related(user::Entity)
        .one(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Participant not found".into()))?;
    let actors = actors_of(&state.db, [&cu]).await?;
    Ok(Json(status(&cu, usr.as_ref(), &actors)))
}

#[utoipa::path(
    get,
    path = "/disqualification-log",
    tag = "Contest Participants",
    operation_id = "listDisqualifications",
    summary = "List a contest's disqualifications",
    description = "A page of every disqualification and reinstatement in the contest, newest first, with who made it and why. `user_id` narrows it to one participant. Requires `contest:manage`.",
    params(("id" = i32, Path, description = "Contest ID"), DisqualificationLogQuery),
    responses(
        (status = 200, description = "A page of the log", body = DisqualificationLogResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, query), fields(contest_id))]
pub async fn list_disqualifications(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppQuery(query): AppQuery<DisqualificationLogQuery>,
) -> Result<Json<DisqualificationLogResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    find_contest(&state.db, contest_id).await?;
    let window = PageWindow::new(query.page, query.per_page)?;
    let mut select = dq::Entity::find().filter(dq::Column::ContestId.eq(contest_id));
    if let Some(user_id) = query.user_id {
        select = select.filter(dq::Column::UserId.eq(user_id));
    }
    let total = select.clone().count(&state.db).await?;
    let rows = select
        .order_by_desc(dq::Column::Id)
        .offset(Some(window.offset()))
        .limit(Some(window.limit()))
        .all(&state.db)
        .await?;
    let names: std::collections::HashMap<i32, user::Model> = user::Entity::find()
        .filter(
            user::Column::Id.is_in(
                rows.iter()
                    .flat_map(|r| std::iter::once(r.user_id).chain(r.actor_id))
                    .collect::<std::collections::BTreeSet<i32>>(),
            ),
        )
        .all(&state.db)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();
    let mut data = Vec::with_capacity(rows.len());
    for r in rows {
        let action = DisqualificationAction::parse(&r.action).ok_or_else(|| {
            AppError::Internal(format!(
                "disqualification {} has unknown action {}",
                r.id, r.action
            ))
        })?;
        let who = names.get(&r.user_id);
        data.push(DisqualificationLogEntry {
            id: r.id,
            user_id: r.user_id,
            username: who.map(|u| u.username.clone()).unwrap_or_default(),
            display_name: who.map(|u| u.display_name.clone()).unwrap_or_default(),
            action,
            reason: r.reason,
            actor_username: r
                .actor_id
                .and_then(|id| names.get(&id))
                .map(|u| u.username.clone()),
            created_at: r.created_at,
        });
    }
    Ok(Json(DisqualificationLogResponse {
        data,
        pagination: window.pagination(total),
    }))
}

fn status(
    cu: &contest_user::Model,
    usr: Option<&user::Model>,
    actors: &super::participants::Actors,
) -> DisqualificationStatus {
    DisqualificationStatus {
        user_id: cu.user_id,
        username: usr.map(|u| u.username.clone()).unwrap_or_default(),
        display_name: usr.map(|u| u.display_name.clone()).unwrap_or_default(),
        disqualification: disqualification_of(cu, actors),
    }
}
