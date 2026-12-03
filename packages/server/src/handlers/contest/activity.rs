//! The contest activity review: what contest staff settle appeals and
//! integrity reports with (`services::account_activity`).
//!
//! Every route requires `contest:review_activity`, since it shows network
//! addresses and devices, and a contest that is not soft-deleted. It reads no
//! entity directly. Every account a request names must have taken part in the
//! contest (`require_took_part`), and the lists read only its participants.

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
use crate::models::shared::{PageWindow, escape_like};
use crate::services::account_activity::{self, ActivityUser, Overlap, TimelineFilter, Window};
use crate::state::AppState;
use crate::utils::contest::find_contest;

/// The people named by `ids`, in one lookup.
async fn named(
    state: &AppState,
    contest_id: i32,
    ids: BTreeSet<i32>,
) -> Result<Vec<ActivityUser>, AppError> {
    let ids: Vec<i32> = ids.into_iter().collect();
    account_activity::people(&state.db, contest_id, &ids).await
}

/// Not found unless every account `ids` names took part in the contest, so
/// the review never reads an account the contest has nothing to do with.
async fn require_took_part(state: &AppState, contest_id: i32, ids: &[i32]) -> Result<(), AppError> {
    if account_activity::all_took_part(&state.db, contest_id, ids).await? {
        Ok(())
    } else {
        Err(AppError::NotFound("User not found".into()))
    }
}

fn events_window(scope: Option<ActivityScope>, window: Window) -> Option<Window> {
    match scope.unwrap_or_default() {
        ActivityScope::Contest => Some(window),
        ActivityScope::All => None,
    }
}

#[utoipa::path(
    get,
    path = "/",
    tag = "Contest Activity",
    operation_id = "getContestActivitySummary",
    summary = "Size up a contest's activity review",
    description = "How many participants carry each kind of lead (two sessions active at once from different addresses, an address shared by a small group, failed sign-ins, a session ended by refresh-token reuse) and how many addresses were shared, over the contest widened by an hour on each side. The lists page through `/flagged` and `/addresses`. Requires `contest:review_activity`.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 200, description = "The summary", body = ContestActivitySummary),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(contest_id))]
pub async fn get_contest_activity_summary(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
) -> Result<Json<ContestActivitySummary>, AppError> {
    auth_user.require_permission(perm::CONTEST_REVIEW_ACTIVITY)?;
    let contest = find_contest(&state.db, contest_id).await?;
    let window = Window::around(contest.start_time, contest.end_time);
    let review = account_activity::review(&state.db, contest_id, window, None).await?;
    let participant_count = account_activity::participant_count(&state.db, contest_id).await?;

    let mut flag_counts = FlagCounts::default();
    for flags in review.flags.values() {
        let has = |kind: FlagKindFilter| flags.iter().any(|f| kind.matches(f));
        flag_counts.concurrent_addresses += u64::from(has(FlagKindFilter::ConcurrentAddresses));
        flag_counts.shared_address += u64::from(has(FlagKindFilter::SharedAddress));
        flag_counts.failed_sign_ins += u64::from(has(FlagKindFilter::FailedSignIns));
        flag_counts.session_revoked += u64::from(has(FlagKindFilter::SessionRevoked));
    }
    let networks = review
        .shared_addresses
        .iter()
        .filter(|a| a.shared_network)
        .count() as u64;
    Ok(Json(ContestActivitySummary {
        contest_id,
        window_from: window.from,
        window_to: window.to,
        participant_count,
        flagged_count: review.flags.len() as u64,
        flag_counts,
        shared_address_count: review.shared_addresses.len() as u64 - networks,
        shared_network_count: networks,
        small_group_max: account_activity::SMALL_GROUP_MAX,
    }))
}

#[utoipa::path(
    get,
    path = "/flagged",
    tag = "Contest Activity",
    operation_id = "listContestActivityFlagged",
    summary = "Page through the participants with leads",
    description = "The participants the review has leads on, those with the most serious lead first, optionally only those with a lead of one `kind`. Requires `contest:review_activity`.",
    params(("id" = i32, Path, description = "Contest ID"), FlaggedQuery),
    responses(
        (status = 200, description = "One page", body = FlaggedPage),
        (status = 400, description = "Invalid page (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, query), fields(contest_id))]
pub async fn list_contest_activity_flagged(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppQuery(query): AppQuery<FlaggedQuery>,
) -> Result<Json<FlaggedPage>, AppError> {
    auth_user.require_permission(perm::CONTEST_REVIEW_ACTIVITY)?;
    let page = PageWindow::new(query.page, query.per_page)?;
    let contest = find_contest(&state.db, contest_id).await?;
    let window = Window::around(contest.start_time, contest.end_time);
    let review = account_activity::review(&state.db, contest_id, window, None).await?;

    let mut flagged: Vec<FlaggedParticipant> = review
        .flags
        .into_iter()
        .filter(|(_, flags)| {
            query
                .kind
                .is_none_or(|k| flags.iter().any(|f| k.matches(f)))
        })
        .map(|(user_id, flags)| FlaggedParticipant { user_id, flags })
        .collect();
    flagged.sort_by_key(|p| (p.flags.first().map(|f| f.rank()), p.user_id));
    let total = flagged.len() as u64;
    let page = page.within(total);
    let data: Vec<FlaggedParticipant> = flagged
        .into_iter()
        .skip(page.offset() as usize)
        .take(page.limit() as usize)
        .collect();
    let people = named(
        &state,
        contest_id,
        data.iter()
            .flat_map(|p| {
                std::iter::once(p.user_id)
                    .chain(p.flags.iter().flat_map(|f| f.people().iter().copied()))
            })
            .collect(),
    )
    .await?;
    Ok(Json(FlaggedPage {
        data,
        pagination: page.pagination(total),
        people,
    }))
}

#[utoipa::path(
    get,
    path = "/addresses",
    tag = "Contest Activity",
    operation_id = "listContestActivityAddresses",
    summary = "Page through the addresses participants shared",
    description = "Addresses more than one participant used, the most participants first: the small groups the review flags, or with `networks=true` those more than `small_group_max` participants used, such as a venue's. Each names its first participants and counts the rest. Requires `contest:review_activity`.",
    params(("id" = i32, Path, description = "Contest ID"), SharedAddressQuery),
    responses(
        (status = 200, description = "One page", body = SharedAddressPage),
        (status = 400, description = "Invalid page (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, query), fields(contest_id))]
pub async fn list_contest_activity_addresses(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppQuery(query): AppQuery<SharedAddressQuery>,
) -> Result<Json<SharedAddressPage>, AppError> {
    auth_user.require_permission(perm::CONTEST_REVIEW_ACTIVITY)?;
    let page = PageWindow::new(query.page, query.per_page)?;
    let contest = find_contest(&state.db, contest_id).await?;
    let window = Window::around(contest.start_time, contest.end_time);
    let review = account_activity::review(&state.db, contest_id, window, None).await?;
    let networks = query.networks.unwrap_or(false);
    let matching: Vec<_> = review
        .shared_addresses
        .into_iter()
        .filter(|a| a.shared_network == networks)
        .collect();
    let total = matching.len() as u64;
    let page = page.within(total);
    let data: Vec<_> = matching
        .into_iter()
        .skip(page.offset() as usize)
        .take(page.limit() as usize)
        .collect();
    let people = named(
        &state,
        contest_id,
        data.iter()
            .flat_map(|a| a.user_ids.iter().copied())
            .collect(),
    )
    .await?;
    Ok(Json(SharedAddressPage {
        data,
        pagination: page.pagination(total),
        people,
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
    summary = "One contestant around a contest",
    description = "The contestant, the review's leads on them and their devices: each sign-in session with account events in the span (the contest widened by an hour on each side, or every kept event with `scope=all`) or submissions to the contest. Their timeline pages through `/timeline`. A user who is not a participant is still shown, so an account that submitted and was then removed can be reviewed. Requires `contest:review_activity`.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("user_id" = i32, Path, description = "User ID"),
        ContestantActivityQuery,
    ),
    responses(
        (status = 200, description = "The contestant", body = ContestantActivity),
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
    require_took_part(&state, contest_id, &[user_id]).await?;
    let user = account_activity::people(&state.db, contest_id, &[user_id])
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| AppError::NotFound("User not found".into()))?;
    let window = Window::around(contest.start_time, contest.end_time);

    let mut review = account_activity::review(&state.db, contest_id, window, Some(user_id)).await?;
    let flags = review.flags.remove(&user_id).unwrap_or_default();
    let people = named(
        &state,
        contest_id,
        flags
            .iter()
            .flat_map(|f| f.people().iter().copied())
            .collect(),
    )
    .await?;
    let devices = account_activity::devices(
        &state.db,
        contest_id,
        user_id,
        events_window(query.scope, window),
    )
    .await?;

    Ok(Json(ContestantActivity {
        contest_id,
        user,
        window_from: window.from,
        window_to: window.to,
        flags,
        people,
        devices,
    }))
}

/// Largest timeline page; the export pages through at this size.
const TIMELINE_MAX_PER_PAGE: u64 = 500;
const TIMELINE_DEFAULT_PER_PAGE: u64 = 100;

#[utoipa::path(
    get,
    path = "/timeline",
    tag = "Contest Activity",
    operation_id = "getContestActivityTimeline",
    summary = "Page through a contestant's timeline",
    description = "The contestant's account events (over the contest widened by an hour on each side, or every kept event with `scope=all`), submissions and questions in the contest, oldest first, merged with a second contestant's when `with` is given. `access`, `submissions` and `questions` choose the kinds, `address` narrows to one address. `around` returns the page holding the first entry at or after that time and says where it is (`focus_index`). Requires `contest:review_activity`.",
    params(("id" = i32, Path, description = "Contest ID"), TimelineQuery),
    responses(
        (status = 200, description = "One page", body = TimelinePageResponse),
        (status = 400, description = "Invalid page (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, query), fields(contest_id))]
pub async fn get_contest_activity_timeline(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppQuery(query): AppQuery<TimelineQuery>,
) -> Result<Json<TimelinePageResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_REVIEW_ACTIVITY)?;
    let contest = find_contest(&state.db, contest_id).await?;
    let window = Window::around(contest.start_time, contest.end_time);
    let mut users = vec![query.user];
    if let Some(with) = query.with.filter(|&w| w != query.user) {
        users.push(with);
    }
    require_took_part(&state, contest_id, &users).await?;
    let filter = TimelineFilter {
        users,
        events: events_window(query.scope, window),
        access: query.access.unwrap_or(true),
        submissions: query.submissions.unwrap_or(true),
        questions: query.questions.unwrap_or(true),
        address: query.address.filter(|a| !a.is_empty()),
    };
    let per_page = query
        .per_page
        .unwrap_or(TIMELINE_DEFAULT_PER_PAGE)
        .clamp(1, TIMELINE_MAX_PER_PAGE);
    let (requested, focus) = match query.around {
        Some(at) => {
            let index =
                account_activity::timeline_index_of(&state.db, contest_id, &filter, at).await?;
            (Some(index / per_page + 1), Some(index))
        }
        None => (query.page, None),
    };
    let page = PageWindow::with_bounds(
        requested,
        Some(per_page),
        TIMELINE_DEFAULT_PER_PAGE,
        TIMELINE_MAX_PER_PAGE,
    )?;
    let result = account_activity::timeline_page(
        &state.db,
        contest_id,
        &filter,
        page.offset(),
        page.limit(),
    )
    .await?;
    // A page (or an `around`) past the last entry lands on the last page,
    // marking none.
    if result.entries.is_empty() && page.offset() >= result.total && result.total > 0 {
        let page = page.within(result.total);
        let result = account_activity::timeline_page(
            &state.db,
            contest_id,
            &filter,
            page.offset(),
            page.limit(),
        )
        .await?;
        return Ok(Json(TimelinePageResponse {
            focus_index: None,
            data: result.entries,
            pagination: page.pagination(result.total),
            previous_at: result.previous_at,
        }));
    }
    let focus_index = focus
        .map(|index| (index - page.offset()) as usize)
        .filter(|&i| i < result.entries.len());
    Ok(Json(TimelinePageResponse {
        data: result.entries,
        pagination: page.pagination(result.total),
        previous_at: result.previous_at,
        focus_index,
    }))
}

#[utoipa::path(
    get,
    path = "/overlap",
    tag = "Contest Activity",
    operation_id = "getContestActivityOverlap",
    summary = "What two contestants have in common",
    description = "The addresses both were seen at and the problems both solved, with each one's first accepted submission, the closest first. Requires `contest:review_activity`.",
    params(("id" = i32, Path, description = "Contest ID"), OverlapQuery),
    responses(
        (status = 200, description = "The overlap", body = Overlap),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, query), fields(contest_id))]
pub async fn get_contest_activity_overlap(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppQuery(query): AppQuery<OverlapQuery>,
) -> Result<Json<Overlap>, AppError> {
    auth_user.require_permission(perm::CONTEST_REVIEW_ACTIVITY)?;
    if query.first == query.second {
        return Err(AppError::Validation(
            "first and second must be two different contestants".into(),
        ));
    }
    let contest = find_contest(&state.db, contest_id).await?;
    require_took_part(&state, contest_id, &[query.first, query.second]).await?;
    let window = Window::around(contest.start_time, contest.end_time);
    let overlap = account_activity::overlap(
        &state.db,
        contest_id,
        query.first,
        query.second,
        events_window(query.scope, window),
    )
    .await?;
    Ok(Json(overlap))
}

/// Largest page of an address's participants.
const ADDRESS_PEOPLE_MAX_PER_PAGE: u64 = 100;

#[utoipa::path(
    get,
    path = "/address",
    tag = "Contest Activity",
    operation_id = "listContestActivityAddressPeople",
    summary = "Page through the participants seen at one address",
    description = "Every participant seen at `address` (a sign-in, an address change or a submission) over the contest widened by an hour on each side, by username. Requires `contest:review_activity`.",
    params(("id" = i32, Path, description = "Contest ID"), AddressPeopleQuery),
    responses(
        (status = 200, description = "One page", body = AddressPeoplePage),
        (status = 400, description = "Invalid page (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, query), fields(contest_id))]
pub async fn list_contest_activity_address_people(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppQuery(query): AppQuery<AddressPeopleQuery>,
) -> Result<Json<AddressPeoplePage>, AppError> {
    auth_user.require_permission(perm::CONTEST_REVIEW_ACTIVITY)?;
    let page = PageWindow::with_bounds(
        query.page,
        query.per_page,
        PageWindow::DEFAULT_PER_PAGE,
        ADDRESS_PEOPLE_MAX_PER_PAGE,
    )?;
    let contest = find_contest(&state.db, contest_id).await?;
    let window = Window::around(contest.start_time, contest.end_time);
    let (data, total) = account_activity::address_people(
        &state.db,
        contest_id,
        window,
        &query.address,
        page.offset(),
        page.limit(),
    )
    .await?;
    Ok(Json(AddressPeoplePage {
        data,
        pagination: page.pagination(total),
    }))
}
