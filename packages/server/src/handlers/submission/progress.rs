//! Where the caller stands on each problem of a contest, from their own
//! submissions as they are shown to them.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::State;
use common::Verdict;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ColumnTrait, EntityTrait, IdenStatic, Iterable, QueryFilter, QueryOrder, QuerySelect,
    SelectModel, Selector,
};
use tracing::instrument;

use super::filter::apply_filter_to_list;
use super::response::build_submission_list_items;
// visibility-bypass-audited: `list_my_contest_progress` reads only the
// caller's own rows, decides the contest through the kernel first, and
// derives every state from items `apply_filter_to_list` masked for them.
use crate::entity::{submission, user};
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::path::AppPath;
use crate::models::submission::{ProblemProgress, ProblemProgressResponse, SubmissionListItem};
use crate::state::AppState;
use crate::utils::diagnostics::Diagnostics;
use crate::visibility::{Action, Resource, Subject, VisibilityKernel};

/// The newest submissions a caller's progress is read from. The rows are
/// picked by age alone: a pick by verdict would let a hidden result decide
/// which rows count, and so show through.
const MAX_ROWS: u64 = 500;

/// What one submission, as its viewer is shown it, says of its problem.
fn progress_of(item: &SubmissionListItem) -> ProblemProgress {
    let Some(status) = item.status.filter(|_| item.withheld.is_none()) else {
        return ProblemProgress::Withheld;
    };
    match &item.verdict {
        _ if !status.is_terminal() => ProblemProgress::Judging,
        Some(Verdict::Accepted) => ProblemProgress::Solved,
        Some(_) => ProblemProgress::Tried,
        // A judged row always has a verdict, so a missing one is hidden.
        None if status == common::SubmissionStatus::Judged => ProblemProgress::Withheld,
        None => ProblemProgress::Tried,
    }
}

/// The furthest state on each problem.
fn furthest(items: &[SubmissionListItem]) -> BTreeMap<i32, ProblemProgress> {
    let mut by_problem = BTreeMap::new();
    for item in items {
        let progress = progress_of(item);
        by_problem
            .entry(item.problem_id)
            .and_modify(|best: &mut ProblemProgress| *best = (*best).max(progress))
            .or_insert(progress);
    }
    by_problem
}

/// The user's newest submissions in the contest, without their source and
/// compiler output: a contestant reads their progress on every page, and it
/// needs neither.
fn own_rows(contest_id: i32, user_id: i32) -> Selector<SelectModel<submission::Model>> {
    submission::Column::iter()
        .fold(
            submission::Entity::find().select_only(),
            |select, column| match column {
                submission::Column::Files => {
                    select.column_as(Expr::cust("'[]'::jsonb"), column.as_str())
                }
                submission::Column::CompileOutput => {
                    select.column_as(Expr::cust("NULL::text"), column.as_str())
                }
                _ => select.column(column),
            },
        )
        .filter(submission::Column::ContestId.eq(contest_id))
        .filter(submission::Column::UserId.eq(user_id))
        .order_by_desc(submission::Column::Id)
        .limit(MAX_ROWS)
        .into_model()
}

#[utoipa::path(
    get,
    path = "/progress",
    tag = "Submissions",
    operation_id = "listMyContestProgress",
    summary = "Where the caller stands on each problem of a contest",
    description = "One entry per problem the caller has submitted to, read from their newest 500 submissions as they are shown to them: a result hidden from the caller counts as withheld and never as solved or tried.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 200, description = "The problems the caller has submitted to", body = Vec<ProblemProgressResponse>),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(contest_id = %contest_id))]
pub async fn list_my_contest_progress(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
) -> Result<Json<Vec<ProblemProgressResponse>>, AppError> {
    let contest = crate::utils::contest::find_contest(&state.db, contest_id).await?;
    let kernel = VisibilityKernel::new(&state, Subject::from_auth_user(&auth_user));
    kernel.know_contest(contest);
    if kernel
        .decide(Action::Read, Resource::Contest(contest_id))
        .await?
        .is_denied()
    {
        return Err(AppError::NotFound("Contest not found".into()));
    }

    let rows = own_rows(contest_id, auth_user.user_id)
        .all(&state.db)
        .await?;
    if rows.is_empty() {
        return Ok(Json(Vec::new()));
    }
    let owner = user::Entity::find_by_id(auth_user.user_id)
        .one(&state.db)
        .await?;
    for row in &rows {
        kernel.know_submission(row.clone());
    }
    let rows = rows.into_iter().map(|row| (row, owner.clone())).collect();
    let items =
        build_submission_list_items(&state, rows, Diagnostics::for_viewer(&auth_user)).await?;
    let shown = apply_filter_to_list(&kernel, items)
        .await?
        .into_iter()
        .map(serde_json::from_value)
        .collect::<Result<Vec<SubmissionListItem>, _>>()
        .map_err(|e| AppError::Internal(format!("A masked submission does not parse: {e}")))?;

    Ok(Json(
        furthest(&shown)
            .into_iter()
            .map(|(problem_id, progress)| ProblemProgressResponse {
                problem_id,
                progress,
            })
            .collect(),
    ))
}
