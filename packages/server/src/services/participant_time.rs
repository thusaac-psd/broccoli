//! Each contestant's own time in a contest: a late start, extra time and
//! pauses of their own (`broccoli_types::ParticipantTime`). Every change goes
//! through [`adjust`], which checks it against the contest's phase and the
//! contestant's activity, writes it, and logs it in
//! `contest_time_adjustment`, all in the caller's transaction.
//!
//! Locks: the caller holds the contest row `FOR UPDATE`; [`adjust`] then
//! locks the contestants' rows `FOR UPDATE` in user id order. A submission or
//! code run in flight reads its contestant's row `FOR SHARE` after the
//! contest row (`utils::contest::lock_participant_window`), so it either
//! commits before a change and the change sees it, or waits and checks its
//! window against the change.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use sea_orm::prelude::Expr;
use sea_orm::*;

use crate::entity::{
    code_run, contest, contest_participant_pause, contest_time_adjustment, contest_user, submission,
};
use crate::error::AppError;
use crate::models::contest::{
    MAX_EXTRA_SECONDS, MAX_START_OFFSET_SECONDS, TIME_ADJUSTMENT_MAX_PARTICIPANTS,
    TIME_ADJUSTMENT_REASON_MAX_CHARS, TimeAdjustmentKind, TimeChange,
};
use crate::utils::contest::{ContestPhase, contest_phase, ends_at, participant_clock, to_ms};

/// What [`adjust`] did: how many contestants it moved, and every named
/// contestant's row as it left it, in user id order.
pub struct Adjusted {
    pub changed: usize,
    pub rows: Vec<contest_user::Model>,
}

/// Applies `change` to the contestants `user_ids` of `contest` (the row the
/// caller locked `FOR UPDATE` in `txn`) at `now`, as `actor`, logging why.
///
/// Every named contestant must be registered, and the whole change applies
/// or none of it. With one contestant named, a pause of one already paused,
/// a resume of one who is not, or a pause outside their own time is refused;
/// with several, those are skipped, so "pause the room" and "resume everyone"
/// do what they say. Nothing but a resume changes once the contest has ended
/// for everyone: it would reopen it.
pub async fn adjust(
    txn: &common::db::DatabaseTransaction,
    contest: &contest::Model,
    user_ids: &[i32],
    change: TimeChange,
    reason: &str,
    actor: i32,
    now: DateTime<Utc>,
) -> Result<Adjusted, AppError> {
    let reason = reason.trim();
    if reason.chars().count() > TIME_ADJUSTMENT_REASON_MAX_CHARS {
        return Err(AppError::Validation(format!(
            "reason must be at most {TIME_ADJUSTMENT_REASON_MAX_CHARS} characters"
        )));
    }
    let ids: BTreeSet<i32> = user_ids.iter().copied().collect();
    if ids.is_empty() {
        return Err(AppError::Validation("Name at least one participant".into()));
    }
    if ids.len() > TIME_ADJUSTMENT_MAX_PARTICIPANTS {
        return Err(AppError::Validation(format!(
            "At most {TIME_ADJUSTMENT_MAX_PARTICIPANTS} participants per change"
        )));
    }
    validate_amount(change)?;
    let now = to_ms(now);
    if change != TimeChange::Resume
        && matches!(
            contest_phase(contest, now),
            ContestPhase::Ended | ContestPhase::Deactivated
        )
    {
        return Err(AppError::TimeAdjustmentAfterEnd);
    }

    let rows = lock_rows(txn, contest.id, &ids).await?;
    let single = rows.len() == 1;
    let mut log: Vec<(i32, TimeAdjustmentKind, Option<i32>, Option<i32>)> = Vec::new();

    match change {
        TimeChange::SetLateStart { seconds } => {
            let ends = ends_at(contest, now);
            if now >= ends
                || contest.start_time + chrono::Duration::seconds(i64::from(seconds)) >= ends
            {
                return Err(AppError::TimeAdjustmentAfterEnd);
            }
            let moved: Vec<&contest_user::Model> = rows
                .iter()
                .filter(|r| r.start_offset_seconds != seconds)
                .collect();
            let moved_ids: Vec<i32> = moved.iter().map(|r| r.user_id).collect();
            if !moved_ids.is_empty() {
                // A late start places every result of the contestant on
                // their clock, so it changes only before they have any: a
                // submission or code run made before a new start would count
                // at a negative time, and one near the end would fall past it.
                if has_activity(txn, contest.id, &moved_ids).await? {
                    return Err(AppError::StartOffsetAfterActivity);
                }
                contest_user::Entity::update_many()
                    .col_expr(
                        contest_user::Column::StartOffsetSeconds,
                        Expr::value(seconds),
                    )
                    .filter(contest_user::Column::ContestId.eq(contest.id))
                    .filter(contest_user::Column::UserId.is_in(moved_ids))
                    .exec(txn)
                    .await?;
            }
            for r in moved {
                log.push((
                    r.user_id,
                    TimeAdjustmentKind::LateStart,
                    Some(r.start_offset_seconds),
                    Some(seconds),
                ));
            }
        }
        TimeChange::AddExtraTime { seconds } | TimeChange::SetExtraTime { seconds } => {
            let mut by_value: std::collections::BTreeMap<i32, Vec<i32>> = Default::default();
            for r in &rows {
                let after = match change {
                    TimeChange::AddExtraTime { .. } => {
                        let after =
                            std::cmp::Ord::max(i64::from(r.extra_seconds) + i64::from(seconds), 0);
                        if after > i64::from(MAX_EXTRA_SECONDS) {
                            return Err(AppError::Validation(format!(
                                "Extra time can be at most {MAX_EXTRA_SECONDS} seconds"
                            )));
                        }
                        after as i32
                    }
                    _ => seconds,
                };
                if after != r.extra_seconds {
                    by_value.entry(after).or_default().push(r.user_id);
                    log.push((
                        r.user_id,
                        TimeAdjustmentKind::ExtraTime,
                        Some(r.extra_seconds),
                        Some(after),
                    ));
                }
            }
            for (after, users) in by_value {
                contest_user::Entity::update_many()
                    .col_expr(contest_user::Column::ExtraSeconds, Expr::value(after))
                    .filter(contest_user::Column::ContestId.eq(contest.id))
                    .filter(contest_user::Column::UserId.is_in(users))
                    .exec(txn)
                    .await?;
            }
        }
        TimeChange::Pause => {
            let now_ms = now.timestamp_millis();
            let mut new_pauses = Vec::new();
            for r in &rows {
                if r.pauses.0.iter().any(|p| p.ended_ms.is_none()) {
                    if single {
                        return Err(AppError::ParticipantAlreadyPaused);
                    }
                    continue;
                }
                let clock = participant_clock(contest, &r.time());
                if now_ms < clock.start_ms || now_ms >= clock.end_at_ms(now_ms) {
                    if single {
                        return Err(AppError::ParticipantNotRunning);
                    }
                    continue;
                }
                // A contestant's pauses never overlap: one starts no earlier
                // than their last one ended, even when this server's clock
                // reads a moment behind the one that resumed it.
                let last_end = r.pauses.0.iter().filter_map(|p| p.ended_ms).max();
                let started_ms = last_end.map_or(now_ms, |end| std::cmp::Ord::max(end, now_ms));
                new_pauses.push(contest_participant_pause::ActiveModel {
                    contest_id: Set(contest.id),
                    user_id: Set(r.user_id),
                    started_at: Set(from_ms(started_ms)),
                    ended_at: Set(None),
                    paused_by: Set(Some(actor)),
                    resumed_by: Set(None),
                    reason: Set(reason.to_owned()),
                    ..Default::default()
                });
                log.push((r.user_id, TimeAdjustmentKind::Pause, None, None));
            }
            if !new_pauses.is_empty() {
                contest_participant_pause::Entity::insert_many(new_pauses)
                    .exec(txn)
                    .await?;
            }
        }
        TimeChange::Resume => {
            let paused: Vec<i32> = rows
                .iter()
                .filter(|r| r.pauses.0.iter().any(|p| p.ended_ms.is_none()))
                .map(|r| r.user_id)
                .collect();
            if paused.is_empty() && single {
                return Err(AppError::ParticipantNotPaused);
            }
            if !paused.is_empty() {
                // `GREATEST` keeps a pause from ending before it began when
                // this server's clock reads behind the one that paused it.
                contest_participant_pause::Entity::update_many()
                    .col_expr(
                        contest_participant_pause::Column::EndedAt,
                        Expr::cust_with_values("GREATEST($1, started_at)", [now]),
                    )
                    .col_expr(
                        contest_participant_pause::Column::ResumedBy,
                        Expr::value(actor),
                    )
                    .filter(contest_participant_pause::Column::ContestId.eq(contest.id))
                    .filter(contest_participant_pause::Column::UserId.is_in(paused.clone()))
                    .filter(contest_participant_pause::Column::EndedAt.is_null())
                    .exec(txn)
                    .await?;
            }
            for user_id in paused {
                log.push((user_id, TimeAdjustmentKind::Resume, None, None));
            }
        }
    }

    let changed = log.len();
    if changed > 0 {
        contest_time_adjustment::Entity::insert_many(log.into_iter().map(
            |(user_id, kind, before, after)| contest_time_adjustment::ActiveModel {
                contest_id: Set(contest.id),
                user_id: Set(user_id),
                kind: Set(kind.as_str().to_owned()),
                before_seconds: Set(before),
                after_seconds: Set(after),
                reason: Set(reason.to_owned()),
                actor_id: Set(Some(actor)),
                created_at: Set(now),
                ..Default::default()
            },
        ))
        .exec(txn)
        .await?;
        // The contest's state digest reads `updated_at`, so every view
        // cached from the contest turns over with the change.
        crate::utils::contest::touch_contest(txn, contest.id, now).await?;
    }
    let rows = if changed > 0 {
        contest_user::Entity::find()
            .filter(contest_user::Column::ContestId.eq(contest.id))
            .filter(contest_user::Column::UserId.is_in(ids.iter().copied()))
            .order_by_asc(contest_user::Column::UserId)
            .all(txn)
            .await?
    } else {
        rows
    };
    Ok(Adjusted { changed, rows })
}

/// The amount `change` names is in range.
fn validate_amount(change: TimeChange) -> Result<(), AppError> {
    match change {
        TimeChange::SetLateStart { seconds }
            if !(0..=MAX_START_OFFSET_SECONDS).contains(&seconds) =>
        {
            Err(AppError::Validation(format!(
                "A late start must be between 0 and {MAX_START_OFFSET_SECONDS} seconds"
            )))
        }
        TimeChange::SetExtraTime { seconds } if !(0..=MAX_EXTRA_SECONDS).contains(&seconds) => {
            Err(AppError::Validation(format!(
                "Extra time must be between 0 and {MAX_EXTRA_SECONDS} seconds"
            )))
        }
        TimeChange::AddExtraTime { seconds }
            if seconds == 0 || seconds.unsigned_abs() > MAX_EXTRA_SECONDS.unsigned_abs() =>
        {
            Err(AppError::Validation(format!(
                "Add between 1 and {MAX_EXTRA_SECONDS} seconds, or take some back"
            )))
        }
        _ => Ok(()),
    }
}

/// The registrations of `ids` in `contest_id`, locked `FOR UPDATE` in user id
/// order; every id must be registered.
async fn lock_rows(
    txn: &common::db::DatabaseTransaction,
    contest_id: i32,
    ids: &BTreeSet<i32>,
) -> Result<Vec<contest_user::Model>, AppError> {
    let rows = contest_user::Entity::find()
        .filter(contest_user::Column::ContestId.eq(contest_id))
        .filter(contest_user::Column::UserId.is_in(ids.iter().copied()))
        .order_by_asc(contest_user::Column::UserId)
        .lock_exclusive()
        .all(txn)
        .await?;
    if rows.len() != ids.len() {
        let found: BTreeSet<i32> = rows.iter().map(|r| r.user_id).collect();
        let missing: Vec<String> = ids.difference(&found).map(i32::to_string).collect();
        return Err(AppError::NotFound(format!(
            "Not participants of this contest: {}",
            missing.join(", ")
        )));
    }
    Ok(rows)
}

/// Whether any of `user_ids` has submitted or run code in `contest_id`.
async fn has_activity(
    txn: &common::db::DatabaseTransaction,
    contest_id: i32,
    user_ids: &[i32],
) -> Result<bool, AppError> {
    let submitted = submission::Entity::find()
        .select_only()
        .column(submission::Column::Id)
        .filter(submission::Column::ContestId.eq(contest_id))
        .filter(submission::Column::UserId.is_in(user_ids.iter().copied()))
        .into_tuple::<i32>()
        .one(txn)
        .await?
        .is_some();
    if submitted {
        return Ok(true);
    }
    Ok(code_run::Entity::find()
        .select_only()
        .column(code_run::Column::Id)
        .filter(code_run::Column::ContestId.eq(contest_id))
        .filter(code_run::Column::UserId.is_in(user_ids.iter().copied()))
        .into_tuple::<i32>()
        .one(txn)
        .await?
        .is_some())
}

fn from_ms(ms: i64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp_millis(ms).unwrap_or_default()
}
