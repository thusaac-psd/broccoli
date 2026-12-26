use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use broccoli_server_sdk::permissions as perm;
use sea_orm::prelude::Expr;
use sea_orm::sea_query::{Func, LikeExpr};
use sea_orm::*;
use tracing::instrument;

// visibility-bypass-audited: `add_participant`/`remove_participant`/
// `bulk_add_participants`/`set_participant_seat`/`set_participant_members`/
// `set_participant_profile`/
// `assign_seats` require
// perm::CONTEST_MANAGE, pinned by
// `contestant_cannot_add_participant`, `contestant_cannot_remove_participant`,
// and `contestant_cannot_bulk_add_participants`. `register_for_contest`/
// `unregister_from_contest` are self-service writes on the caller's own
// membership row (window/is_public checked inline), not a third-party read.
// `list_roster`, `adjust_participant_time` and `list_time_adjustments`
// require perm::CONTEST_MANAGE at handler entry, pinned by
// `a_contestant_cannot_read_the_roster_or_change_anyones_time`
// (tests/integration/participant_time.rs).
// `list_participants` gates contest reachability through
// `kernel.decide(Action::Read, Resource::Contest(id)).is_denied()` - the
// same `Resource::Contest` gate `get_contest`/`list_contest_problems` use
// (`visibility::host_rules::decide_contest` applies the
// window/is_public/participant rule). There is
// deliberately NO `Resource::Participant` in the kernel: nothing here ever
// masks or denies an INDIVIDUAL participant row - the whole list is
// admitted or rejected as one block, which is exactly what
// `Resource::Contest` already decides. Adding a new resource variant for a
// decision the kernel already makes at contest granularity would be the
// wrong grain, and would obligate every plugin to handle a wire kind with
// no real per-row use here. After the reachability gate, the list still
// separately requires `show_participants_list` or perm::CONTEST_MANAGE -
// that check is orthogonal to reachability (a per-contest participants-list
// visibility toggle, not a "can you reach this contest" question) and stays
// inline, unchanged - pinned by
// `hidden_participant_list_denies_non_manager_participant` and
// `hidden_participant_list_still_readable_by_contest_manager`
// (tests/integration/contest.rs).
use crate::entity::{
    contest::Model as ContestModel, contest_time_adjustment as adj, contest_user, user,
};
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::extractors::query::AppQuery;
use crate::middleware::idempotency::NoStore;
use crate::models::contest::*;
use crate::models::shared::{PageWindow, escape_like};
use crate::state::AppState;
use crate::utils::contest::{
    ContestPhase, ensure_self_service_contest, find_contest, follows_contest_clock,
};
use crate::utils::soft_delete::SoftDeletable;
use crate::visibility::{Action, Resource, Subject, VisibilityKernel};

use super::find_contest_for_update;

#[utoipa::path(
    post,
    path = "/",
    tag = "Contest Participants",
    operation_id = "addParticipant",
    summary = "Add a participant to a contest",
    description = "Adds a user to the contest as a participant (admin action). Requires `contest:manage` permission. Returns 409 if the user is already a participant.",
    params(("id" = i32, Path, description = "Contest ID")),
    request_body = AddParticipantRequest,
    responses(
        (status = 201, description = "Participant added", body = ContestParticipantResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest or user not found (NOT_FOUND)", body = ErrorBody),
        (status = 409, description = "User already a participant (CONFLICT)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(contest_id))]
pub async fn add_participant(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppJson(payload): AppJson<AddParticipantRequest>,
) -> Result<impl IntoResponse, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;

    let txn = state.db.begin().await?;
    find_contest_for_update(&txn, contest_id).await?;

    let target_user = user::Entity::find_active_by_id(payload.user_id)
        .one(&txn)
        .await?
        .ok_or_else(|| AppError::NotFound("User not found".into()))?;

    let now = state.clock.now();
    let new_cu = contest_user::ActiveModel {
        contest_id: Set(contest_id),
        user_id: Set(payload.user_id),
        registered_at: Set(now),
        room: Set(None),
        seat: Set(None),
        ..Default::default()
    };

    match new_cu.insert(&txn).await {
        Ok(model) => {
            txn.commit().await?;
            Ok((
                StatusCode::CREATED,
                Json(participant_response(
                    model,
                    Some(&target_user),
                    None,
                    &Actors::new(),
                )),
            ))
        }
        Err(e) if matches!(e.sql_err(), Some(SqlErr::UniqueConstraintViolation(_))) => {
            Err(AppError::Conflict("Already a participant".into()))
        }
        Err(e) => Err(e.into()),
    }
}
#[utoipa::path(
    get,
    path = "/",
    tag = "Contest Participants",
    operation_id = "listParticipants",
    summary = "List participants of a contest",
    description = "Returns all participants in the contest, ordered by registration time. Requires `contest:manage` permission if `show_participants_list` is false. Each participant's `room`, `seat` and `machine` are shown only to a viewer with `contest:manage`.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 200, description = "List of participants", body = Vec<ContestParticipantResponse>),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden when show_participants_list is false (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(contest_id))]
pub async fn list_participants(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
) -> Result<Json<Vec<ContestParticipantResponse>>, AppError> {
    let contest_model = find_contest(&state.db, contest_id).await?;

    // The kernel OWNS the subject: one kernel per request per subject.
    let kernel = VisibilityKernel::new(&state, Subject::from_auth_user(&auth_user));
    if kernel
        .decide(Action::Read, Resource::Contest(contest_id))
        .await?
        .is_denied()
    {
        return Err(AppError::NotFound("Contest not found".into()));
    }

    let manager = auth_user.has_permission(perm::CONTEST_MANAGE);
    if !contest_model.show_participants_list && !manager {
        return Err(AppError::PermissionDenied);
    }

    let rows = contest_user::Entity::find()
        .filter(contest_user::Column::ContestId.eq(contest_id))
        .find_also_related(user::Entity)
        .order_by_asc(contest_user::Column::RegisteredAt)
        .all(&state.db)
        .await?;

    let actors = if manager {
        actors_of(&state.db, rows.iter().map(|(cu, _)| cu)).await?
    } else {
        Actors::new()
    };
    let items = rows
        .into_iter()
        .map(|(cu, usr)| {
            let full = participant_response(cu, usr.as_ref(), None, &actors);
            ContestParticipantResponse {
                // Where a contestant sits is for the staff running the venue.
                room: full.room.filter(|_| manager),
                seat: full.seat.filter(|_| manager),
                machine: full.machine.filter(|_| manager),
                // Contest types name members on their own boards, by their
                // own rules; this list shows them to organizers only.
                members: if manager { full.members } else { Vec::new() },
                // Likewise the team's profile.
                organization: full.organization.filter(|_| manager),
                short_name: full.short_name.filter(|_| manager),
                pronunciation: full.pronunciation.filter(|_| manager),
                logo_hash: full.logo_hash.filter(|_| manager),
                photo_hash: full.photo_hash.filter(|_| manager),
                // Contest types mark a disqualified contestant on their own
                // boards; the reason is for organizers.
                disqualification: full.disqualification.filter(|_| manager),
                ..full
            }
        })
        .collect();

    Ok(Json(items))
}

/// Refuses to delete a disqualified participant's registration: the row is
/// the disqualification, so a new registration would start without it.
fn keep_disqualified(cu: &contest_user::Model) -> Result<(), AppError> {
    if cu.disqualified_at.is_some() {
        return Err(AppError::ParticipantDisqualified);
    }
    Ok(())
}

#[utoipa::path(
    delete,
    path = "/{user_id}",
    tag = "Contest Participants",
    operation_id = "removeParticipant",
    summary = "Remove a participant from a contest",
    description = "Removes a participant from the contest (admin action). A disqualified participant is refused: their registration holds the disqualification, which removing and adding them again would undo. Requires `contest:manage` permission.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("user_id" = i32, Path, description = "User ID"),
    ),
    responses(
        (status = 204, description = "Participant removed"),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Participant not found (NOT_FOUND)", body = ErrorBody),
        (status = 409, description = "Participant is disqualified (PARTICIPANT_DISQUALIFIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(contest_id, user_id))]
pub async fn remove_participant(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, user_id)): AppPath<(i32, i32)>,
) -> Result<impl IntoResponse, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;

    let txn = state.db.begin().await?;
    find_contest_for_update(&txn, contest_id).await?;
    let cu = contest_user::Entity::find_by_id((contest_id, user_id))
        .one(&txn)
        .await?
        .ok_or_else(|| AppError::NotFound("Participant not found".into()))?;
    keep_disqualified(&cu)?;

    let active: contest_user::ActiveModel = cu.into();
    active.delete(&txn).await?;
    txn.commit().await?;

    Ok(StatusCode::NO_CONTENT)
}
#[utoipa::path(
    post,
    path = "/{id}/register",
    tag = "Contests",
    operation_id = "registerForContest",
    summary = "Self-register for a public contest",
    description = "Registers the authenticated user for an active public contest. Inactive or non-public contests return 404 to prevent enumeration. Blocked after the contest ends. Returns 409 if already registered.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 201, description = "Registered for contest"),
        (status = 400, description = "Contest has ended (CONTEST_ENDED)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
        (status = 409, description = "Already registered (CONFLICT)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(contest_id))]
pub async fn register_for_contest(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
) -> Result<impl IntoResponse, AppError> {
    let now = state.clock.now();
    let txn = state.db.begin().await?;
    let contest_model = find_contest_for_update(&txn, contest_id).await?;
    if ensure_self_service_contest(&contest_model, now)? == ContestPhase::Ended {
        return Err(AppError::ContestEnded);
    }
    let new_cu = contest_user::ActiveModel {
        contest_id: Set(contest_id),
        user_id: Set(auth_user.user_id),
        registered_at: Set(now),
        room: Set(None),
        seat: Set(None),
        ..Default::default()
    };

    match new_cu.insert(&txn).await {
        Ok(_) => {
            txn.commit().await?;
            Ok(StatusCode::CREATED)
        }
        Err(e) if matches!(e.sql_err(), Some(SqlErr::UniqueConstraintViolation(_))) => {
            Err(AppError::Conflict("Already registered".into()))
        }
        Err(e) => Err(e.into()),
    }
}
#[utoipa::path(
    delete,
    path = "/{id}/register",
    tag = "Contests",
    operation_id = "unregisterFromContest",
    summary = "Self-unregister from a contest",
    description = "Removes the authenticated user's registration from an active public contest that has not started yet. Inactive or non-public contests return 404, like self-registration. Blocked once the contest has started, because standings are built from registrations. Returns 404 if the caller is not registered.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 204, description = "Unregistered from contest"),
        (status = 400, description = "Contest has already started (CONTEST_ALREADY_STARTED)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 404, description = "Not registered or contest not found (NOT_FOUND)", body = ErrorBody),
        (status = 409, description = "The caller is disqualified (PARTICIPANT_DISQUALIFIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(contest_id))]
pub async fn unregister_from_contest(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
) -> Result<impl IntoResponse, AppError> {
    let now = state.clock.now();
    let txn = state.db.begin().await?;
    let contest_model = find_contest_for_update(&txn, contest_id).await?;
    // Standings are built from `contest_user`, so leaving a contest that has
    // started would erase the participant's results. `delete_user` keeps
    // registrations in started contests for the same reason.
    if ensure_self_service_contest(&contest_model, now)?.has_started() {
        return Err(AppError::ContestAlreadyStarted);
    }

    let cu = contest_user::Entity::find_by_id((contest_id, auth_user.user_id))
        .one(&txn)
        .await?
        .ok_or_else(|| AppError::NotFound("Not registered for this contest".into()))?;
    keep_disqualified(&cu)?;

    let active: contest_user::ActiveModel = cu.into();
    active.delete(&txn).await?;
    txn.commit().await?;

    Ok(StatusCode::NO_CONTENT)
}
#[utoipa::path(
    post,
    path = "/bulk",
    tag = "Contest Participants",
    operation_id = "bulkAddParticipants",
    summary = "Bulk-add participants to a contest",
    description = "Enrolls multiple users in a contest. Existing users are looked up by username, up to 10,000 per request (a whole roster); up to 1,000 new users can be created with auto-generated or custom passwords. Requires `contest:manage` permission. Partial success model: missing usernames are reported in `not_found`, in request order, and already-enrolled users in `already_enrolled`.",
    params(("id" = i32, Path, description = "Contest ID")),
    request_body = BulkAddParticipantsRequest,
    responses(
        (status = 200, description = "Participants added", body = BulkAddParticipantsResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(contest_id))]
pub async fn bulk_add_participants(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppJson(payload): AppJson<BulkAddParticipantsRequest>,
) -> Result<NoStore<Json<BulkAddParticipantsResponse>>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    validate_bulk_add_participants(&payload)?;

    let hashed_entries = crate::services::user_accounts::prepare_accounts(
        payload
            .create_users
            .iter()
            .map(|e| crate::models::user::CreateUserRequest {
                username: e.username.clone(),
                display_name: e.display_name.clone(),
                password: e.password.clone(),
            })
            .collect(),
    )
    .await?;

    let txn = state.db.begin().await?;
    find_contest_for_update(&txn, contest_id).await?;

    let mut added = Vec::new();
    let mut created_response = Vec::new();
    let mut already_enrolled = Vec::new();
    let mut not_found = Vec::new();

    let mut users_to_enroll: Vec<BulkParticipantAdded> = Vec::new();

    let existing_created_user_map = if hashed_entries.is_empty() {
        std::collections::HashMap::new()
    } else {
        user::Entity::find_active()
            .filter(user::username_is_any(
                hashed_entries.iter().map(|entry| &entry.username),
            ))
            .all(&txn)
            .await?
            .into_iter()
            .map(|user| {
                (
                    user::username_key(&user.username),
                    BulkParticipantAdded::from(user),
                )
            })
            .collect::<std::collections::HashMap<_, _>>()
    };

    for entry in hashed_entries {
        let username = &entry.username;
        if let Some(existing_user) = existing_created_user_map.get(&user::username_key(username)) {
            users_to_enroll.push(existing_user.clone());
            continue;
        }

        match crate::services::user_accounts::insert_account(&txn, &entry).await {
            Ok(user) => {
                created_response.push(BulkParticipantCreated {
                    user_id: user.id,
                    username: username.clone(),
                    display_name: user.display_name.clone(),
                    password: entry.password,
                });
                users_to_enroll.push(user.into());
            }
            Err(AppError::UsernameTaken(_)) => {
                return Err(AppError::Validation(format!(
                    "User '{username}' was created concurrently; retry the bulk participant request"
                )));
            }
            Err(e) => return Err(e),
        }
    }

    if !payload.usernames.is_empty() {
        let trimmed_usernames: Vec<String> = payload
            .usernames
            .iter()
            .map(|u| u.trim().to_string())
            .collect();

        let found_users: Vec<user::Model> = user::Entity::find_active()
            .filter(user::username_is_any(&trimmed_usernames))
            .all(&txn)
            .await?;

        let found_map: std::collections::HashMap<String, BulkParticipantAdded> = found_users
            .into_iter()
            .map(|u| (user::username_key(&u.username), u.into()))
            .collect();

        for name in &trimmed_usernames {
            if let Some(user) = found_map.get(&user::username_key(name)) {
                users_to_enroll.push(user.clone());
            } else {
                not_found.push(name.clone());
            }
        }
    }

    // A user can be referenced more than once (a freshly-created user also
    // named in `usernames`). Dedupe by user id so each user is reported once:
    // the statement below enrols a repeated id once, so a second mention
    // would read as already enrolled.
    let mut seen_enroll_uids = std::collections::HashSet::new();
    users_to_enroll.retain(|user| seen_enroll_uids.insert(user.user_id));

    // Every user is enrolled in one statement, so a roster of thousands is
    // one round trip under the contest lock. A user the statement does not
    // return was enrolled already (before this request, or concurrently).
    let now = state.clock.now();
    let created_user_ids: std::collections::HashSet<i32> =
        created_response.iter().map(|c| c.user_id).collect();
    let user_ids: Vec<i32> = users_to_enroll.iter().map(|user| user.user_id).collect();
    let inserted: std::collections::HashSet<i32> = if user_ids.is_empty() {
        std::collections::HashSet::new()
    } else {
        txn.query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO contest_user (contest_id, user_id, registered_at) \
             SELECT $1, u, $2 FROM unnest($3::int[]) AS u \
             ON CONFLICT (contest_id, user_id) DO NOTHING \
             RETURNING user_id",
            [contest_id.into(), now.into(), user_ids.into()],
        ))
        .await?
        .iter()
        .map(|row| row.try_get::<i32>("", "user_id"))
        .collect::<Result<_, _>>()?
    };

    for user in users_to_enroll {
        if created_user_ids.contains(&user.user_id) {
            continue;
        }
        if inserted.contains(&user.user_id) {
            added.push(user);
        } else {
            already_enrolled.push(user);
        }
    }

    txn.commit().await?;

    tracing::info!(
        contest_id,
        added = added.len(),
        created = created_response.len(),
        already_enrolled = already_enrolled.len(),
        not_found = not_found.len(),
        user_id = auth_user.user_id,
        "Bulk added participants"
    );

    Ok(NoStore(Json(BulkAddParticipantsResponse {
        added,
        created: created_response,
        already_enrolled,
        not_found,
    })))
}

#[utoipa::path(
    put,
    path = "/{user_id}/seat",
    tag = "Contest Participants",
    operation_id = "setParticipantSeat",
    summary = "Set where a participant sits",
    description = "Sets an enrolled participant's room, seat and machine (the hostname of the computer they use) at an onsite contest. A blank or missing field clears it. Requires `contest:manage` permission.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("user_id" = i32, Path, description = "User ID"),
    ),
    request_body = SetParticipantSeatRequest,
    responses(
        (status = 200, description = "Seat set", body = ContestParticipantResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Participant not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(contest_id, user_id))]
pub async fn set_participant_seat(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, user_id)): AppPath<(i32, i32)>,
    AppJson(payload): AppJson<SetParticipantSeatRequest>,
) -> Result<Json<ContestParticipantResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    let room = normalize_seat_field(payload.room.as_deref(), "room")?;
    let seat = normalize_seat_field(payload.seat.as_deref(), "seat")?;
    let machine = normalize_seat_field(payload.machine.as_deref(), "machine")?;
    find_contest(&state.db, contest_id).await?;

    let (cu, usr) = contest_user::Entity::find_by_id((contest_id, user_id))
        .find_also_related(user::Entity)
        .one(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Participant not found".into()))?;
    let mut active: contest_user::ActiveModel = cu.into();
    active.room = Set(room);
    active.seat = Set(seat);
    active.machine = Set(machine);
    let cu = active.update(&state.db).await?;
    let actors = actors_of(&state.db, [&cu]).await?;

    Ok(Json(participant_response(cu, usr.as_ref(), None, &actors)))
}

#[utoipa::path(
    put,
    path = "/{user_id}/members",
    tag = "Contest Participants",
    operation_id = "setParticipantMembers",
    summary = "Set who a participant's account stands for",
    description = "Sets the members of an enrolled participant, a team's members, in order: each name trimmed, blank names dropped, at most 10 of at most 64 characters. An empty list clears them. Contest types may name them on their boards. Requires `contest:manage` permission.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("user_id" = i32, Path, description = "User ID"),
    ),
    request_body = SetParticipantMembersRequest,
    responses(
        (status = 200, description = "Members set", body = ContestParticipantResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Participant not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(contest_id, user_id))]
pub async fn set_participant_members(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, user_id)): AppPath<(i32, i32)>,
    AppJson(payload): AppJson<SetParticipantMembersRequest>,
) -> Result<Json<ContestParticipantResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    let members = normalize_members(&payload.members)?;
    find_contest(&state.db, contest_id).await?;

    let (cu, usr) = contest_user::Entity::find_by_id((contest_id, user_id))
        .find_also_related(user::Entity)
        .one(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Participant not found".into()))?;
    let mut active: contest_user::ActiveModel = cu.into();
    active.members = Set(contest_user::ParticipantMembers(members));
    let cu = active.update(&state.db).await?;
    let actors = actors_of(&state.db, [&cu]).await?;

    Ok(Json(participant_response(cu, usr.as_ref(), None, &actors)))
}

#[utoipa::path(
    put,
    path = "/{user_id}/profile",
    tag = "Contest Participants",
    operation_id = "setParticipantProfile",
    summary = "Set a participant's team profile",
    description = "Sets an enrolled participant's team profile: the school or organisation it comes from (at most 128 characters), its short name for tight board columns and broadcasts (at most 32), and how to say its name (at most 128). Each is trimmed; a blank or missing one clears it. Contest types may show the organization and short name on their boards. Requires `contest:manage` permission.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("user_id" = i32, Path, description = "User ID"),
    ),
    request_body = SetParticipantProfileRequest,
    responses(
        (status = 200, description = "Profile set", body = ContestParticipantResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Participant not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(contest_id, user_id))]
pub async fn set_participant_profile(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, user_id)): AppPath<(i32, i32)>,
    AppJson(payload): AppJson<SetParticipantProfileRequest>,
) -> Result<Json<ContestParticipantResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    let profile = normalize_profile(
        payload.organization.as_deref(),
        payload.short_name.as_deref(),
        payload.pronunciation.as_deref(),
    )?;
    find_contest(&state.db, contest_id).await?;

    let (cu, usr) = contest_user::Entity::find_by_id((contest_id, user_id))
        .find_also_related(user::Entity)
        .one(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Participant not found".into()))?;
    let mut active: contest_user::ActiveModel = cu.into();
    active.organization = Set(profile.organization);
    active.short_name = Set(profile.short_name);
    active.pronunciation = Set(profile.pronunciation);
    let cu = active.update(&state.db).await?;
    let actors = actors_of(&state.db, [&cu]).await?;

    Ok(Json(participant_response(cu, usr.as_ref(), None, &actors)))
}

#[utoipa::path(
    put,
    path = "/seats",
    tag = "Contest Participants",
    operation_id = "assignSeats",
    summary = "Seat a contest's participants from a seat plan",
    description = "Sets the room, seat, machine (the hostname of the computer the contestant uses), members and profile (organization, short name, pronunciation) of each enrolled participant a seat plan names, by username, up to 10,000 per request (a whole roster), in one statement. A blank or missing field clears it; participants the plan does not name keep theirs. Usernames that are not enrolled are reported in `not_enrolled`, in request order, and change nothing. Requires `contest:manage` permission.",
    params(("id" = i32, Path, description = "Contest ID")),
    request_body = AssignSeatsRequest,
    responses(
        (status = 200, description = "Seats assigned", body = AssignSeatsResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(contest_id))]
pub async fn assign_seats(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppJson(payload): AppJson<AssignSeatsRequest>,
) -> Result<Json<AssignSeatsResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    let rows = validate_assign_seats(&payload)?;
    find_contest(&state.db, contest_id).await?;

    let plan = serde_json::Value::Array(
        rows.iter()
            .map(|row| {
                serde_json::json!({
                    "key": user::username_key(&row.username),
                    "room": row.room,
                    "seat": row.seat,
                    "machine": row.machine,
                    "members": row.members,
                    "organization": row.profile.organization,
                    "short_name": row.profile.short_name,
                    "pronunciation": row.profile.pronunciation,
                })
            })
            .collect(),
    );
    // One statement seats the whole plan: each row's username resolves to an
    // active account enrolled in this contest, and what it names is returned.
    let seated: std::collections::HashSet<String> = state
        .db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "UPDATE contest_user cu SET room = p.room, seat = p.seat, machine = p.machine, \
                   members = p.members, \
                   organization = p.organization, short_name = p.short_name, \
                   pronunciation = p.pronunciation \
                 FROM jsonb_to_recordset($2::jsonb) \
                   AS p(key text, room text, seat text, machine text, members jsonb, \
                        organization text, short_name text, pronunciation text) \
                 JOIN \"user\" u ON {} = p.key AND u.deleted_at IS NULL \
                 WHERE cu.contest_id = $1 AND cu.user_id = u.id \
                 RETURNING p.key",
                user::username_key_sql("u.username"),
            ),
            [contest_id.into(), plan.into()],
        ))
        .await?
        .iter()
        .map(|row| row.try_get::<String>("", "key"))
        .collect::<Result<_, _>>()?;

    let not_enrolled: Vec<String> = rows
        .iter()
        .filter(|row| !seated.contains(&user::username_key(&row.username)))
        .map(|row| row.username.clone())
        .collect();

    tracing::info!(
        contest_id,
        updated = seated.len(),
        not_enrolled = not_enrolled.len(),
        user_id = auth_user.user_id,
        "Assigned seats"
    );

    Ok(Json(AssignSeatsResponse {
        updated: seated.len(),
        not_enrolled,
    }))
}

#[utoipa::path(
    get,
    path = "/seating",
    tag = "Contest Participants",
    operation_id = "getContestSeating",
    summary = "Where every participant of a contest sits",
    description = "The whole contest's seating in one read, for a seat plan's preview and a printed seat chart: how many participants each room holds and how many of them have a seat, the seats and the machines two or more participants share (compared trimmed and case-folded), and every participant with their team's name, school, members, room, seat and machine, by room then seat in natural order (`A2` before `A10`). Participants whose account is deleted are left out. Requires `contest:manage`.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 200, description = "The contest's seating", body = ContestSeatingResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(contest_id))]
pub async fn get_contest_seating(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
) -> Result<Json<ContestSeatingResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    find_contest(&state.db, contest_id).await?;

    let rows = contest_user::Entity::find()
        .filter(contest_user::Column::ContestId.eq(contest_id))
        .find_also_related(user::Entity)
        .all(&state.db)
        .await?;
    let entries = rows
        .into_iter()
        .filter_map(|(cu, usr)| {
            let usr = usr.filter(|u| u.deleted_at.is_none())?;
            Some(SeatingEntry {
                user_id: cu.user_id,
                username: usr.username,
                display_name: usr.display_name,
                short_name: cu.short_name,
                organization: cu.organization,
                members: cu.members.0,
                room: cu.room,
                seat: cu.seat,
                machine: cu.machine,
            })
        })
        .collect();
    Ok(Json(seating_of(entries)))
}

/// The participant's response; with `contest`, their own time too (for
/// organizers).
pub(super) fn participant_response(
    cu: contest_user::Model,
    usr: Option<&user::Model>,
    contest: Option<&ContestModel>,
    actors: &Actors,
) -> ContestParticipantResponse {
    let disqualification = disqualification_of(&cu, actors);
    let time = contest.map(|c| {
        let own = cu.time();
        ParticipantTimeSummary {
            start_offset_seconds: cu.start_offset_seconds,
            extra_seconds: cu.extra_seconds,
            paused_seconds: own
                .pauses
                .iter()
                .filter_map(|p| p.ended_ms.map(|end| end - p.started_ms))
                .sum::<i64>()
                / 1000,
            window: contest_window(c, &own),
        }
    });
    ContestParticipantResponse {
        contest_id: cu.contest_id,
        user_id: cu.user_id,
        username: usr.map(|u| u.username.clone()).unwrap_or_default(),
        display_name: usr.map(|u| u.display_name.clone()).unwrap_or_default(),
        is_deleted: usr.is_some_and(|u| u.deleted_at.is_some()),
        registered_at: cu.registered_at,
        time,
        room: cu.room,
        seat: cu.seat,
        machine: cu.machine,
        members: cu.members.0,
        organization: cu.organization,
        short_name: cu.short_name,
        pronunciation: cu.pronunciation,
        logo_hash: cu.logo_hash,
        photo_hash: cu.photo_hash,
        disqualification,
    }
}

/// The usernames of the organizers who disqualified contestants, by user id.
pub(super) type Actors = std::collections::HashMap<i32, String>;

/// The usernames of whoever disqualified any of `rows`: no statement when
/// none of them is disqualified.
pub(super) async fn actors_of<'a, C: ConnectionTrait>(
    db: &C,
    rows: impl IntoIterator<Item = &'a contest_user::Model>,
) -> Result<Actors, AppError> {
    let ids: std::collections::BTreeSet<i32> =
        rows.into_iter().filter_map(|r| r.disqualified_by).collect();
    if ids.is_empty() {
        return Ok(Actors::new());
    }
    Ok(user::Entity::find()
        .filter(user::Column::Id.is_in(ids))
        .all(db)
        .await?
        .into_iter()
        .map(|u| (u.id, u.username))
        .collect())
}

/// `cu`'s standing disqualification, if they are disqualified.
pub(super) fn disqualification_of(
    cu: &contest_user::Model,
    actors: &Actors,
) -> Option<ParticipantDisqualification> {
    cu.disqualified_at.map(|at| ParticipantDisqualification {
        reason: cu.disqualified_reason.clone().unwrap_or_default(),
        disqualified_at: at,
        disqualified_by: cu.disqualified_by.and_then(|id| actors.get(&id).cloned()),
    })
}

#[utoipa::path(
    get,
    path = "/roster",
    tag = "Contest Participants",
    operation_id = "listContestRoster",
    summary = "List a page of a contest's participants",
    description = "A page of the contest's participants with their own time (late start, extra time, their own pauses and window) and seats, for organizers. Searches the username, the display name, the room, the seat, the organization and the members, and `room` keeps one room's participants (empty: those with no room); sorts by `registered_at` (the default), `username`, `start_offset_seconds` or `extra_seconds`. Requires `contest:manage`.",
    params(("id" = i32, Path, description = "Contest ID"), ContestRosterQuery),
    responses(
        (status = 200, description = "A page of participants", body = ContestRosterResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, query), fields(contest_id))]
pub async fn list_roster(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppQuery(query): AppQuery<ContestRosterQuery>,
) -> Result<Json<ContestRosterResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    let contest = find_contest(&state.db, contest_id).await?;
    let window = PageWindow::new(query.page, query.per_page)?;

    let mut select = contest_user::Entity::find()
        .filter(contest_user::Column::ContestId.eq(contest_id))
        .find_also_related(user::Entity);
    if let Some(ref search) = query.search {
        let term = escape_like(search.trim()).to_lowercase();
        if !term.is_empty() {
            let pattern = format!("%{term}%");
            select = select.filter(
                Condition::any()
                    .add(
                        Expr::expr(Func::lower(Expr::col((
                            user::Entity,
                            user::Column::Username,
                        ))))
                        .like(LikeExpr::new(pattern.clone()).escape('\\')),
                    )
                    .add(
                        Expr::expr(Func::lower(Expr::col((
                            user::Entity,
                            user::Column::DisplayName,
                        ))))
                        .like(LikeExpr::new(pattern.clone()).escape('\\')),
                    )
                    .add(
                        Expr::expr(Func::lower(Expr::col((
                            contest_user::Entity,
                            contest_user::Column::Room,
                        ))))
                        .like(LikeExpr::new(pattern.clone()).escape('\\')),
                    )
                    .add(
                        Expr::expr(Func::lower(Expr::col((
                            contest_user::Entity,
                            contest_user::Column::Seat,
                        ))))
                        .like(LikeExpr::new(pattern.clone()).escape('\\')),
                    )
                    // A team is found by its school too.
                    .add(
                        Expr::expr(Func::lower(Expr::col((
                            contest_user::Entity,
                            contest_user::Column::Organization,
                        ))))
                        .like(LikeExpr::new(pattern.clone()).escape('\\')),
                    )
                    // A team is found by any of its members' names.
                    .add(
                        Expr::cust("lower(contest_user.members::text)")
                            .like(LikeExpr::new(pattern).escape('\\')),
                    ),
            );
        }
    }
    let filters = query.filters();
    for condition in filters.sql_conditions("contest_user") {
        select = select.filter(Expr::cust(condition));
    }
    match filters.room() {
        Some(Some(room)) => select = select.filter(contest_user::Column::Room.eq(room)),
        Some(None) => select = select.filter(contest_user::Column::Room.is_null()),
        None => {}
    }
    let order = if query.sort_order.as_deref() == Some("desc") {
        Order::Desc
    } else {
        Order::Asc
    };
    select = match query.sort_by.as_deref().unwrap_or("registered_at") {
        "registered_at" => select.order_by(contest_user::Column::RegisteredAt, order),
        "username" => select.order_by(user::Column::Username, order),
        "start_offset_seconds" => select.order_by(contest_user::Column::StartOffsetSeconds, order),
        "extra_seconds" => select.order_by(contest_user::Column::ExtraSeconds, order),
        _ => {
            return Err(AppError::Validation(
                "sort_by must be one of: registered_at, username, start_offset_seconds, extra_seconds"
                    .into(),
            ));
        }
    };
    let select = select.order_by_asc(contest_user::Column::UserId);

    let total = select.clone().count(&state.db).await?;
    let rows = select
        .offset(Some(window.offset()))
        .limit(Some(window.limit()))
        .all(&state.db)
        .await?;
    let actors = actors_of(&state.db, rows.iter().map(|(cu, _)| cu)).await?;
    Ok(Json(ContestRosterResponse {
        data: rows
            .into_iter()
            .map(|(cu, usr)| participant_response(cu, usr.as_ref(), Some(&contest), &actors))
            .collect(),
        pagination: window.pagination(total),
    }))
}

#[utoipa::path(
    post,
    path = "/time",
    tag = "Contest Participants",
    operation_id = "adjustParticipantTime",
    summary = "Change contestants' own time",
    description = "Changes the own time of one or more participants: extra time at the end (`add_extra_time`, `set_extra_time`), a late start (`set_late_start`), or a pause of theirs alone (`pause`, `resume`). Extra time moves only their end. A late start moves their whole window and every contest time of theirs, so it changes only before they have submitted or run code, and its start must come before the contest's end. A pause stops their clock as a contest pause stops everyone's: they cannot submit or run code, and their end and later contest times move by the time they stood paused. The contest runs until its last participant is done. Nothing but a resume changes once the contest has ended for everyone. Every change is logged with who made it and why, and applies to every participant named or to none; with several named, a pause skips those already paused or outside their own time and a resume those not paused. Requires `contest:manage`.",
    params(("id" = i32, Path, description = "Contest ID")),
    request_body = AdjustParticipantTimeRequest,
    responses(
        (status = 200, description = "The participants as the change left them", body = AdjustParticipantTimeResponse),
        (status = 400, description = "An amount out of range, no participant named, or a reason too long (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found, or a user named is not a participant (NOT_FOUND)", body = ErrorBody),
        (status = 409, description = "A late start for a participant who has submitted or run code (START_OFFSET_AFTER_ACTIVITY); the contest has ended for everyone, or a late start would begin at or after its end (TIME_ADJUSTMENT_AFTER_END); the one participant named is already paused (PARTICIPANT_ALREADY_PAUSED), not paused (PARTICIPANT_NOT_PAUSED) or outside their own time (PARTICIPANT_NOT_RUNNING)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(contest_id))]
pub async fn adjust_participant_time(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppJson(payload): AppJson<AdjustParticipantTimeRequest>,
) -> Result<Json<AdjustParticipantTimeResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;

    // The contest row's lock orders time changes with pauses, edits and
    // each other; the triggers keep the contest's bounds in this
    // transaction. Lock order: the contest row, then the participants' rows
    // (`services::participant_time`, `lock_participant_window` too).
    let txn = state.db.begin().await?;
    let contest = find_contest_for_update(&txn, contest_id).await?;
    // A type that keeps wall-clock deadlines of its own refuses a contestant's
    // own clock as it refuses a contest pause: the host would hold them to
    // times the type's games never move to. Undoing one (a resume, time taken
    // back) stays open, so a contest whose type changed can be brought back.
    if payload.change.times_apart() && !follows_contest_clock(&state, &contest).await {
        return Err(AppError::ContestClockUnsupported);
    }
    let adjusted = crate::services::participant_time::adjust(
        &txn,
        &contest,
        &payload.user_ids,
        payload.change,
        &payload.reason,
        auth_user.user_id,
        state.clock.now(),
    )
    .await?;
    let contest = find_contest_for_update(&txn, contest_id).await?;
    let users: std::collections::HashMap<i32, user::Model> = user::Entity::find()
        .filter(user::Column::Id.is_in(adjusted.rows.iter().map(|r| r.user_id)))
        .all(&txn)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();
    let actors = actors_of(&txn, &adjusted.rows).await?;
    txn.commit().await?;
    if adjusted.changed > 0 {
        // Open pages read the contest again: its close and the contestants'
        // own windows moved.
        state.live.contest_changed(contest_id);
        tracing::info!(
            contest_id,
            by = auth_user.user_id,
            change = ?payload.change,
            changed = adjusted.changed,
            "participant time adjusted"
        );
    }
    Ok(Json(AdjustParticipantTimeResponse {
        changed: adjusted.changed,
        participants: adjusted
            .rows
            .into_iter()
            .map(|cu| {
                let usr = users.get(&cu.user_id);
                participant_response(cu, usr, Some(&contest), &actors)
            })
            .collect(),
    }))
}

#[utoipa::path(
    get,
    path = "/time-log",
    tag = "Contest Participants",
    operation_id = "listTimeAdjustments",
    summary = "List a contest's time adjustments",
    description = "A page of every change to participants' own time (late starts, extra time, their own pauses and resumes), newest first, with who made it and why. `user_id` narrows it to one participant. Requires `contest:manage`.",
    params(("id" = i32, Path, description = "Contest ID"), TimeAdjustmentQuery),
    responses(
        (status = 200, description = "A page of adjustments", body = TimeAdjustmentListResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, query), fields(contest_id))]
pub async fn list_time_adjustments(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppQuery(query): AppQuery<TimeAdjustmentQuery>,
) -> Result<Json<TimeAdjustmentListResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    find_contest(&state.db, contest_id).await?;
    let window = PageWindow::new(query.page, query.per_page)?;
    let mut select = adj::Entity::find().filter(adj::Column::ContestId.eq(contest_id));
    if let Some(user_id) = query.user_id {
        select = select.filter(adj::Column::UserId.eq(user_id));
    }
    let total = select.clone().count(&state.db).await?;
    let rows = select
        .order_by_desc(adj::Column::Id)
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
        let kind = TimeAdjustmentKind::parse(&r.kind).ok_or_else(|| {
            AppError::Internal(format!(
                "time adjustment {} has unknown kind {}",
                r.id, r.kind
            ))
        })?;
        let who = names.get(&r.user_id);
        data.push(TimeAdjustmentResponse {
            id: r.id,
            user_id: r.user_id,
            username: who.map(|u| u.username.clone()).unwrap_or_default(),
            display_name: who.map(|u| u.display_name.clone()).unwrap_or_default(),
            kind,
            before_seconds: r.before_seconds,
            after_seconds: r.after_seconds,
            reason: r.reason,
            actor_username: r
                .actor_id
                .and_then(|id| names.get(&id))
                .map(|u| u.username.clone()),
            created_at: r.created_at,
        });
    }
    Ok(Json(TimeAdjustmentListResponse {
        data,
        pagination: window.pagination(total),
    }))
}
