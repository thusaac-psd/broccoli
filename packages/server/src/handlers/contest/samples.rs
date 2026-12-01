use axum::Json;
use axum::extract::State;
use sea_orm::*;
use tracing::instrument;

// visibility-bypass-audited: this handler routes through `VisibilityKernel`
// below (`Resource::Sample`) before any sample data is returned - `test_case`
// is only used for the row fetch that feeds the kernel, mirroring
// `handlers/contest/problems.rs`. Pinned by the frozen
// `tests/integration/visibility_matrix.rs::contest_problem_sample` suite.
use crate::entity::{problem, test_case};
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::path::AppPath;
use crate::handlers::problem::require_problem_part_reachable;
use crate::state::AppState;
use crate::utils::test_case_body::{BodyRead, read_stored_body};
use crate::visibility::{Action, ProblemScope, Resource, Subject, VisibilityKernel};
pub use broccoli_api_types::problem::{ProblemSamplesResponse, SampleCase};

#[instrument(skip(state, auth_user), fields(contest_id, problem_id))]
#[utoipa::path(
    get,
    path = "/{problem_id}/samples",
    tag = "Contest Problems",
    operation_id = "getContestProblemSamples",
    summary = "Get sample test cases for a contest problem",
    description = "Returns sample test cases (input and output) for a problem within a contest. Requires the user to be a participant or have contest:manage permission. The contest must have started.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("problem_id" = i32, Path, description = "Problem ID"),
    ),
    responses(
        (status = 200, description = "Sample test cases", body = ProblemSamplesResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest or problem not found (NOT_FOUND)", body = ErrorBody),
        (status = 503, description = "The plugin that decides who may read the problem is disabled (PLUGIN_DISABLED, carries Retry-After) or cannot answer right now (PLUGIN_UNAVAILABLE, carries Retry-After)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
pub async fn get_contest_problem_samples(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, problem_id)): AppPath<(i32, i32)>,
) -> Result<Json<serde_json::Value>, AppError> {
    // The kernel OWNS the subject: one kernel per request per subject.
    let kernel = VisibilityKernel::new(&state, Subject::from_auth_user(&auth_user));
    let scope = ProblemScope::in_contest(contest_id, problem_id);
    let resource = Resource::Sample {
        contest_id: scope.contest_id,
        problem_id,
    };

    // Samples are a part of their problem: a plugin that hides the problem
    // under this contest hides its samples too, whether or not it also
    // judges `sample` resources. Same gate as every other problem part
    // (contest reachable, then started, then the problem reachable).
    require_problem_part_reachable(
        &kernel,
        &state,
        &auth_user,
        scope,
        Action::Read,
        "Contest not found",
    )
    .await?;

    // Fail fast, before doing any (bounded but non-trivial) blob reads below,
    // on a resource the kernel already knows is unreachable. This single
    // Sample decision covers contest access, the contest-started window and
    // the problem's attachment to this contest - see
    // `visibility::host_rules::decide_problem_or_sample`.
    //
    // Every reason the sample is unreachable (the contest is out of window,
    // not public, or the caller is not a participant; or the problem is not
    // attached to this contest) answers the same "Contest not found", since
    // `Resource::Sample`'s one kernel `Decision` does not distinguish them.
    // A caller therefore cannot tell "you can't see this contest" apart from
    // "this problem isn't in this contest".
    if kernel
        .decide(Action::Read, resource.clone())
        .await?
        .is_denied()
    {
        return Err(AppError::NotFound("Contest not found".into()));
    }

    let sample_test_cases = test_case::Entity::find()
        .filter(test_case::Column::ProblemId.eq(problem_id))
        .filter(test_case::Column::IsSample.eq(true))
        .order_by_asc(test_case::Column::Position)
        .all(&state.db)
        .await?;

    // Bounded reads: a setter can mark an arbitrarily large test case as a
    // sample, and this contestant-facing endpoint is polled by every
    // participant. Reading the full body (up to the ~1 GB body limit) per sample
    // per caller would OOM the server. A legitimate sample is tiny and well under
    // the preview cap, so it is still served in full; only an abusive oversized
    // sample is truncated, and peak memory stays bounded regardless of size or
    // request concurrency.
    let mut samples = Vec::with_capacity(sample_test_cases.len());
    for tc in sample_test_cases {
        let input = read_stored_body(
            &tc.input,
            tc.input_blob_hash.as_deref(),
            &*state.blob_store,
            BodyRead::PREVIEW,
        )
        .await?;
        let output = read_stored_body(
            &tc.expected_output,
            tc.expected_output_blob_hash.as_deref(),
            &*state.blob_store,
            BodyRead::PREVIEW,
        )
        .await?;
        samples.push(SampleCase {
            input,
            output,
            description: tc.description,
        });
    }

    // The DTO reaches the response body only through `into_masked_json`, so a
    // `Redact` decision on this Sample resource can never be forgotten at the
    // serialization step. The kernel memoizes per (Action, Resource), so this
    // re-decides the same `resource` already `Allow`ed above at no extra DB
    // cost, and the `None` arm is unreachable in practice (it was already
    // `Allow`, not `Deny`) but kept honest rather than `.unwrap()`-ed away.
    // Same single "Contest not found" message as the `is_denied()` branch
    // above, for the same reason.
    let problem_type = problem::Entity::find_by_id(problem_id)
        .select_only()
        .column(problem::Column::ProblemType)
        .into_tuple::<String>()
        .one(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Contest not found".into()))?;
    let sample_check = crate::plugin_lifecycle::sample_check(&state, &problem_type).await;

    let visible = kernel
        .fetch_visible(
            Action::Read,
            resource,
            ProblemSamplesResponse {
                samples,
                sample_check,
            },
        )
        .await?
        .ok_or_else(|| AppError::NotFound("Contest not found".into()))?;

    Ok(Json(visible.into_masked_json()?))
}
