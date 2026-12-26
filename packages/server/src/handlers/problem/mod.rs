use crate::extractors::query::AppQuery;
use crate::providers::Provided;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use broccoli_server_sdk::permissions as perm;
use common::db::DatabaseTransaction;
use sea_orm::*;
use tracing::instrument;

// visibility-bypass-audited: `create_problem`/`update_problem`/`delete_problem`
// require perm::PROBLEM_CREATE/PROBLEM_EDIT/PROBLEM_DELETE, and `list_problems`
// (the admin problem-bank browser, not the contestant-facing problem list)
// requires PROBLEM_CREATE or PROBLEM_EDIT - all asserted at handler entry and
// pinned by tests/integration/problem.rs's permission-denial tests for each
// verb. The viewer-facing reads, `get_problem` and `get_contest_problem`,
// route through `VisibilityKernel` below (`Resource::Problem`);
// `contest`/`contest_problem` here are only used for the row fetch that feeds
// the kernel and for the admin write paths' own bookkeeping.
use crate::entity::{contest, contest_problem, problem, test_case};
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::models::bulk::{BulkOutcome, each_record};
use crate::models::problem::*;
use crate::models::shared::PageWindow;
use crate::models::shared::validate_bulk_ids;
use crate::services::config_issues::ConfigChecker;
use crate::services::plugin_config::{ConfigChange, Reads, delete_configs_of_problem};
use crate::services::problem_changes::problem_changed;
use crate::state::AppState;
use crate::utils::contest::{find_contest, require_contest_started};
use crate::utils::problem::find_problem;
use crate::utils::soft_delete::SoftDeletable;
use crate::utils::test_case_body::test_case_body_size;
use crate::visibility::{Action, ProblemScope, Resource, Subject, VisibilityKernel};

mod test_cases;
pub(crate) mod upload;

pub use test_cases::*;
pub use upload::*;

#[utoipa::path(
    post,
    path = "/",
    tag = "Problems",
    operation_id = "createProblem",
    summary = "Create a new problem",
    description = "Creates a new problem in the system. Requires `problem:create` permission.",
    request_body = CreateProblemRequest,
    responses(
        (status = 201, description = "Problem created", body = ProblemResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(title = %payload.title))]
pub async fn create_problem(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppJson(payload): AppJson<CreateProblemRequest>,
) -> Result<impl IntoResponse, AppError> {
    auth_user.require_permission(perm::PROBLEM_CREATE)?;
    let mut new_problem = new_problem(&state, payload).await?;
    let now = state.clock.now();
    new_problem.created_at = Set(now);
    new_problem.updated_at = Set(now);

    let model = new_problem.insert(&state.db).await?;
    // The checks of the plugins that provide its types reach it.
    ConfigChange::of_problem(model.id)
        .recheck(&state.db, &ConfigChecker::of(&state), Reads::Committed)
        .await;

    Ok((
        StatusCode::CREATED,
        Json(problem_response(&state, model).await?),
    ))
}

/// A new problem as `payload` asks for it, checked as every write of a
/// problem is: its fields, and every key it names known to the fleet. The
/// caller sets its timestamps and inserts it.
pub(crate) async fn new_problem(
    state: &AppState,
    payload: CreateProblemRequest,
) -> Result<problem::ActiveModel, AppError> {
    validate_create_problem(&payload)?;

    let problem_type = payload.problem_type;
    let default_contest_type = payload.default_contest_type;

    validate_key(state, Provided::ProblemType, "problem_type", &problem_type).await?;
    let checker_format = match payload.checker_format.clone() {
        Some(format) => format,
        None => default_checker_format(
            state.plugins.get_registry(),
            &state.registries.checker_stage_registry,
        )
        .await
        .ok_or_else(|| {
            AppError::Validation(
                "checker_format is required: no loaded checker plugin declares a default".into(),
            )
        })?,
    };
    validate_key(
        state,
        Provided::CheckerFormat,
        "checker_format",
        &checker_format,
    )
    .await?;
    let known_languages = state.known_languages().await;
    let submission_format = payload
        .submission_format
        .as_ref()
        .map(|sf| parse_submission_format(sf, &known_languages))
        .transpose()?;
    crate::models::problem::validate_default_contest_type(
        state,
        "default_contest_type",
        &default_contest_type,
    )
    .await?;

    let submission_format_json =
        submission_format.map(|sf| serde_json::to_value(sf).unwrap_or(serde_json::Value::Null));
    Ok(problem::ActiveModel {
        title: Set(payload.title.trim().to_string()),
        content: Set(payload.content),
        time_limit: Set(payload.time_limit),
        memory_limit: Set(payload.memory_limit),
        problem_type: Set(problem_type),
        checker_format: Set(checker_format),
        default_contest_type: Set(default_contest_type),
        show_test_details: Set(payload.show_test_details.unwrap_or(false)),
        is_public: Set(payload.is_public.unwrap_or(false)),
        submission_format: Set(submission_format_json),
        ..Default::default()
    })
}

#[utoipa::path(
    get,
    path = "/",
    tag = "Problems",
    operation_id = "listProblems",
    summary = "List problems with pagination and search",
    description = "Returns a paginated list of problems with optional search and sorting. Requires `problem:create`, `problem:edit` or `contest:manage` permission: who runs a contest picks its problems from this list. Supports case-insensitive title search, filters by visibility, problem type and checker format, and sorting by `created_at` (default, desc), `updated_at`, or `title`. Problem content is omitted from list results.",
    params(ProblemListQuery),
    responses(
        (status = 200, description = "List of problems", body = ProblemListResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, query))]
pub async fn list_problems(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppQuery(query): AppQuery<ProblemListQuery>,
) -> Result<Json<ProblemListResponse>, AppError> {
    auth_user.require_any_permission(&[
        perm::PROBLEM_CREATE,
        perm::PROBLEM_EDIT,
        perm::CONTEST_MANAGE,
    ])?;

    let window = PageWindow::new(query.page, query.per_page)?;

    let mut select = problem::Entity::find_active();

    if let Some(ref search) = query.search {
        select = select.filter(crate::utils::query::title_or_id(
            search,
            problem::Column::Title,
            problem::Column::Id,
        ));
    }
    if let Some(is_public) = query.is_public {
        select = select.filter(problem::Column::IsPublic.eq(is_public));
    }
    if let Some(ref problem_type) = query.problem_type {
        select = select.filter(problem::Column::ProblemType.eq(problem_type.as_str()));
    }
    if let Some(ref checker_format) = query.checker_format {
        select = select.filter(problem::Column::CheckerFormat.eq(checker_format.as_str()));
    }

    let sort_by = query.sort_by.as_deref().unwrap_or("created_at");
    let sort_order = if query.sort_order.as_deref() == Some("asc") {
        Order::Asc
    } else {
        Order::Desc
    };
    let sort_column = match sort_by {
        "created_at" => problem::Column::CreatedAt,
        "updated_at" => problem::Column::UpdatedAt,
        "title" => problem::Column::Title,
        _ => {
            return Err(AppError::Validation(
                "sort_by must be one of: created_at, updated_at, title".into(),
            ));
        }
    };

    let total = select.clone().count(&state.db).await?;

    // Titles and instants tie: the id keeps each page's rows its own.
    select = select
        .order_by(sort_column, sort_order.clone())
        .order_by(problem::Column::Id, sort_order);

    let data = select
        .offset(Some(window.offset()))
        .limit(Some(window.limit()))
        .into_partial_model::<ProblemListItem>()
        .all(&state.db)
        .await?;

    Ok(Json(ProblemListResponse {
        data,
        pagination: window.pagination(total),
    }))
}

#[utoipa::path(
    get,
    path = "/{id}",
    tag = "Problems",
    operation_id = "getProblem",
    summary = "Get a problem by ID",
    description = "Returns the full details of a problem, including its Markdown content and sample test case metadata. Accessible to users with `problem:create`/`problem:edit` permission, or to participants of any active (started) contest that includes this problem.",
    params(("id" = i32, Path, description = "Problem ID")),
    responses(
        (status = 200, description = "Problem details", body = ProblemResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 404, description = "Problem not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(id))]
pub async fn get_problem(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
) -> Result<Json<serde_json::Value>, AppError> {
    get_problem_in(&state, &auth_user, ProblemScope::standalone(id)).await
}

#[utoipa::path(
    get,
    path = "/{problem_id}",
    tag = "Contest Problems",
    operation_id = "getContestProblem",
    summary = "Get a contest problem",
    description = "Returns the same problem details as `getProblem`, read through this contest. Visibility is decided for this contest only, so a problem that another contest still hides stays readable here. The contest must have started.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("problem_id" = i32, Path, description = "Problem ID"),
    ),
    responses(
        (status = 200, description = "Problem details", body = ProblemResponse),
        (status = 400, description = "Contest has not started yet (CONTEST_NOT_STARTED)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 404, description = "Problem not found (NOT_FOUND)", body = ErrorBody),
        (status = 503, description = "The plugin that decides who may read the problem is disabled (PLUGIN_DISABLED, carries Retry-After) or cannot answer right now (PLUGIN_UNAVAILABLE, carries Retry-After)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(contest_id, problem_id))]
pub async fn get_contest_problem(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, problem_id)): AppPath<(i32, i32)>,
) -> Result<Json<serde_json::Value>, AppError> {
    get_problem_in(
        &state,
        &auth_user,
        ProblemScope::in_contest(contest_id, problem_id),
    )
    .await
}

/// The reachability gate every viewer-facing read of a problem part (its
/// statement, samples or attachments) passes before touching any row, in an
/// order that tells the viewer nothing they could not already see:
///
/// 1. under a contest, the contest itself must be reachable (404) and must
///    have started (400). These are `list_contest_problems`' two gates in
///    the same order, so before the start a 400 says only that the contest
///    has not started, never whether this problem is one of its problems;
/// 2. the problem must be reachable under `scope` (404).
///
/// `not_found` is the calling handler's own 404 message. The "not started"
/// rule is a 400 business rule, not a reachability outcome, so the kernel
/// does not model it and it is applied here between the two decisions.
/// Under a contest, it returns the contest it read.
pub(crate) async fn require_problem_part_reachable(
    kernel: &VisibilityKernel<'_>,
    state: &AppState,
    auth_user: &AuthUser,
    scope: ProblemScope,
    action: Action,
    not_found: &str,
) -> Result<Option<contest::Model>, AppError> {
    let mut reached = None;
    if let Some(contest_id) = scope.contest_id {
        if kernel
            .decide(Action::Read, Resource::Contest(contest_id))
            .await?
            .is_denied()
        {
            return Err(AppError::NotFound(not_found.into()));
        }
        let contest = find_contest(&state.db, contest_id).await?;
        require_contest_started(auth_user, &contest, state.clock.now())?;
        reached = Some(contest);
    }
    let decision = kernel.decide(action, scope.problem()).await?;
    if decision.is_denied() {
        return Err(AppError::NotFound(not_found.into()));
    }
    // Whether a problem part may be read is the plugin's to decide; while
    // it cannot, nothing of it is served.
    if let Some(outage) = decision.outage() {
        return Err(outage.clone().into());
    }
    Ok(reached)
}

/// Shared body of `get_problem` and `get_contest_problem`: the problem as
/// reached under `scope`.
async fn get_problem_in(
    state: &AppState,
    auth_user: &AuthUser,
    scope: ProblemScope,
) -> Result<Json<serde_json::Value>, AppError> {
    // The kernel OWNS the subject: one kernel per request per subject.
    let kernel = VisibilityKernel::new(state, Subject::from_auth_user(auth_user));
    let resource = scope.problem();

    // Fail fast, before doing any of the reads below, on a resource the
    // kernel already knows is unreachable. Standalone, this covers the
    // permission bypass, `is_public`, and - for a hidden draft -
    // reachability via any contest it is attached to; under a contest it
    // is that contest's access, window and membership checks - see
    // `visibility::host_rules::decide_problem_or_sample`.
    let contest = require_problem_part_reachable(
        &kernel,
        state,
        auth_user,
        scope,
        Action::Read,
        "Problem not found",
    )
    .await?;

    let model = find_problem(&state.db, scope.problem_id).await?;
    let checker_language = crate::providers::checker_language_of(&state.db, model.id).await?;
    // Under a contest, its work runs in the contest's type; a contest with
    // none takes no work, which its submit refuses on its own terms.
    let closure = contest
        .map(|contest| match contest.contest_type {
            Some(contest_type) => {
                submit_closure(state, &contest_type, &model, checker_language.as_deref())
            }
            None => Ok(Default::default()),
        })
        .transpose()?;
    let mut response = problem_response(state, model).await?;
    if let Some(closure) = closure {
        response.closed_by = closure.closed_by;
        response.closed_languages = closure.closed_languages;
    }
    response.samples = load_sample_test_cases(&state.db, scope.problem_id).await?;

    // The DTO reaches the response body only through `into_masked_json`, so
    // a `Redact` decision on this Problem resource can never be forgotten at
    // the serialization step. The kernel memoizes per (Action, Resource), so
    // this re-decides the same `resource` already `Allow`ed above at no
    // extra DB cost, and the `None` arm is unreachable in practice (it was
    // already `Allow`, not `Deny`) but kept honest rather than `.unwrap()`-ed
    // away.
    let visible = kernel
        .fetch_visible(Action::Read, resource, response)
        .await?
        .ok_or_else(|| AppError::NotFound("Problem not found".into()))?;

    Ok(Json(visible.into_masked_json()?))
}

#[utoipa::path(
    patch,
    path = "/{id}",
    tag = "Problems",
    operation_id = "updateProblem",
    summary = "Update an existing problem",
    description = "Partially updates a problem using PATCH semantics — only provided fields are modified. Requires `problem:edit` permission. An empty payload returns the current resource unchanged.",
    params(("id" = i32, Path, description = "Problem ID")),
    request_body = UpdateProblemRequest,
    responses(
        (status = 200, description = "Problem updated", body = ProblemResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Problem not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(id))]
pub async fn update_problem(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
    AppJson(payload): AppJson<UpdateProblemRequest>,
) -> Result<Json<ProblemResponse>, AppError> {
    auth_user.require_permission(perm::PROBLEM_EDIT)?;
    validate_update_problem(&payload)?;
    if let Some(ref pt) = payload.problem_type {
        validate_key(&state, Provided::ProblemType, "problem_type", pt).await?;
    }
    if let Some(ref cf) = payload.checker_format {
        validate_key(&state, Provided::CheckerFormat, "checker_format", cf).await?;
    }
    // Parsed (normalised) once here; the parsed value is what gets stored.
    let submission_format = match &payload.submission_format {
        Some(Some(sf)) => {
            let known_languages = state.known_languages().await;
            Some(Some(parse_submission_format(sf, &known_languages)?))
        }
        Some(None) => Some(None),
        None => None,
    };
    if let Some(ref ct) = payload.default_contest_type {
        crate::models::problem::validate_default_contest_type(&state, "default_contest_type", ct)
            .await?;
    }

    if payload == UpdateProblemRequest::default() {
        let mut existing = problem_response(&state, find_problem(&state.db, id).await?).await?;
        existing.samples = load_sample_test_cases(&state.db, id).await?;
        return Ok(Json(existing));
    }

    // Other plugins' checks may reach the problem under its new types.
    let types_change = payload.problem_type.is_some()
        || payload.checker_format.is_some()
        || payload.default_contest_type.is_some();
    let txn = state.db.begin().await?;

    let existing = find_problem(&txn, id).await?;
    let mut active: problem::ActiveModel = existing.into();

    if let Some(ref title) = payload.title {
        active.title = Set(title.trim().to_string());
    }
    if let Some(content) = payload.content {
        active.content = Set(content);
    }
    if let Some(tl) = payload.time_limit {
        active.time_limit = Set(tl);
    }
    if let Some(ml) = payload.memory_limit {
        active.memory_limit = Set(ml);
    }
    if let Some(problem_type) = payload.problem_type {
        active.problem_type = Set(problem_type);
    }
    if let Some(checker_format) = payload.checker_format {
        active.checker_format = Set(checker_format);
    }
    if let Some(default_contest_type) = payload.default_contest_type {
        active.default_contest_type = Set(default_contest_type);
    }
    if let Some(show_test_details) = payload.show_test_details {
        active.show_test_details = Set(show_test_details);
    }
    if let Some(is_public) = payload.is_public {
        active.is_public = Set(is_public);
    }
    match submission_format {
        Some(Some(sf)) => {
            active.submission_format = Set(Some(
                serde_json::to_value(sf).unwrap_or(serde_json::Value::Null),
            ));
        }
        Some(None) => {
            active.submission_format = Set(None);
        }
        None => {}
    }
    active.updated_at = Set(state.clock.now());

    let model = active.update(&txn).await?;
    txn.commit().await?;
    problem_changed(&state, id).await;
    if types_change {
        ConfigChange::of_problem(id)
            .recheck(&state.db, &ConfigChecker::of(&state), Reads::Committed)
            .await;
    }

    let mut response = problem_response(&state, model).await?;
    response.samples = load_sample_test_cases(&state.db, id).await?;
    Ok(Json(response))
}

#[utoipa::path(
    delete,
    path = "/{id}",
    tag = "Problems",
    operation_id = "deleteProblem",
    summary = "Soft-delete a problem by ID",
    description = "Marks a problem as deleted without removing historical data. Requires `problem:delete` permission. Returns 409 CONFLICT if the problem is currently part of a contest.",
    params(("id" = i32, Path, description = "Problem ID")),
    responses(
        (status = 204, description = "Problem deleted"),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Problem not found (NOT_FOUND)", body = ErrorBody),
        (status = 409, description = "Cannot delete: part of a contest (CONFLICT)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(id))]
pub async fn delete_problem(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
) -> Result<impl IntoResponse, AppError> {
    auth_user.require_permission(perm::PROBLEM_DELETE)?;
    delete_one_problem(&state, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete,
    path = "/bulk",
    tag = "Problems",
    operation_id = "bulkDeleteProblems",
    summary = "Soft-delete several problems",
    description = "Deletes each named problem as `DELETE /problems/{id}` would, each on its own: a problem that may not be deleted (it is part of a contest, or there is no such problem) is listed in `refused` with the code deleting it alone would answer, and the rest are still deleted. Requires `problem:delete` permission. Accepts 1-1000 distinct IDs.",
    request_body = BulkProblemsRequest,
    responses(
        (status = 200, description = "What was deleted and what was refused", body = BulkOutcome),
        (status = 400, description = "No IDs, too many, or a duplicate (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload))]
pub async fn bulk_delete_problems(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppJson(payload): AppJson<BulkProblemsRequest>,
) -> Result<Json<BulkOutcome>, AppError> {
    auth_user.require_permission(perm::PROBLEM_DELETE)?;
    validate_bulk_ids(&payload.problem_ids, "problem_ids", 1000)?;
    let outcome = each_record(&payload.problem_ids, |id| delete_one_problem(&state, id)).await?;
    Ok(Json(outcome))
}

/// Soft-deletes problem `id` with its configs; refused while it is part of
/// a contest that is not deleted.
async fn delete_one_problem(state: &AppState, id: i32) -> Result<(), AppError> {
    let txn = state.db.begin().await?;

    let problem = find_problem_for_update(&txn, id).await?;

    let contest_ids_with_problem: Vec<i32> = contest_problem::Entity::find()
        .filter(contest_problem::Column::ProblemId.eq(id))
        .select_only()
        .column(contest_problem::Column::ContestId)
        .into_tuple()
        .all(&txn)
        .await?;

    if !contest_ids_with_problem.is_empty() {
        let active_contest_count = contest::Entity::find_active()
            .filter(contest::Column::Id.is_in(contest_ids_with_problem))
            .count(&txn)
            .await?;
        if active_contest_count > 0 {
            return Err(AppError::Conflict(
                "Cannot delete problem associated with a contest".into(),
            ));
        }
    }

    let mut active: problem::ActiveModel = problem.into();
    active.deleted_at = Set(Some(state.clock.now()));
    active.update(&txn).await?;

    let change = delete_configs_of_problem(&txn, id).await?;

    txn.commit().await?;
    change
        .recheck(&state.db, &ConfigChecker::of(state), Reads::Committed)
        .await;
    Ok(())
}

async fn load_sample_test_cases<C: ConnectionTrait>(
    db: &C,
    problem_id: i32,
) -> Result<Vec<SampleTestCaseMeta>, AppError> {
    let rows = test_case::Entity::find()
        .filter(test_case::Column::ProblemId.eq(problem_id))
        .filter(test_case::Column::IsSample.eq(true))
        .order_by_asc(test_case::Column::Position)
        .all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|tc| SampleTestCaseMeta {
            id: tc.id,
            input_size: test_case_body_size(&tc.input, tc.input_size),
            output_size: test_case_body_size(&tc.expected_output, tc.expected_output_size),
            description: tc.description,
        })
        .collect())
}

pub(super) async fn find_problem_for_update(
    txn: &DatabaseTransaction,
    id: i32,
) -> Result<problem::Model, AppError> {
    use sea_orm::sea_query::LockType;
    // `FOR NO KEY UPDATE`: serialises edits of the problem (test data,
    // config writes and the config-issue recheck take the same lock), but
    // never blocks the foreign-key check of a submission or code run.
    problem::Entity::find_active_by_id(id)
        .lock(LockType::NoKeyUpdate)
        .one(txn)
        .await?
        .ok_or_else(|| AppError::NotFound("Problem not found".into()))
}
