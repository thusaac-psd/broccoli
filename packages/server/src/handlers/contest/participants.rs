use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use broccoli_server_sdk::permissions as perm;
use sea_orm::*;
use tracing::instrument;

// visibility-bypass-audited: `add_participant`/`remove_participant`/
// `bulk_add_participants`/`set_participant_seat`/`assign_seats` require
// perm::CONTEST_MANAGE, pinned by
// `contestant_cannot_add_participant`, `contestant_cannot_remove_participant`,
// and `contestant_cannot_bulk_add_participants`. `register_for_contest`/
// `unregister_from_contest` are self-service writes on the caller's own
// membership row (window/is_public checked inline), not a third-party read.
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
use crate::entity::{contest_user, user};
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::middleware::idempotency::NoStore;
use crate::models::contest::*;
use crate::state::AppState;
use crate::utils::contest::{ContestPhase, ensure_self_service_contest, find_contest};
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
    };

    match new_cu.insert(&txn).await {
        Ok(model) => {
            txn.commit().await?;
            Ok((
                StatusCode::CREATED,
                Json(ContestParticipantResponse {
                    contest_id: model.contest_id,
                    user_id: model.user_id,
                    username: target_user.username,
                    display_name: target_user.display_name,
                    is_deleted: target_user.deleted_at.is_some(),
                    registered_at: model.registered_at,
                    room: model.room,
                    seat: model.seat,
                }),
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
    description = "Returns all participants in the contest, ordered by registration time. Requires `contest:manage` permission if `show_participants_list` is false. Each participant's `room` and `seat` are shown only to a viewer with `contest:manage`.",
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

    let items = rows
        .into_iter()
        .map(|(cu, usr)| ContestParticipantResponse {
            contest_id: cu.contest_id,
            user_id: cu.user_id,
            username: usr.as_ref().map(|u| u.username.clone()).unwrap_or_default(),
            display_name: usr
                .as_ref()
                .map(|u| u.display_name.clone())
                .unwrap_or_default(),
            is_deleted: usr.as_ref().is_some_and(|u| u.deleted_at.is_some()),
            registered_at: cu.registered_at,
            // Where a contestant sits is for the staff running the venue.
            room: if manager { cu.room } else { None },
            seat: if manager { cu.seat } else { None },
        })
        .collect();

    Ok(Json(items))
}
#[utoipa::path(
    delete,
    path = "/{user_id}",
    tag = "Contest Participants",
    operation_id = "removeParticipant",
    summary = "Remove a participant from a contest",
    description = "Removes a participant from the contest (admin action). Requires `contest:manage` permission.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("user_id" = i32, Path, description = "User ID"),
    ),
    responses(
        (status = 204, description = "Participant removed"),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Participant not found (NOT_FOUND)", body = ErrorBody),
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
        (status = 400, description = "Contest has ended (VALIDATION_ERROR)", body = ErrorBody),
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
        return Err(AppError::Validation("Contest has ended".into()));
    }
    let new_cu = contest_user::ActiveModel {
        contest_id: Set(contest_id),
        user_id: Set(auth_user.user_id),
        registered_at: Set(now),
        room: Set(None),
        seat: Set(None),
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
        (status = 400, description = "Contest has already started (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 404, description = "Not registered or contest not found (NOT_FOUND)", body = ErrorBody),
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
        return Err(AppError::Validation("Contest has already started".into()));
    }

    let cu = contest_user::Entity::find_by_id((contest_id, auth_user.user_id))
        .one(&txn)
        .await?
        .ok_or_else(|| AppError::NotFound("Not registered for this contest".into()))?;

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
    description = "Sets an enrolled participant's room and seat at an onsite contest. A blank or missing field clears it. Requires `contest:manage` permission.",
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
    find_contest(&state.db, contest_id).await?;

    let (cu, usr) = contest_user::Entity::find_by_id((contest_id, user_id))
        .find_also_related(user::Entity)
        .one(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Participant not found".into()))?;
    let mut active: contest_user::ActiveModel = cu.into();
    active.room = Set(room);
    active.seat = Set(seat);
    let cu = active.update(&state.db).await?;

    Ok(Json(ContestParticipantResponse {
        contest_id: cu.contest_id,
        user_id: cu.user_id,
        username: usr.as_ref().map(|u| u.username.clone()).unwrap_or_default(),
        display_name: usr
            .as_ref()
            .map(|u| u.display_name.clone())
            .unwrap_or_default(),
        is_deleted: usr.as_ref().is_some_and(|u| u.deleted_at.is_some()),
        registered_at: cu.registered_at,
        room: cu.room,
        seat: cu.seat,
    }))
}

#[utoipa::path(
    put,
    path = "/seats",
    tag = "Contest Participants",
    operation_id = "assignSeats",
    summary = "Seat a contest's participants from a seat plan",
    description = "Sets the room and seat of each enrolled participant a seat plan names, by username, up to 10,000 per request (a whole roster), in one statement. A blank or missing field clears it; participants the plan does not name keep theirs. Usernames that are not enrolled are reported in `not_enrolled`, in request order, and change nothing. Requires `contest:manage` permission.",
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
                "UPDATE contest_user cu SET room = p.room, seat = p.seat \
                 FROM jsonb_to_recordset($2::jsonb) AS p(key text, room text, seat text) \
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
