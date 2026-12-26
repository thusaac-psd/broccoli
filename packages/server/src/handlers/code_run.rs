use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use broccoli_server_sdk::permissions as perm;
use common::SubmissionStatus;
use common::db::DatabaseConnection;
use sea_orm::*;
use tracing::instrument;

use crate::dispatcher::queue_depth::{Admission, enforce_queue_depth_admission};
use crate::middleware::idempotency;
// visibility-bypass-audited: `run_code`/`run_contest_code` require
// perm::SUBMISSION_SUBMIT and only ever create a run owned by the caller.
// `get_code_run`, the one read, gates on `cr.user_id == auth_user.user_id ||
// auth_user.has_permission(perm::SUBMISSION_VIEW_ALL)` - pinned by
// `owner_can_get_their_code_run`, `other_user_cannot_see_code_run`, and
// `admin_can_see_any_code_run` (tests/integration/code_run.rs). There is no
// `Resource::CodeRun` in the kernel (code runs are a scratch/practice
// feature, not a contest-scoped resource), so this ownership check cannot be
// expressed as a kernel decision.
use crate::entity::{code_run, code_run_result, problem, user};
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::models::code_run::*;
use crate::state::AppState;
use crate::utils::contest::{
    find_contest, lock_participant_window, require_contest_running, require_participant_window,
    required_contest_type,
};
use crate::utils::diagnostics::{Diagnostics, is_system_error};
use crate::utils::judging::{files_from_json, files_to_json, validate_run_language};
use crate::utils::problem::find_problem;
use crate::utils::rate_limit;
use crate::visibility::{Action, Resource, Subject, VisibilityKernel};

async fn build_code_run_response(
    db: &DatabaseConnection,
    cr: code_run::Model,
    diagnostics: Diagnostics,
) -> Result<CodeRunResponse, AppError> {
    let user_model = user::Entity::find_by_id(cr.user_id)
        .one(db)
        .await?
        .ok_or_else(|| AppError::Internal("Code run user not found".into()))?;

    let problem_model = problem::Entity::find_by_id(cr.problem_id)
        .one(db)
        .await?
        .ok_or_else(|| AppError::Internal("Code run problem not found".into()))?;

    let custom_tcs: Vec<CustomTestCaseInput> = serde_json::from_value(cr.custom_test_cases.clone())
        .map_err(|e| {
            AppError::Internal(format!(
                "Code run {} custom test cases do not parse: {e}",
                cr.id
            ))
        })?;

    let is_running = cr.status == SubmissionStatus::Running;
    let system_error = is_system_error(&cr.status, cr.verdict.as_ref());
    let show_results = cr.status.is_terminal() || is_running;

    let result_response = if show_results {
        // Only the results of the run's current dispatch.
        let results = code_run_result::Entity::find()
            .filter(code_run_result::Column::CodeRunId.eq(cr.id))
            .filter(code_run_result::Column::JudgeEpoch.eq(cr.judge_epoch))
            .order_by_asc(code_run_result::Column::RunIndex)
            .all(db)
            .await?;

        let test_case_results: Vec<CodeRunResultResponse> = results
            .into_iter()
            .map(|r| {
                let tc = custom_tcs.get(r.run_index as usize);
                let system_error = r.verdict == common::Verdict::SystemError;
                CodeRunResultResponse {
                    id: r.id,
                    verdict: r.verdict,
                    score: r.score,
                    time_used: r.time_used,
                    memory_used: r.memory_used,
                    run_index: r.run_index,
                    input: tc.map(|t| t.input.clone()),
                    expected_output: tc.and_then(|t| t.expected_output.clone()),
                    stdout: diagnostics.filter(system_error, r.stdout),
                    stderr: diagnostics.filter(system_error, r.stderr),
                    checker_output: diagnostics.filter(system_error, r.checker_output),
                }
            })
            .collect();

        if is_running {
            Some(CodeRunJudgeResult {
                verdict: None,
                score: None,
                time_used: None,
                memory_used: None,
                compile_output: None,
                error_code: None,
                error_message: None,
                judged_at: None,
                test_case_results,
            })
        } else {
            Some(CodeRunJudgeResult {
                verdict: cr.verdict,
                score: cr.score,
                time_used: cr.time_used,
                memory_used: cr.memory_used,
                compile_output: cr.compile_output.clone(),
                error_code: diagnostics.filter_code(system_error, cr.error_code.clone()),
                error_message: diagnostics.filter(system_error, cr.error_message.clone()),
                judged_at: cr.judged_at,
                test_case_results,
            })
        }
    } else {
        None
    };

    let files = files_from_json(&cr.files)?;

    Ok(CodeRunResponse {
        id: cr.id,
        files,
        language: cr.language,
        status: cr.status,
        user_id: cr.user_id,
        username: user_model.username,
        problem_id: cr.problem_id,
        problem_title: problem_model.title,
        contest_id: cr.contest_id,
        contest_type: cr.contest_type,
        custom_test_cases: custom_tcs,
        created_at: cr.created_at,
        result: result_response,
    })
}

#[utoipa::path(
    post,
    path = "/",
    tag = "Code Runs",
    operation_id = "runCode",
    summary = "Run code against custom test cases",
    description = "Runs code against custom test cases for a problem. Results are ephemeral and don't affect scoring.",
    params(("id" = i32, Path, description = "Problem ID")),
    request_body = RunCodeRequest,
    responses(
        (status = 201, description = "Code run created", body = CodeRunResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 413, description = "Request body over the endpoint's limit (PAYLOAD_TOO_LARGE)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Problem not found (NOT_FOUND)", body = ErrorBody),
        (status = 429, description = "Per-user rate limited (RATE_LIMITED)", body = ErrorBody),
        (status = 503, description = "Durable queue depth exceeded (QUEUE_OVERLOADED), or this server cannot judge the contest type right now (CONTEST_TYPE_UNAVAILABLE); both carry Retry-After; or the plugin judging the contest type is disabled (CONTEST_TYPE_DISABLED, carries Retry-After); or a plugin it needs is disabled (PLUGIN_DISABLED, carries Retry-After), loaded on no server (PLUGIN_NOT_LOADED, carries Retry-After), served by another server but not this one (PLUGIN_NOT_LOADED_HERE, carries Retry-After) or could not answer in time (PLUGIN_UNAVAILABLE); an answer about one plugin names it in details.plugin_id", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(problem_id = %problem_id))]
pub async fn run_code(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(problem_id): AppPath<i32>,
    AppJson(payload): AppJson<RunCodeRequest>,
) -> Result<impl IntoResponse, AppError> {
    auth_user.require_permission(perm::SUBMISSION_SUBMIT)?;
    // Everything before the insert only reads, so a busy pool there frees
    // the idempotency key for the contestant's retry.
    idempotency::track_writes();
    validate_run_code(&payload, state.config.submission.max_size)?;
    rate_limit::admit_work(
        &state.mq,
        auth_user.user_id,
        state.config.submission.rate_limit_per_minute,
    )
    .await?;
    // Backpressure on POST: code-run rows ride the same
    // durable-accept lifecycle as submissions (see
    // `submission::create_submission`) and are counted toward the
    // same cap.
    enforce_queue_depth_admission(&state, Admission::Live).await?;

    // No wrapping transaction: independent read validations followed by a
    // single-row INSERT (atomic on its own). Holding a pooled txn connection
    // open across the kernel decide's own `&state.db` acquisition below would
    // reintroduce the same core-pool self-deadlock analyzed in
    // `submission::create_submission` - each step runs on the pool directly,
    // matching `run_contest_code` below.
    let problem = find_problem(&state.db, problem_id).await?;
    // Prevent probing hidden/unreleased problems: a code run is gated on
    // reachability, not merely the `submission:submit` capability. The kernel
    // OWNS the subject: one kernel per request per subject. This shares
    // `create_submission`'s `Action::Submit` decision, which is stricter than
    // viewing. Only a public problem or a problem editor gets through. A
    // hidden problem is denied even when one of its contests would let the
    // caller read it, because this row is stored with `contest_id = NULL` and
    // would run outside that contest's window and `contest_type`. Contestants
    // use `run_contest_code` instead. See
    // `visibility::host_rules::standalone_reachable_via_contest`.
    let kernel = VisibilityKernel::new(&state, Subject::from_auth_user(&auth_user));
    if kernel
        .decide(
            Action::Submit,
            Resource::Problem {
                contest_id: None,
                problem_id,
            },
        )
        .await?
        .is_denied()
    {
        return Err(AppError::NotFound("Problem not found".into()));
    }

    let known_languages = state.known_languages().await;
    validate_run_language(&payload.language, &known_languages)?;

    let contest_type = problem.default_contest_type.clone();
    let checker_language = crate::providers::checker_language_of(&state.db, problem.id).await?;
    crate::plugin_lifecycle::accepting_handler(
        &state,
        state.plugin_lifecycle.needs_on(
            &contest_type,
            &problem,
            Some(payload.language.trim()),
            checker_language.as_deref(),
        ),
    )
    .await?;
    let custom_tcs_json = serde_json::to_value(&payload.custom_test_cases)
        .map_err(|e| AppError::Internal(format!("Custom test cases do not serialize: {e}")))?;

    let now = state.clock.now();
    let language = payload.language.trim().to_string();
    let new_code_run = code_run::ActiveModel {
        files: Set(files_to_json(&payload.files)),
        language: Set(language),
        // Code-run rows ride the same durable-accept lifecycle
        // as submissions - see `handlers/submission/mod.rs::create_submission`
        // for the crash window this closes and `dispatcher/claim.rs` for the
        // claim fiber that picks `Queued` rows off this table too.
        status: Set(SubmissionStatus::Queued),
        user_id: Set(auth_user.user_id),
        problem_id: Set(problem_id),
        contest_id: Set(None),
        contest_type: Set(contest_type),
        custom_test_cases: Set(custom_tcs_json),
        created_at: Set(now),
        ..Default::default()
    };

    idempotency::writes_begin();
    let model = new_code_run.insert(&state.db).await?;

    let response =
        build_code_run_response(&state.db, model, Diagnostics::for_viewer(&auth_user)).await?;

    Ok((StatusCode::CREATED, Json(response)))
}

#[utoipa::path(
    post,
    path = "/",
    tag = "Code Runs",
    operation_id = "runContestCode",
    summary = "Run code against test cases in a contest",
    description = "Runs code against custom test cases for a contest problem. The user must be a contest participant and the contest must be running.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("problem_id" = i32, Path, description = "Problem ID")
    ),
    request_body = RunCodeRequest,
    responses(
        (status = 201, description = "Code run created", body = CodeRunResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 413, description = "Request body over the endpoint's limit (PAYLOAD_TOO_LARGE)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED); or the caller has not registered for this public contest (CONTEST_NOT_REGISTERED)", body = ErrorBody),
        (status = 404, description = "Contest or problem not found (NOT_FOUND)", body = ErrorBody),
        (status = 429, description = "Per-user rate limited (RATE_LIMITED)", body = ErrorBody),
        (status = 503, description = "Durable queue depth exceeded (QUEUE_OVERLOADED), or this server cannot judge the contest type right now (CONTEST_TYPE_UNAVAILABLE); both carry Retry-After; or the plugin judging the contest type is disabled (CONTEST_TYPE_DISABLED, carries Retry-After); or a plugin it needs is disabled (PLUGIN_DISABLED, carries Retry-After), loaded on no server (PLUGIN_NOT_LOADED, carries Retry-After), served by another server but not this one (PLUGIN_NOT_LOADED_HERE, carries Retry-After) or could not answer in time (PLUGIN_UNAVAILABLE); an answer about one plugin names it in details.plugin_id", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(id = %id, problem_id = %problem_id))]
pub async fn run_contest_code(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((id, problem_id)): AppPath<(i32, i32)>,
    AppJson(payload): AppJson<RunCodeRequest>,
) -> Result<impl IntoResponse, AppError> {
    auth_user.require_permission(perm::SUBMISSION_SUBMIT)?;
    // Everything before the insert only reads, so a busy pool there frees
    // the idempotency key for the contestant's retry.
    idempotency::track_writes();
    validate_run_code(&payload, state.config.submission.max_size)?;
    rate_limit::admit_work(
        &state.mq,
        auth_user.user_id,
        state.config.submission.rate_limit_per_minute,
    )
    .await?;
    // Backpressure on POST: same rationale as `run_code`.
    enforce_queue_depth_admission(&state, Admission::Live).await?;

    let contest_id = id;
    // No wrapping transaction: independent read validations + a single-row
    // INSERT. Holding a pooled txn connection open across the later
    // `require_participant_window(&state.db)` acquisition deadlocked the core
    // pool under sustained load — see `submission::create_contest_submission`
    // for the full analysis. Each step runs on the pool directly.
    let contest_model = find_contest(&state.db, contest_id).await?;
    let problem = find_problem(&state.db, problem_id).await?;
    // Reachability first, as a submission to the contest: a run tells the
    // caller as much about the problem as a submission does.
    VisibilityKernel::new(&state, Subject::from_auth_user(&auth_user))
        .require_contest_submit(&contest_model, problem_id)
        .await?;

    let now = state.clock.now();
    require_contest_running(&auth_user, &contest_model, now)?;
    require_participant_window(&state.db, &auth_user, &contest_model, now).await?;

    let known_languages = state.known_languages().await;
    validate_run_language(&payload.language, &known_languages)?;

    let custom_tcs_json = serde_json::to_value(&payload.custom_test_cases)
        .map_err(|e| AppError::Internal(format!("Custom test cases do not serialize: {e}")))?;

    let language = payload.language.trim().to_string();
    let contest_type = required_contest_type(&contest_model)?;
    let checker_language = crate::providers::checker_language_of(&state.db, problem.id).await?;
    crate::plugin_lifecycle::accepting_handler(
        &state,
        state.plugin_lifecycle.needs_on(
            &contest_type,
            &problem,
            Some(&language),
            checker_language.as_deref(),
        ),
    )
    .await?;
    let new_code_run = code_run::ActiveModel {
        files: Set(files_to_json(&payload.files)),
        language: Set(language),
        // Durable accept - see `run_code` above for the rationale.
        status: Set(SubmissionStatus::Queued),
        user_id: Set(auth_user.user_id),
        problem_id: Set(problem_id),
        contest_id: Set(Some(contest_id)),
        contest_type: Set(contest_type),
        custom_test_cases: Set(custom_tcs_json),
        created_at: Set(now),
        ..Default::default()
    };

    // The window again, under the participant's row lock, so a start offset
    // change cannot slip in between the check above and this write.
    idempotency::writes_begin();
    let txn = state.db.begin().await?;
    lock_participant_window(&txn, &auth_user, &contest_model, now).await?;
    let model = new_code_run.insert(&txn).await?;
    txn.commit().await?;

    let response =
        build_code_run_response(&state.db, model, Diagnostics::for_viewer(&auth_user)).await?;

    Ok((StatusCode::CREATED, Json(response)))
}

#[utoipa::path(
    get,
    path = "/{id}",
    tag = "Code Runs",
    operation_id = "getCodeRun",
    summary = "Get a code run by ID",
    description = "Returns the code run details including judge results. Used for polling run status.",
    params(("id" = i32, Path, description = "Code run ID")),
    responses(
        (status = 200, description = "Code run details", body = CodeRunResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 404, description = "Code run not found (NOT_FOUND)", body = ErrorBody),
        (status = 503, description = "A plugin this request needs could not answer in time (PLUGIN_UNAVAILABLE); carries Retry-After", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(id = %id))]
pub async fn get_code_run(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
) -> Result<Json<CodeRunResponse>, AppError> {
    let cr = code_run::Entity::find_by_id(id)
        .one(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Code run not found".into()))?;

    let can_view =
        cr.user_id == auth_user.user_id || auth_user.has_permission(perm::SUBMISSION_VIEW_ALL);

    if !can_view {
        return Err(AppError::NotFound("Code run not found".into()));
    }

    let response =
        build_code_run_response(&state.db, cr, Diagnostics::for_viewer(&auth_user)).await?;
    Ok(Json(response))
}

pub fn code_run_body_limit(max_size: usize) -> usize {
    crate::upload_limits::source_request_limit_bytes(max_size)
}
