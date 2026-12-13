//! A contestant's disqualification: organizers take a contestant off their
//! contest's ranking and can put them back. Every change goes through
//! [`set`], which writes the contestant's row (`contest_user.disqualified_*`)
//! and logs it in `contest_disqualification`, in the caller's transaction.
//!
//! The host only keeps the state. A contest's type reads it from
//! `contest_user` with the roster it already reads and decides what it means
//! on its board: the shipped ones show a disqualified contestant, unranked
//! and marked, and count none of their results.
//!
//! Locks: the caller holds the contest row `FOR UPDATE`; [`set`] then locks
//! the contestants' rows `FOR UPDATE` in user id order, as
//! `services::participant_time` does.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use sea_orm::prelude::Expr;
use sea_orm::*;

use crate::entity::{contest_disqualification, contest_user};
use crate::error::AppError;
use crate::models::contest::{
    DISQUALIFICATION_MAX_PARTICIPANTS, DISQUALIFICATION_REASON_MAX_CHARS, DisqualificationAction,
};

/// What [`set`] did: how many contestants it moved, and every named
/// contestant's row as it left it, in user id order.
pub struct Disqualified {
    pub changed: usize,
    pub rows: Vec<contest_user::Model>,
}

/// The reason a change keeps: trimmed, present, and at most
/// [`DISQUALIFICATION_REASON_MAX_CHARS`] characters.
pub fn checked_reason(reason: &str) -> Result<&str, AppError> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(AppError::Validation("Give a reason".into()));
    }
    if reason.chars().count() > DISQUALIFICATION_REASON_MAX_CHARS {
        return Err(AppError::Validation(format!(
            "reason must be at most {DISQUALIFICATION_REASON_MAX_CHARS} characters"
        )));
    }
    Ok(reason)
}

/// Disqualifies (`disqualified`) or reinstates the contestants `user_ids` of
/// `contest_id` (whose row the caller locked `FOR UPDATE` in `txn`) at `now`,
/// as `actor`, logging why.
///
/// Every named contestant must be registered, and the whole change applies or
/// none of it. A contestant already in the state asked for is left as they
/// are and logs nothing, so a repeated call changes nothing; disqualifying one
/// already disqualified keeps their first reason.
pub async fn set(
    txn: &common::db::DatabaseTransaction,
    contest_id: i32,
    user_ids: &[i32],
    disqualified: bool,
    reason: &str,
    actor: i32,
    now: DateTime<Utc>,
) -> Result<Disqualified, AppError> {
    let reason = checked_reason(reason)?;
    let ids: BTreeSet<i32> = user_ids.iter().copied().collect();
    if ids.is_empty() {
        return Err(AppError::Validation("Name at least one participant".into()));
    }
    if ids.len() > DISQUALIFICATION_MAX_PARTICIPANTS {
        return Err(AppError::Validation(format!(
            "At most {DISQUALIFICATION_MAX_PARTICIPANTS} participants per change"
        )));
    }
    let rows = lock_rows(txn, contest_id, &ids).await?;
    let moved: Vec<i32> = rows
        .iter()
        .filter(|r| r.disqualified_at.is_some() != disqualified)
        .map(|r| r.user_id)
        .collect();
    if moved.is_empty() {
        return Ok(Disqualified { changed: 0, rows });
    }

    let update = contest_user::Entity::update_many();
    let update = if disqualified {
        update
            .col_expr(contest_user::Column::DisqualifiedAt, Expr::value(now))
            .col_expr(
                contest_user::Column::DisqualifiedReason,
                Expr::value(reason.to_owned()),
            )
            .col_expr(contest_user::Column::DisqualifiedBy, Expr::value(actor))
    } else {
        update
            .col_expr(
                contest_user::Column::DisqualifiedAt,
                Expr::value(Option::<DateTime<Utc>>::None),
            )
            .col_expr(
                contest_user::Column::DisqualifiedReason,
                Expr::value(Option::<String>::None),
            )
            .col_expr(
                contest_user::Column::DisqualifiedBy,
                Expr::value(Option::<i32>::None),
            )
    };
    update
        .filter(contest_user::Column::ContestId.eq(contest_id))
        .filter(contest_user::Column::UserId.is_in(moved.iter().copied()))
        .exec(txn)
        .await?;

    let action = DisqualificationAction::of(disqualified);
    contest_disqualification::Entity::insert_many(moved.iter().map(|&user_id| {
        contest_disqualification::ActiveModel {
            contest_id: Set(contest_id),
            user_id: Set(user_id),
            action: Set(action.as_str().to_owned()),
            reason: Set(reason.to_owned()),
            actor_id: Set(Some(actor)),
            created_at: Set(now),
            ..Default::default()
        }
    }))
    .exec(txn)
    .await?;
    // The contest's state digest reads `updated_at`, so every view cached
    // from the contest, its boards too, turns over with the change.
    crate::utils::contest::touch_contest(txn, contest_id, now).await?;

    let rows = contest_user::Entity::find()
        .filter(contest_user::Column::ContestId.eq(contest_id))
        .filter(contest_user::Column::UserId.is_in(ids.iter().copied()))
        .order_by_asc(contest_user::Column::UserId)
        .all(txn)
        .await?;
    Ok(Disqualified {
        changed: moved.len(),
        rows,
    })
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
