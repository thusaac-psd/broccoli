//! The questions waiting on a judge, across the active contests, for the
//! staff alerts (`services::ops_alerts`).
//!
//! A question waits when it is not resolved and nobody but its asker has
//! written in it last: it has no answer, or the asker followed up after the
//! latest answer. It has waited since the question, or since the asker's
//! first follow-up after that answer. Only contests between their activation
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

const WAITING_SQL: &str = r#"
WITH open_q AS (
    SELECT id, contest_id, author_id, created_at
    FROM clarification
    WHERE clarification_type = 'question' AND NOT resolved
),
answered AS (
    SELECT r.clarification_id, MAX(r.created_at) AS at
    FROM clarification_reply r
    JOIN open_q q ON q.id = r.clarification_id
    WHERE r.author_id <> q.author_id
    GROUP BY r.clarification_id
),
waiting AS (
    SELECT q.contest_id,
           CASE WHEN a.at IS NULL THEN q.created_at
                ELSE (SELECT MIN(f.created_at) FROM clarification_reply f
                      WHERE f.clarification_id = q.id
                        AND f.author_id = q.author_id
                        AND f.created_at > a.at)
           END AS since
    FROM open_q q
    LEFT JOIN answered a ON a.clarification_id = q.id
)
SELECT contest_id,
       COUNT(*)::bigint AS waiting,
       EXTRACT(EPOCH FROM (NOW() - MIN(since)))::float8 AS oldest_secs,
       MAX(since) AS newest_at
FROM waiting
WHERE since IS NOT NULL
GROUP BY contest_id
"#;

/// The questions waiting on a judge in the contests active at `now`.
pub async fn read<C: ConnectionTrait>(db: &C, now: DateTime<Utc>) -> Result<Waiting, DbErr> {
    let per_contest = db
        .query_all_raw(Statement::from_string(DbBackend::Postgres, WAITING_SQL))
        .await?
        .iter()
        .map(|row| ContestWaiting::from_query_result(row, ""))
        .collect::<Result<Vec<_>, _>>()?;
    if per_contest.is_empty() {
        return Ok(Waiting::default());
    }
    let active: Vec<i32> = contest::Entity::find_active()
        .filter(contest::Column::Id.is_in(per_contest.iter().map(|c| c.contest_id)))
        .all(db)
        .await?
        .into_iter()
        .filter(|c| contest_phase(c, now).is_active())
        .map(|c| c.id)
        .collect();
    Ok(combine(
        per_contest
            .into_iter()
            .filter(|c| active.contains(&c.contest_id)),
    ))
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
