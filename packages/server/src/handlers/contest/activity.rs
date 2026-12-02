//! The contest activity review: what contest staff settle appeals and
//! integrity reports with (`services::account_activity`).
//!
//! Every route requires `contest:review_activity`, since it shows network
//! addresses and devices, and a contest that is not soft-deleted. It reads no
//! entity directly; the service scopes every read to the contest's
//! participants.

use std::collections::BTreeSet;

use axum::Json;
use axum::extract::State;
use broccoli_server_sdk::permissions as perm;
use tracing::instrument;

use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::path::AppPath;
use crate::extractors::query::AppQuery;
use crate::models::contest_activity::*;
use crate::models::shared::escape_like;
use crate::services::account_activity::{self, ActivityUser, Window};
use crate::state::AppState;
use crate::utils::contest::find_contest;

#[utoipa::path(
    get,
    path = "/",
    tag = "Contest Activity",
    operation_id = "getContestActivityReview",
    summary = "Review a contest's participant activity",
    description = "Lists the participants with leads worth a look (two sessions active at once from different addresses, an address shared by a small group, failed sign-ins, a session ended by refresh-token reuse) and every address more than one participant used, over the contest widened by an hour on each side. An address more than `small_group_max` participants used reads as a shared network, such as a venue's, and is not flagged on anyone. Requires `contest:review_activity`.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 200, description = "The review", body = ContestActivityReview),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(contest_id))]
pub async fn get_contest_activity_review(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
) -> Result<Json<ContestActivityReview>, AppError> {
    auth_user.require_permission(perm::CONTEST_REVIEW_ACTIVITY)?;
    let contest = find_contest(&state.db, contest_id).await?;
    let window = Window::around(contest.start_time, contest.end_time);

    let review = account_activity::review(&state.db, contest_id, window).await?;
    let participant_count = account_activity::participant_count(&state.db, contest_id).await?;

    let mut named = BTreeSet::new();
    for (user_id, flags) in &review.flags {
        named.insert(*user_id);
        named.extend(flags.iter().flat_map(|f| f.people().iter().copied()));
    }
    for group in &review.shared_addresses {
        named.extend(group.user_ids.iter().copied());
    }
    let named: Vec<i32> = named.into_iter().collect();
    let people = account_activity::people(&state.db, contest_id, &named).await?;

    let mut flagged: Vec<FlaggedParticipant> = review
        .flags
        .into_iter()
        .map(|(user_id, flags)| FlaggedParticipant { user_id, flags })
        .collect();
    flagged.sort_by_key(|p| (p.flags.first().map(|f| f.rank()), p.user_id));

    Ok(Json(ContestActivityReview {
        contest_id,
        window_from: window.from,
        window_to: window.to,
        participant_count,
        flagged,
        shared_addresses: review.shared_addresses,
        people,
        small_group_max: account_activity::SMALL_GROUP_MAX,
    }))
}

#[utoipa::path(
    get,
    path = "/search",
    tag = "Contest Activity",
    operation_id = "searchContestActivityParticipants",
    summary = "Find a participant to review",
    description = "Up to 20 of the contest's participants whose username or display name contains `q`, those whose name starts with it first. Requires `contest:review_activity`.",
    params(("id" = i32, Path, description = "Contest ID"), ActivitySearchQuery),
    responses(
        (status = 200, description = "Matching participants", body = Vec<ActivityUser>),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, query), fields(contest_id))]
pub async fn search_contest_activity_participants(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppQuery(query): AppQuery<ActivitySearchQuery>,
) -> Result<Json<Vec<ActivityUser>>, AppError> {
    auth_user.require_permission(perm::CONTEST_REVIEW_ACTIVITY)?;
    find_contest(&state.db, contest_id).await?;
    let term = query.q.trim();
    if term.is_empty() {
        return Ok(Json(Vec::new()));
    }
    let found =
        account_activity::search_participants(&state.db, contest_id, &escape_like(term)).await?;
    Ok(Json(found))
}

#[utoipa::path(
    get,
    path = "/{user_id}",
    tag = "Contest Activity",
    operation_id = "getContestantActivity",
    summary = "One contestant's activity in a contest",
    description = "The contestant's sign-ins, failed sign-ins, sign-outs, address changes and revoked sessions (over the contest widened by an hour on each side, or every kept event with `scope=all`), their submissions and questions in the contest, and the review's flags on them. Each list holds at most its newest 2000 entries (`truncated` says when one was cut). A user who is not a participant is still shown, so an account that submitted and was then removed can be reviewed. Requires `contest:review_activity`.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("user_id" = i32, Path, description = "User ID"),
        ContestantActivityQuery,
    ),
    responses(
        (status = 200, description = "The contestant's activity", body = ContestantActivity),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest or user not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, query), fields(contest_id, user_id))]
pub async fn get_contestant_activity(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, user_id)): AppPath<(i32, i32)>,
    AppQuery(query): AppQuery<ContestantActivityQuery>,
) -> Result<Json<ContestantActivity>, AppError> {
    auth_user.require_permission(perm::CONTEST_REVIEW_ACTIVITY)?;
    let contest = find_contest(&state.db, contest_id).await?;
    let user = account_activity::people(&state.db, contest_id, &[user_id])
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| AppError::NotFound("User not found".into()))?;
    let window = Window::around(contest.start_time, contest.end_time);
    let scope = query.scope.unwrap_or_default();
    let events_window = match scope {
        ActivityScope::Contest => Some(window),
        ActivityScope::All => None,
    };

    let timeline =
        account_activity::timeline(&state.db, contest_id, user_id, events_window).await?;
    let mut review = account_activity::review(&state.db, contest_id, window).await?;
    let flags = review.flags.remove(&user_id).unwrap_or_default();
    let others: BTreeSet<i32> = flags
        .iter()
        .flat_map(|f| f.people().iter().copied())
        .collect();
    let others: Vec<i32> = others.into_iter().collect();
    let people = account_activity::people(&state.db, contest_id, &others).await?;

    Ok(Json(ContestantActivity {
        contest_id,
        user,
        window_from: window.from,
        window_to: window.to,
        events: timeline.events,
        submissions: timeline.submissions,
        questions: timeline.questions,
        truncated: timeline.truncated,
        flags,
        people,
    }))
}
