//! Telling the pages of running contests that a problem they show changed.
//!
//! What a contestant reads of a problem is its row, its samples and its
//! attachments. Every write to one of them moves the problem's `updated_at`
//! and then calls [`problem_changed`]: an open page hears the event, reads the
//! problem again, and reads the samples and figures again only when that
//! instant moved.

use chrono::{DateTime, Utc};
use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QuerySelect};

use crate::entity::{contest, contest_problem, problem};
use crate::state::AppState;
use crate::utils::contest::{ContestPhase, phase_sql, phase_sql_label};
use crate::utils::soft_delete::SoftDeletable;

/// Moves problem `problem_id`'s `updated_at` to `now`, for a change to a part
/// of it kept in another table.
pub(crate) async fn touch<C: ConnectionTrait>(
    db: &C,
    problem_id: i32,
    now: DateTime<Utc>,
) -> Result<(), DbErr> {
    problem::Entity::update_many()
        .col_expr(problem::Column::UpdatedAt, Expr::value(now))
        .filter(problem::Column::Id.eq(problem_id))
        .exec(db)
        .await?;
    Ok(())
}

/// Tells every running contest that holds problem `problem_id` that it
/// changed, once the change has committed. One query and one event per
/// contest; only a running one, since before the start no contestant's page
/// shows the problem. A failure to find them is logged: the change stands,
/// and a page still reads it the next time it is opened or shown.
pub(crate) async fn problem_changed(state: &AppState, problem_id: i32) {
    if !state.live.switched_on() {
        return;
    }
    let running = contest::Entity::find_active()
        .select_only()
        .column(contest::Column::Id)
        .filter(
            contest::Column::Id.in_subquery(
                sea_orm::sea_query::Query::select()
                    .column(contest_problem::Column::ContestId)
                    .from(contest_problem::Entity)
                    .and_where(contest_problem::Column::ProblemId.eq(problem_id))
                    .to_owned(),
            ),
        )
        .filter(Expr::cust(format!(
            "{} = '{}'",
            phase_sql("contest", "NOW()"),
            phase_sql_label(ContestPhase::Running),
        )))
        .into_tuple::<i32>()
        .all(&state.db)
        .await;
    match running {
        Ok(ids) => ids
            .into_iter()
            .for_each(|contest_id| state.live.contest_changed(contest_id)),
        Err(error) => {
            tracing::warn!(%error, problem_id, "Could not tell contests that a problem changed");
        }
    }
}
