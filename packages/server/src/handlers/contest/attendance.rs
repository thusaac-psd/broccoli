//! Which participants have not turned up at their machines: staff walk to
//! their seats as a contest starts.

use axum::Json;
use axum::extract::State;
use broccoli_server_sdk::permissions as perm;
use sea_orm::{DbBackend, FromQueryResult, Statement};
use tracing::instrument;

use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::path::AppPath;
use crate::models::contest::{SEAT_PLAN_MAX, walking_order};
use crate::models::contest_attendance::*;
use crate::services::account_activity::WINDOW_MARGIN_MINUTES;
use crate::state::AppState;
use crate::utils::contest::find_contest;

/// The most absent participants one read names; `absent_count` counts all.
const MAX_ABSENT: usize = 200;

/// The most absent participants one read sorts: a whole roster, whose placed
/// participants are read first, so the ones named are the first in walking
/// order. SQL has no natural order to cut by.
const MAX_SORTED: i64 = SEAT_PLAN_MAX as i64;

/// The contest's participants, with whether each has been signed in since
/// `$2`: a page open in a browser takes a new refresh token every few
/// minutes, and signing out deletes the session with its tokens.
const PRESENCE: &str = r#"
WITH presence AS (
    SELECT cu.user_id, cu.room, cu.seat,
           EXISTS (SELECT 1 FROM refresh_tokens t
                   WHERE t.user_id = cu.user_id AND t.created_at >= $2) AS present
    FROM contest_user cu
    WHERE cu.contest_id = $1 AND cu.disqualified_at IS NULL
)
"#;

#[derive(Debug, FromQueryResult)]
struct Counts {
    participants: i64,
    absent: i64,
}

#[utoipa::path(
    get,
    path = "/{id}/attendance",
    tag = "Contests",
    operation_id = "getContestAttendance",
    summary = "Who has not signed in to a contest",
    description = "Participants with no session in use since an hour before the contest starts, ordered by room and seat in natural order (`A2` before `A10`), at most 200 of them named. A disqualified participant is not counted. Requires `contest:manage` or `contest:assist`.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 200, description = "The contest's attendance", body = ContestAttendance),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user))]
pub async fn get_contest_attendance(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
) -> Result<Json<ContestAttendance>, AppError> {
    auth_user.require_any_permission(&[perm::CONTEST_MANAGE, perm::CONTEST_ASSIST])?;
    let contest = find_contest(&state.db, contest_id).await?;
    let since = contest.start_time - chrono::Duration::minutes(WINDOW_MARGIN_MINUTES);

    let counts = Counts::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!(
            "{PRESENCE} SELECT count(*) AS participants, \
                    count(*) FILTER (WHERE NOT present) AS absent FROM presence"
        ),
        [contest_id.into(), since.into()],
    ))
    .one(&state.db)
    .await?
    .ok_or_else(|| AppError::Internal("the attendance count returned no row".into()))?;

    let mut absent = AbsentParticipant::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!(
            r#"{PRESENCE} SELECT u.id AS user_id, u.username, u.display_name, a.room, a.seat
               FROM presence a JOIN "user" u ON u.id = a.user_id
               WHERE NOT a.present
               ORDER BY (a.room IS NULL AND a.seat IS NULL), u.username
               LIMIT $3"#
        ),
        [contest_id.into(), since.into(), MAX_SORTED.into()],
    ))
    .all(&state.db)
    .await?;
    absent.sort_by(|a, b| {
        walking_order(
            (a.room.as_deref(), a.seat.as_deref(), &a.username),
            (b.room.as_deref(), b.seat.as_deref(), &b.username),
        )
    });
    absent.truncate(MAX_ABSENT);

    Ok(Json(ContestAttendance {
        since,
        participants: counts.participants,
        absent_count: counts.absent,
        absent,
    }))
}
