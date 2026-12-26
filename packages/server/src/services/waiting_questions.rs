//! The threads waiting on a judge, across the active contests, for the staff
//! alerts (`services::ops_alerts`).
//!
//! A question waits when it is not resolved and nobody but its asker has
//! written in it last: it has no answer, or the asker followed up after the
//! latest answer. It has waited since the question, or since the asker's
//! first follow-up after that answer. A direct message waits the same way
//! once its recipient writes back: they are its asker, and the message
//! itself is the judges' first word. The desk's queue reads the same rule
//! (`needsAnswer` in the web app's `features/clarification/queue.ts`). Only contests between their activation
//! and deactivation count, so an old contest's forgotten question does not
//! alert forever.

use chrono::{DateTime, Utc};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, DbErr, FromQueryResult, QueryFilter, Statement,
};

use crate::entity::contest;
use crate::utils::contest::contest_phase;
use crate::utils::soft_delete::SoftDeletable;

/// One contest's waiting questions.
#[derive(Debug, Clone, PartialEq, FromQueryResult)]
struct ContestWaiting {
    contest_id: i32,
    waiting: i64,
    oldest_secs: f64,
    newest_at: DateTime<Utc>,
}

/// The waiting questions of every active contest together.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Waiting {
    pub count: u64,
    /// How long the question that has waited longest has waited.
    pub oldest_secs: Option<f64>,
    /// When the latest question (or follow-up) began to wait: a later one
    /// is news.
    pub newest_at: Option<DateTime<Utc>>,
    /// The contest, when every waiting question is in one.
    pub contest_id: Option<i32>,
}

/// Each waiting thread and since when it waits: `waiting`, for the
/// queries below to read.
macro_rules! waiting_cte {
    () => {
        r#"
WITH open_q AS (
    SELECT id, contest_id, clarification_type, problem_id, content, created_at,
           CASE WHEN clarification_type = 'direct_message'
                THEN recipient_id ELSE author_id END AS asker_id
    FROM clarification
    WHERE NOT resolved
      AND (clarification_type = 'question'
           OR (clarification_type = 'direct_message' AND recipient_id IS NOT NULL))
),
replied AS (
    SELECT r.clarification_id, MAX(r.created_at) AS at
    FROM clarification_reply r
    JOIN open_q q ON q.id = r.clarification_id
    WHERE r.author_id <> q.asker_id
    GROUP BY r.clarification_id
),
answered AS (
    SELECT q.id AS clarification_id,
           COALESCE(r.at, CASE WHEN q.clarification_type = 'direct_message'
                               THEN q.created_at END) AS at
    FROM open_q q
    LEFT JOIN replied r ON r.clarification_id = q.id
),
waiting AS (
    SELECT q.id, q.contest_id, q.clarification_type, q.asker_id, q.problem_id, q.content,
           a.at AS answered_at,
           CASE WHEN a.at IS NULL THEN q.created_at
                ELSE (SELECT MIN(f.created_at) FROM clarification_reply f
                      WHERE f.clarification_id = q.id
                        AND f.author_id = q.asker_id
                        AND f.created_at > a.at)
           END AS since
    FROM open_q q
    JOIN answered a ON a.clarification_id = q.id
)
"#
    };
}

/// What waits in each contest on judge `$1`, or on any judge when it is null:
/// one assigned to problems of a contest is not told of the questions about
/// its others, as `services::judge_scope` leaves them off their desk.
const WAITING_SQL: &str = concat!(
    waiting_cte!(),
    r#"
SELECT contest_id,
       COUNT(*)::bigint AS waiting,
       EXTRACT(EPOCH FROM (NOW() - MIN(since)))::float8 AS oldest_secs,
       MAX(since) AS newest_at
FROM waiting w
WHERE since IS NOT NULL
  AND ($1::int IS NULL
       OR w.clarification_type <> 'question'
       OR w.problem_id IS NULL
       OR NOT EXISTS (SELECT 1 FROM contest_problem_judge j
                      WHERE j.contest_id = w.contest_id AND j.user_id = $1)
       OR EXISTS (SELECT 1 FROM contest_problem_judge j
                  WHERE j.contest_id = w.contest_id AND j.user_id = $1
                    AND j.problem_id = w.problem_id))
GROUP BY contest_id
"#
);

/// The waiting questions that began to wait after `$1` (every one when it
/// is null), latest first, with what the asker wrote last.
const ARRIVED_SQL: &str = concat!(
    waiting_cte!(),
    r#"
SELECT w.id, w.contest_id, w.since,
       (w.answered_at IS NOT NULL) AS follow_up,
       COALESCE((SELECT f.content FROM clarification_reply f
                 WHERE w.answered_at IS NOT NULL
                   AND f.clarification_id = w.id
                   AND f.author_id = w.asker_id
                   AND f.created_at > w.answered_at
                 ORDER BY f.created_at DESC, f.id DESC LIMIT 1),
                w.content) AS text,
       u.username, u.display_name,
       cp.label AS problem_label, p.title AS problem_title
FROM waiting w
JOIN "user" u ON u.id = w.asker_id
LEFT JOIN contest_problem cp
       ON cp.contest_id = w.contest_id AND cp.problem_id = w.problem_id
LEFT JOIN problem p ON p.id = w.problem_id
WHERE w.since IS NOT NULL AND ($1::timestamptz IS NULL OR w.since > $1)
ORDER BY w.since DESC, w.id DESC
"#
);

/// A thread that began to wait: a question asked, or followed up after an
/// answer, or a judge's message written back to.
#[derive(Debug, Clone, PartialEq, FromQueryResult)]
pub struct Arrived {
    pub id: i32,
    pub contest_id: i32,
    pub since: DateTime<Utc>,
    /// Whether the asker wrote again after an answer.
    pub follow_up: bool,
    /// The question, or the asker's latest follow-up.
    pub text: String,
    pub username: String,
    pub display_name: String,
    pub problem_label: Option<String>,
    pub problem_title: Option<String>,
}

/// The questions waiting in the contests active at `now` on `judge`, or on
/// any judge when it is `None`.
pub async fn read<C: ConnectionTrait>(
    db: &C,
    now: DateTime<Utc>,
    judge: Option<i32>,
) -> Result<Waiting, DbErr> {
    let per_contest = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            WAITING_SQL,
            [judge.into()],
        ))
        .await?
        .iter()
        .map(|row| ContestWaiting::from_query_result(row, ""))
        .collect::<Result<Vec<_>, _>>()?;
    if per_contest.is_empty() {
        return Ok(Waiting::default());
    }
    let active = active(db, now, per_contest.iter().map(|c| c.contest_id)).await?;
    Ok(combine(
        per_contest
            .into_iter()
            .filter(|c| active.contains(&c.contest_id)),
    ))
}

/// The questions in the contests active at `now` that began to wait after
/// `after` (every waiting one when `None`), latest first.
pub async fn arrived<C: ConnectionTrait>(
    db: &C,
    now: DateTime<Utc>,
    after: Option<DateTime<Utc>>,
) -> Result<Vec<Arrived>, DbErr> {
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            ARRIVED_SQL,
            [after.into()],
        ))
        .await?
        .iter()
        .map(|row| Arrived::from_query_result(row, ""))
        .collect::<Result<Vec<_>, _>>()?;
    if rows.is_empty() {
        return Ok(rows);
    }
    let active = active(db, now, rows.iter().map(|q| q.contest_id)).await?;
    Ok(rows
        .into_iter()
        .filter(|q| active.contains(&q.contest_id))
        .collect())
}

/// Which of `ids` name contests active at `now`.
async fn active<C: ConnectionTrait>(
    db: &C,
    now: DateTime<Utc>,
    ids: impl IntoIterator<Item = i32>,
) -> Result<Vec<i32>, DbErr> {
    Ok(contest::Entity::find_active()
        .filter(contest::Column::Id.is_in(ids))
        .all(db)
        .await?
        .into_iter()
        .filter(|c| contest_phase(c, now).is_active())
        .map(|c| c.id)
        .collect())
}

fn combine(contests: impl IntoIterator<Item = ContestWaiting>) -> Waiting {
    let mut total = Waiting::default();
    let mut contest_ids = Vec::new();
    for c in contests {
        total.count += u64::try_from(c.waiting).unwrap_or(0);
        total.oldest_secs = Some(
            total
                .oldest_secs
                .map_or(c.oldest_secs, |s| s.max(c.oldest_secs)),
        );
        total.newest_at = Some(total.newest_at.map_or(c.newest_at, |t| t.max(c.newest_at)));
        contest_ids.push(c.contest_id);
    }
    if let [only] = contest_ids[..] {
        total.contest_id = Some(only);
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(secs, 0).unwrap()
    }

    #[test]
    fn contests_add_up_and_one_contest_is_named() {
        let one = ContestWaiting {
            contest_id: 7,
            waiting: 2,
            oldest_secs: 90.0,
            newest_at: at(100),
        };
        let total = combine([one.clone()]);
        assert_eq!(total.count, 2);
        assert_eq!(total.contest_id, Some(7));

        let total = combine([
            one,
            ContestWaiting {
                contest_id: 8,
                waiting: 3,
                oldest_secs: 400.0,
                newest_at: at(50),
            },
        ]);
        assert_eq!(
            total,
            Waiting {
                count: 5,
                oldest_secs: Some(400.0),
                newest_at: Some(at(100)),
                contest_id: None,
            }
        );
        assert_eq!(combine([]), Waiting::default());
    }
}
