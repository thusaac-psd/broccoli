use crate::extractors::query::AppQuery;
use crate::providers::Provided;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use broccoli_server_sdk::permissions as perm;
use common::db::DatabaseTransaction;
use sea_orm::prelude::Expr;
use sea_orm::sea_query::Query as SeaQuery;
use sea_orm::*;
use tracing::instrument;

// visibility-bypass-audited: `create_contest`/`update_contest`/`delete_contest`
// require perm::CONTEST_CREATE/CONTEST_MANAGE/CONTEST_DELETE respectively,
// asserted at handler entry and pinned by tests/integration/contest.rs's
// `contestant_cannot_create_a_contest`, `contestant_cannot_update_contest`,
// and `contestant_cannot_delete_a_contest`. The two single-contest reads,
// `get_contest`/`get_contest_my_info`, gate through
// `kernel.decide(Action::Read, Resource::Contest(id)).is_denied()`
// (`visibility::host_rules::decide_contest` applies the
// window/is_public/participant rule), so a contest-scoped plugin's `Deny` on
// `Resource::Contest` takes effect on these two endpoints exactly as it does
// on `list_contest_problems` and the clarification read paths; pinned by
// `visibility_plugin::contest_level_gates_all_route_through_the_kernel`.
// `find_contest` (via `find_active_by_id`) runs BEFORE the kernel gate, so a
// soft-deleted contest is 404 even for a `contest:manage` admin - pinned by
// `visibility_matrix::soft_delete::contest_soft_deleted_is_not_found_even_for_contest_manage_admin`.
// `list_contests` narrows a viewer without perm::CONTEST_MANAGE to public
// or enrolled contests in SQL and to contests inside their activation window
// with `utils::contest::contest_phase`, the one definition of the window,
// before paging (the admin view pages in SQL), pinned by
// `contestant_sees_only_public_and_enrolled_contests`,
// `contestant_does_not_see_never_activating_contests`,
// `contestant_does_not_see_not_yet_activated_contests`, and
// `contestant_does_not_see_deactivated_contests` - then also runs every
// page (bounded to `per_page`, max 100) through
// `kernel.decide_batch(Action::Read, ..)` and drops any row the kernel
// denies, so the same future contest-scoped plugin narrowing applies here
// too. The kernel pass can only shrink a page the window filter selected,
// never add a row back. No bundled plugin registers for `Resource::Contest`, so with the
// bundled plugins these kernel gates answer exactly as the host rule does -
// the same as every other `Resource::Contest` gate in this codebase (see
// `handlers/clarification.rs`). `list_participants`
// (handlers/contest/participants.rs) and `list_contest_submissions`'s top
// gate (handlers/submission/mod.rs) are documented separately at their own
// call sites.
use crate::entity::{contest, contest_user};
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::models::contest::*;
use crate::models::problem::validate_key;
use crate::models::shared::PageWindow;
use crate::services::config_issues::ConfigChecker;
use crate::services::plugin_config::{ConfigChange, Reads, delete_configs_of_contest};
use crate::state::AppState;
use crate::utils::contest::{find_contest, publishes_results};
use crate::utils::soft_delete::SoftDeletable;
use crate::visibility::{Action, Resource, Subject, VisibilityKernel};

mod activity;
mod attachments;
mod attendance;
mod broadcast_assets;
mod broadcast_keys;
mod broadcast_sources;
mod copy;
mod disqualification;
mod feeds;
mod participant_batch;
mod participants;
mod pauses;
mod problems;
mod report;
mod samples;
mod team_images;

pub use activity::*;
pub use attachments::*;
pub use attendance::*;
pub use broadcast_assets::*;
pub use broadcast_keys::*;
pub use broadcast_sources::*;
pub use copy::*;
pub use disqualification::*;
pub use feeds::*;
pub use participant_batch::*;
pub use participants::*;
pub use pauses::*;
pub use problems::*;
pub use report::*;
pub use samples::*;
pub use team_images::*;

#[utoipa::path(
    post,
    path = "/",
    tag = "Contests",
    operation_id = "createContest",
    summary = "Create a new contest",
    description = "Creates a new contest. Requires `contest:create` permission.",
    request_body = CreateContestRequest,
    responses(
        (status = 201, description = "Contest created", body = ContestResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(title = %payload.title))]
pub async fn create_contest(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppJson(payload): AppJson<CreateContestRequest>,
) -> Result<impl IntoResponse, AppError> {
    auth_user.require_permission(perm::CONTEST_CREATE)?;
    validate_create_contest(&payload)?;
    validate_key(
        &state,
        Provided::ContestType,
        "contest_type",
        &payload.contest_type,
    )
    .await?;

    let now = state.clock.now();
    let new_contest = contest::ActiveModel {
        title: Set(payload.title.trim().to_string()),
        description: Set(payload.description),
        activate_time: Set(payload.activate_time.unwrap_or(None)),
        start_time: Set(payload.start_time),
        end_time: Set(payload.end_time),
        deactivate_time: Set(payload.deactivate_time.unwrap_or(None)),
        is_public: Set(payload.is_public),
        submissions_visible: Set(payload.submissions_visible.unwrap_or(false)),
        show_compile_output: Set(payload.show_compile_output.unwrap_or(true)),
        show_participants_list: Set(payload.show_participants_list.unwrap_or(true)),
        public_results: Set(payload.public_results.unwrap_or(false)),
        contest_type: Set(Some(payload.contest_type)),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    };

    let model = new_contest.insert(&state.db).await?;

    Ok((
        StatusCode::CREATED,
        Json(contest_response(&state, model).await?),
    ))
}
#[utoipa::path(
    get,
    path = "/",
    tag = "Contests",
    operation_id = "listContests",
    summary = "List contests with pagination and search",
    description = "Returns a paginated list of contests with optional search and sorting. Users with `contest:manage` see all contests; users with `contest:assist` see every active contest; others only see active public contests and those they are enrolled in. Supports sorting by `created_at`, `updated_at`, `activate_time`, `start_time`, `title`, or `phase` (running contests first, then upcoming, then ended; running and upcoming contests soonest start first, ended ones latest start first, whatever `sort_order` says).",
    params(ContestListQuery),
    responses(
        (status = 200, description = "List of contests", body = ContestListResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, query))]
pub async fn list_contests(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppQuery(query): AppQuery<ContestListQuery>,
) -> Result<Json<ContestListResponse>, AppError> {
    let window = PageWindow::new(query.page, query.per_page)?;

    let mut select = contest::Entity::find_active();
    let now = state.clock.now();
    // Everyone but `contest:manage` sees only contests inside their activation
    // window, which only `contest_phase` decides: those rows are filtered and
    // paged here, after the query. A deployment holds tens of contests, so
    // reading all of a viewer's candidates costs one small query.
    let manager = auth_user.has_permission(perm::CONTEST_MANAGE);
    // `contest:assist` sees every contest in its window, public or not, so
    // the people working a venue find it here (visibility rule 11).
    let assistant = auth_user.has_permission(perm::CONTEST_ASSIST);
    if !manager && !assistant {
        select = select.filter(
            Condition::any()
                .add(contest::Column::IsPublic.eq(true))
                .add(
                    contest::Column::Id.in_subquery(
                        SeaQuery::select()
                            .column(contest_user::Column::ContestId)
                            .from(contest_user::Entity)
                            .and_where(contest_user::Column::UserId.eq(auth_user.user_id))
                            .to_owned(),
                    ),
                ),
        );
    }

    if let Some(ref search) = query.search {
        select = select.filter(crate::utils::query::title_or_id(
            search,
            contest::Column::Title,
            contest::Column::Id,
        ));
    }
    if let Some(ref phase) = query.phase {
        let phase = phase_named(phase)?;
        select = select.filter(Expr::cust(format!(
            "{} = '{}'",
            crate::utils::contest::phase_sql("contest", "NOW()"),
            crate::utils::contest::phase_sql_label(phase),
        )));
    }
    if let Some(ref contest_type) = query.contest_type {
        select = select.filter(contest::Column::ContestType.eq(contest_type.as_str()));
    }

    let sort_by = query.sort_by.as_deref().unwrap_or("created_at");
    let sort_order = if query.sort_order.as_deref() == Some("asc") {
        Order::Asc
    } else {
        Order::Desc
    };
    // `phase` lists the running contests first, then the upcoming ones,
    // then the ended ones (then any other phase a manager sees): running and
    // upcoming soonest start first, the rest latest start first, so a
    // contestant's home list leads with what they can enter now and next.
    // `sort_order` does not apply: one direction for every group would list
    // next year's practice before tomorrow's round.
    let by_phase = sort_by == "phase";
    let sort_column = match sort_by {
        "created_at" => contest::Column::CreatedAt,
        "updated_at" => contest::Column::UpdatedAt,
        "activate_time" => contest::Column::ActivateTime,
        "start_time" | "phase" => contest::Column::StartTime,
        "title" => contest::Column::Title,
        _ => {
            return Err(AppError::Validation(
                "sort_by must be one of: created_at, updated_at, activate_time, start_time, title, phase"
                    .into(),
            ));
        }
    };

    if by_phase {
        let rank = crate::utils::contest::phase_rank_sql("contest", "NOW()");
        // The start time again, but only for running and upcoming contests
        // (ranks 0 and 1), soonest first; the shared start time key below
        // then orders the other groups latest first.
        select = select
            .order_by(Expr::cust(rank.clone()), Order::Asc)
            .order_by(
                Expr::cust(format!(
                    "(CASE WHEN {rank} <= 1 THEN contest.start_time END)"
                )),
                Order::Asc,
            );
    }
    let sort_order = if by_phase { Order::Desc } else { sort_order };
    // The id breaks ties, so contests that share a start time keep one order
    // from page to page instead of one Postgres may shuffle between queries.
    select = select
        .order_by_with_nulls(
            sort_column,
            sort_order.clone(),
            sea_query::NullOrdering::Last,
        )
        .order_by(contest::Column::Id, sort_order);

    let (data, total) = if manager {
        let total = select.clone().count(&state.db).await?;
        let page = select
            .offset(Some(window.offset()))
            .limit(Some(window.limit()))
            .into_partial_model::<ContestListRow>()
            .all(&state.db)
            .await?;
        (page, total)
    } else {
        let active: Vec<ContestListRow> = select
            .into_partial_model::<ContestListRow>()
            .all(&state.db)
            .await?
            .into_iter()
            .filter(|row| row.phase(now).is_active())
            .collect();
        let total = active.len() as u64;
        let page = active
            .into_iter()
            .skip(usize::try_from(window.offset()).unwrap_or(usize::MAX))
            .take(usize::try_from(window.limit()).unwrap_or(usize::MAX))
            .collect();
        (page, total)
    };

    // Kernel narrowing pass over this page only (bounded by `per_page`,
    // clamped above to at most 100) - see the module-level comment for why
    // it can only shrink the page. The kernel OWNS the subject: one kernel
    // per request per subject.
    let kernel = VisibilityKernel::new(&state, Subject::from_auth_user(&auth_user));
    let resources: Vec<Resource> = data.iter().map(|c| Resource::Contest(c.id)).collect();
    let decisions = kernel.decide_batch(Action::Read, &resources).await?;
    // The viewer's own time in each contest of the page they take part in,
    // one query for the page, so a contestant timed apart from the contest
    // sees their own window.
    let times: std::collections::HashMap<i32, broccoli_server_sdk::types::ParticipantTime> =
        contest_user::Entity::find()
            .filter(contest_user::Column::UserId.eq(auth_user.user_id))
            .filter(contest_user::Column::ContestId.is_in(data.iter().map(|c| c.id)))
            .all(&state.db)
            .await?
            .into_iter()
            .map(|cu| (cu.contest_id, cu.time()))
            .collect();
    let mut items = Vec::with_capacity(data.len());
    for (row, decision) in data.into_iter().zip(decisions) {
        if decision.is_denied() {
            continue;
        }
        let outage = match &row.contest_type {
            Some(contest_type) => {
                crate::plugin_lifecycle::contest_type_outage(&state, contest_type).await
            }
            None => None,
        };
        let time = times.get(&row.id);
        items.push(row.into_item(now, outage, time));
    }
    let data: Vec<ContestListItem> = items;

    Ok(Json(ContestListResponse {
        data,
        pagination: window.pagination(total),
    }))
}
#[utoipa::path(
    get,
    path = "/{id}",
    tag = "Contests",
    operation_id = "getContest",
    summary = "Get a contest by ID",
    description = "Returns the full details of a contest. Users with `contest:manage` can view any contest; users with `contest:assist` can view any active contest; others can view active public contests or those they are enrolled in. Returns 404 (not 403) for inaccessible contests to prevent enumeration.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 200, description = "Contest details", body = ContestResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(id))]
pub async fn get_contest(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
) -> Result<Json<ContestResponse>, AppError> {
    let model = find_contest(&state.db, id).await?;

    // The kernel OWNS the subject: one kernel per request per subject.
    let kernel = VisibilityKernel::new(&state, Subject::from_auth_user(&auth_user));
    if kernel
        .decide(Action::Read, Resource::Contest(id))
        .await?
        .is_denied()
    {
        return Err(AppError::NotFound("Contest not found".into()));
    }

    Ok(Json(contest_response(&state, model).await?))
}
#[utoipa::path(
    get,
    path = "/{id}/spectate",
    tag = "Contests",
    operation_id = "spectateContest",
    summary = "Read a contest that publishes its results, without signing in",
    description = "Returns the contest as `getContest` does, with an empty `description`, to anyone, signed in or not, while the contest is active and `public_results` is on: what a page of its results (its plugin routes declared with `access = \"spectator\"`) needs to show them. With a broadcast key for the contest (the `X-Broadcast-Key` header, see `createBroadcastKey`) it answers whatever the contest publishes. Any other contest answers 404, whether or not it exists.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("X-Broadcast-Key" = Option<String>, Header, description = "A broadcast key for this contest"),
    ),
    responses(
        (status = 200, description = "The contest, without its description", body = ContestResponse),
        (status = 401, description = "The broadcast key is malformed, unknown or revoked (BROADCAST_KEY_INVALID)", body = ErrorBody),
        (status = 404, description = "No such contest publishes its results (NOT_FOUND)", body = ErrorBody),
    ),
)]
#[instrument(skip(state, headers), fields(id))]
pub async fn spectate_contest(
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
    headers: axum::http::HeaderMap,
) -> Result<Json<ContestResponse>, AppError> {
    let now = state.clock.now();
    let pass = crate::services::broadcast_key::authenticate(&state.db, &headers, now).await?;
    let model = find_contest(&state.db, id).await?;
    let broadcast = pass.is_some_and(|pass| pass.contest_id == model.id);
    if !broadcast && !publishes_results(&model, now) {
        return Err(AppError::NotFound("Contest not found".into()));
    }
    // A spectator reads the contest's results, never what it tells its
    // contestants.
    let mut response = contest_response(&state, model).await?;
    response.description = String::new();
    Ok(Json(response))
}

#[utoipa::path(
    get,
    path = "/{id}/me",
    tag = "Contests",
    operation_id = "getContestMyInfo",
    summary = "Get current user's contest context",
    description = "Returns contest-related information for the authenticated user in the specified contest. Uses the same contest visibility rules as getContest.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 200, description = "Current user's contest context", body = ContestUserContextResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(id))]
pub async fn get_contest_my_info(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
) -> Result<Json<ContestUserContextResponse>, AppError> {
    // `find_contest` resolves via `find_active_by_id`, so a soft-deleted
    // contest 404s here first, before the kernel gate below - see the
    // module-level comment.
    let contest = find_contest(&state.db, id).await?;

    // The kernel OWNS the subject: one kernel per request per subject.
    let kernel = VisibilityKernel::new(&state, Subject::from_auth_user(&auth_user));
    if kernel
        .decide(Action::Read, Resource::Contest(id))
        .await?
        .is_denied()
    {
        return Err(AppError::NotFound("Contest not found".into()));
    }

    let registration = contest_user::Entity::find_by_id((id, auth_user.user_id))
        .one(&state.db)
        .await?;
    Ok(Json(ContestUserContextResponse {
        contest_id: id,
        user_id: auth_user.user_id,
        is_registered: registration.is_some(),
        window: registration
            .as_ref()
            .map(|r| contest_window(&contest, &r.time())),
        registered_at: registration.as_ref().map(|m| m.registered_at),
        start_offset_seconds: registration.as_ref().map_or(0, |r| r.start_offset_seconds),
        extra_seconds: registration.as_ref().map_or(0, |r| r.extra_seconds),
    }))
}
#[utoipa::path(
    patch,
    path = "/{id}",
    tag = "Contests",
    operation_id = "updateContest",
    summary = "Update an existing contest",
    description = "Partially updates a contest using PATCH semantics. Requires `contest:manage` permission. An empty payload returns the current resource unchanged. Cross-field validation ensures activate_time <= start_time < end_time <= deactivate_time (if deactivate_time is set) even when fields are updated independently. Returns 404 if the contest does not exist.",
    params(("id" = i32, Path, description = "Contest ID")),
    request_body = UpdateContestRequest,
    responses(
        (status = 200, description = "Contest updated", body = ContestResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
        (status = 409, description = "The contest type cannot change once the contest has a submission (CONTEST_TYPE_LOCKED); the start time cannot change once the contest has started and has a submission, a code run or a pause (CONTEST_START_LOCKED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(id))]
pub async fn update_contest(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
    AppJson(payload): AppJson<UpdateContestRequest>,
) -> Result<Json<ContestResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    validate_update_contest(&payload)?;
    if let Some(ref contest_type) = payload.contest_type {
        validate_key(&state, Provided::ContestType, "contest_type", contest_type).await?;
    }

    if payload == UpdateContestRequest::default() {
        let existing = find_contest(&state.db, id).await?;
        return Ok(Json(contest_response(&state, existing).await?));
    }

    let txn = state.db.begin().await?;
    let existing = find_contest_for_update(&txn, id).await?;
    let type_changes = payload
        .contest_type
        .as_deref()
        .is_some_and(|contest_type| existing.contest_type.as_deref() != Some(contest_type));
    if type_changes && crate::utils::contest::contest_has_submissions(&txn, id).await? {
        return Err(AppError::ContestTypeLocked);
    }

    // Compared in milliseconds: a form that reads the contest and sends its
    // start back unchanged carries it at a browser clock's precision.
    let start_changes = payload.start_time.is_some_and(|start_time| {
        start_time.timestamp_millis() != existing.start_time.timestamp_millis()
    });
    if start_changes
        && crate::utils::contest::start_is_anchored(&txn, &existing, state.clock.now()).await?
    {
        return Err(AppError::ContestStartLocked);
    }

    validate_contest_timeline(
        payload.activate_time.unwrap_or(existing.activate_time),
        payload.start_time.unwrap_or(existing.start_time),
        payload.end_time.unwrap_or(existing.end_time),
        payload.deactivate_time.unwrap_or(existing.deactivate_time),
    )?;

    let mut active: contest::ActiveModel = existing.into();

    if let Some(ref title) = payload.title {
        active.title = Set(title.trim().to_string());
    }
    if let Some(description) = payload.description {
        active.description = Set(description);
    }
    if let Some(activate_time) = payload.activate_time {
        active.activate_time = Set(activate_time);
    }
    if let Some(start_time) = payload.start_time.filter(|_| start_changes) {
        active.start_time = Set(start_time);
    }
    if let Some(end_time) = payload.end_time {
        active.end_time = Set(end_time);
    }
    if let Some(deactivate_time) = payload.deactivate_time {
        active.deactivate_time = Set(deactivate_time);
    }
    if let Some(is_public) = payload.is_public {
        active.is_public = Set(is_public);
    }
    if let Some(submissions_visible) = payload.submissions_visible {
        active.submissions_visible = Set(submissions_visible);
    }
    if let Some(show_compile_output) = payload.show_compile_output {
        active.show_compile_output = Set(show_compile_output);
    }
    if let Some(show_participants_list) = payload.show_participants_list {
        active.show_participants_list = Set(show_participants_list);
    }
    if let Some(public_results) = payload.public_results {
        active.public_results = Set(public_results);
    }
    if let Some(contest_type) = payload.contest_type {
        active.contest_type = Set(Some(contest_type));
    }
    active.updated_at = Set(state.clock.now());

    let model = active.update(&txn).await?;
    // Another plugin's checks reach the contest's problems now.
    let change = match type_changes {
        true => Some(ConfigChange::of_contest(&txn, id).await?),
        false => None,
    };
    txn.commit().await?;
    state.live.contest_changed(id);
    // Its times or type may change what its type's results hold rule says.
    crate::services::results_hold::changed(&state.hold_rules, &state.live, id);
    if let Some(change) = change {
        change
            .recheck(&state.db, &ConfigChecker::of(&state), Reads::Committed)
            .await;
    }

    Ok(Json(contest_response(&state, model).await?))
}
#[utoipa::path(
    delete,
    path = "/{id}",
    tag = "Contests",
    operation_id = "deleteContest",
    summary = "Soft-delete a contest by ID",
    description = "Marks a contest as deleted without removing historical submissions or participant records. Requires `contest:delete` permission.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 204, description = "Contest deleted"),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(id))]
pub async fn delete_contest(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
) -> Result<impl IntoResponse, AppError> {
    auth_user.require_permission(perm::CONTEST_DELETE)?;
    delete_one_contest(&state, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
/// The phase a list filter names ([`crate::utils::contest::phase_sql_label`]).
fn phase_named(name: &str) -> Result<crate::utils::contest::ContestPhase, AppError> {
    use crate::utils::contest::ContestPhase::*;
    [Unactivated, Upcoming, Running, Ended, Deactivated]
        .into_iter()
        .find(|phase| crate::utils::contest::phase_sql_label(*phase) == name)
        .ok_or_else(|| {
            AppError::Validation(
                "phase must be one of: unactivated, upcoming, running, ended, deactivated".into(),
            )
        })
}

#[utoipa::path(
    delete,
    path = "/bulk",
    tag = "Contests",
    operation_id = "bulkDeleteContests",
    summary = "Soft-delete several contests",
    description = "Deletes each named contest as `DELETE /contests/{id}` would, each on its own: a contest that cannot be deleted (no such contest) is listed in `refused` with the code deleting it alone would answer, and the rest are still deleted. Requires `contest:delete` permission. Accepts 1-1000 distinct IDs.",
    request_body = BulkContestsRequest,
    responses(
        (status = 200, description = "What was deleted and what was refused", body = crate::models::bulk::BulkOutcome),
        (status = 400, description = "No IDs, too many, or a duplicate (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload))]
pub async fn bulk_delete_contests(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppJson(payload): AppJson<BulkContestsRequest>,
) -> Result<Json<crate::models::bulk::BulkOutcome>, AppError> {
    auth_user.require_permission(perm::CONTEST_DELETE)?;
    crate::models::shared::validate_bulk_ids(&payload.contest_ids, "contest_ids", 1000)?;
    let outcome =
        crate::models::bulk::each_record(&payload.contest_ids, |id| delete_one_contest(&state, id))
            .await?;
    Ok(Json(outcome))
}

/// Soft-deletes contest `id` with its configs.
async fn delete_one_contest(state: &AppState, id: i32) -> Result<(), AppError> {
    let txn = state.db.begin().await?;
    let contest = find_contest_for_update(&txn, id).await?;

    let mut active: contest::ActiveModel = contest.into();
    active.deleted_at = Set(Some(state.clock.now()));
    active.update(&txn).await?;

    let change = delete_configs_of_contest(&txn, id).await?;

    txn.commit().await?;
    state.live.contest_changed(id);
    change
        .recheck(&state.db, &ConfigChecker::of(state), Reads::Committed)
        .await;
    Ok(())
}

pub(super) async fn find_contest_for_update(
    txn: &DatabaseTransaction,
    id: i32,
) -> Result<contest::Model, AppError> {
    use sea_orm::sea_query::LockType;
    // `FOR NO KEY UPDATE`: serialises edits of the contest, but never blocks
    // the foreign-key check of a submission or code run inserted under it.
    contest::Entity::find_active_by_id(id)
        .lock(LockType::NoKeyUpdate)
        .one(txn)
        .await?
        .ok_or_else(|| AppError::NotFound("Contest not found".into()))
}
