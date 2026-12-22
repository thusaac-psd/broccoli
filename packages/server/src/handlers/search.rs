//! What the staff search matches: names, handed over whole, so a client
//! finds typos, pinyin and initials as they are typed without asking again.

use axum::Json;
use axum::extract::State;
use broccoli_api_types::search::{
    LabelledProblem, NamedContestant, NamedRecord, NamedUser, SearchIndex,
};
use broccoli_server_sdk::permissions as perm;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use serde::Deserialize;
use tracing::instrument;

// visibility-bypass-audited: each list is read only for a permission that
// reads every record in it (`contest:manage`, `problem:create`/`problem:edit`,
// `user:manage`/`submission:view_all`), and holds names alone.
use crate::entity::{contest, contest_problem, contest_user, problem, user};
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::query::AppQuery;
use crate::state::AppState;
use crate::utils::soft_delete::SoftDeletable;

/// The most records one list holds, so a site that kept every year's accounts
/// answers with a bounded read.
const MAX_NAMES: u64 = 20_000;

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SearchIndexQuery {
    /// The contest whose contestants to list; none when unset.
    #[param(example = 1)]
    pub contest_id: Option<i32>,
}

/// `rows`, read newest first with one more than a list holds, cut to that;
/// sets `truncated` when it had more.
fn bounded<R, T>(mut rows: Vec<R>, truncated: &mut bool, name: impl Fn(R) -> T) -> Vec<T> {
    if rows.len() as u64 > MAX_NAMES {
        rows.truncate(MAX_NAMES as usize);
        *truncated = true;
    }
    rows.into_iter().map(name).collect()
}

#[utoipa::path(
    get,
    path = "/index",
    tag = "Search",
    operation_id = "getSearchIndex",
    summary = "List the names the staff search matches",
    description = "Returns the names of the records the caller may look up, for a client that matches them itself: every contest and each contest's labelled problems with `contest:manage`, the problem library with `problem:create` or `problem:edit`, the users with `user:manage` or `submission:view_all`, and, with `contest:manage`, the contestants of `contest_id` with their seats. A list the caller may not read is empty; one of them is required. Each list holds at most its 20,000 newest records.",
    params(SearchIndexQuery),
    responses(
        (status = 200, description = "The names", body = SearchIndex),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user))]
pub async fn get_search_index(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppQuery(query): AppQuery<SearchIndexQuery>,
) -> Result<Json<SearchIndex>, AppError> {
    auth_user.require_any_permission(&[
        perm::CONTEST_MANAGE,
        perm::PROBLEM_CREATE,
        perm::PROBLEM_EDIT,
        perm::USER_MANAGE,
        perm::SUBMISSION_VIEW_ALL,
    ])?;
    let has = |any: &[&str]| any.iter().any(|p| auth_user.has_permission(p));
    let db = &state.db;
    let mut index = SearchIndex::default();
    let mut truncated = false;

    if has(&[perm::CONTEST_MANAGE]) {
        let contests: Vec<(i32, String)> = contest::Entity::find_active()
            .select_only()
            .columns([contest::Column::Id, contest::Column::Title])
            .order_by_desc(contest::Column::Id)
            .limit(MAX_NAMES + 1)
            .into_tuple()
            .all(db)
            .await?;
        index.contests = bounded(contests, &mut truncated, |(id, title)| NamedRecord {
            id,
            title,
        });
        let labelled: Vec<(i32, i32, String, String)> = contest_problem::Entity::find()
            .inner_join(contest::Entity)
            .inner_join(problem::Entity)
            .filter(contest::Entity::deleted_at().is_null())
            .filter(problem::Entity::deleted_at().is_null())
            .select_only()
            .columns([
                contest_problem::Column::ContestId,
                contest_problem::Column::ProblemId,
                contest_problem::Column::Label,
            ])
            .column(problem::Column::Title)
            .order_by_desc(contest_problem::Column::ContestId)
            .order_by_asc(contest_problem::Column::Position)
            .limit(MAX_NAMES + 1)
            .into_tuple()
            .all(db)
            .await?;
        index.contest_problems = bounded(
            labelled,
            &mut truncated,
            |(contest_id, problem_id, label, title)| LabelledProblem {
                contest_id,
                problem_id,
                label,
                title,
            },
        );
        if let Some(contest_id) = query.contest_id {
            let people = contest_user::Entity::find()
                .filter(contest_user::Column::ContestId.eq(contest_id))
                .find_also_related(user::Entity)
                .order_by_desc(contest_user::Column::UserId)
                .limit(MAX_NAMES + 1)
                .all(db)
                .await?;
            index.contestants = bounded(people, &mut truncated, |(seated, person)| {
                let (username, display_name) = person
                    .map(|p| (p.username, p.display_name))
                    .unwrap_or_default();
                NamedContestant {
                    id: seated.user_id,
                    username,
                    display_name,
                    room: seated.room,
                    seat: seated.seat,
                    machine: seated.machine,
                    organization: seated.organization,
                    short_name: seated.short_name,
                    members: seated.members.0,
                }
            });
        }
    }
    if has(&[perm::PROBLEM_CREATE, perm::PROBLEM_EDIT]) {
        let problems: Vec<(i32, String)> = problem::Entity::find_active()
            .select_only()
            .columns([problem::Column::Id, problem::Column::Title])
            .order_by_desc(problem::Column::Id)
            .limit(MAX_NAMES + 1)
            .into_tuple()
            .all(db)
            .await?;
        index.problems = bounded(problems, &mut truncated, |(id, title)| NamedRecord {
            id,
            title,
        });
    }
    if has(&[perm::USER_MANAGE, perm::SUBMISSION_VIEW_ALL]) {
        let users: Vec<(i32, String, String)> = user::Entity::find()
            .filter(user::Column::DeletedAt.is_null())
            .select_only()
            .columns([
                user::Column::Id,
                user::Column::Username,
                user::Column::DisplayName,
            ])
            .order_by_desc(user::Column::Id)
            .limit(MAX_NAMES + 1)
            .into_tuple()
            .all(db)
            .await?;
        index.users = bounded(users, &mut truncated, |(id, username, display_name)| {
            NamedUser {
                id,
                username,
                display_name,
            }
        });
    }
    index.truncated = truncated;
    Ok(Json(index))
}
