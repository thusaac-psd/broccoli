//! Batch changes to a contest's participants: enrol, unenrol, seat or move
//! many at once, previewed before they are made and undone later.
//!
//! [`run`] resolves who a change reaches (usernames, user ids or the roster
//! search), works out what it does to each of them, and, unless it is a
//! preview, makes it in a bounded number of statements and records it in
//! `participant_batch` with the change that reverses it. [`undo_plan`] reads
//! that recorded reverse change back as a plan for [`run`], so an undo is
//! previewed and checked exactly like the change it reverses.
//!
//! Locks: a caller that applies a change holds the contest row first
//! (`find_contest_for_update`); [`run`] then locks the participants' rows
//! `FOR UPDATE` in user id order, the order `services::participant_time`
//! takes them in. A preview takes no row locks.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use sea_orm::*;
use serde::{Deserialize, Serialize};

use crate::entity::{contest_user, participant_batch, user};
use crate::error::AppError;
use crate::models::contest::{
    PARTICIPANT_BATCH_MAX, ParticipantBatchAction, ParticipantBatchChange, ParticipantBatchKept,
    ParticipantBatchKeptReason, ParticipantBatchResponse, ParticipantBatchSummary,
    ParticipantBatchTargets, ParticipantBatchUser, ParticipantPlacement,
};
use crate::models::shared::escape_like;

/// A participant as the reverse of an unenrolment puts them back.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RestoreRow {
    pub user_id: i32,
    pub registered_at: DateTime<Utc>,
    pub room: Option<String>,
    pub seat: Option<String>,
    pub machine: Option<String>,
    /// The team's members, profile and pictures, so an undo gives the team
    /// back whole.
    pub members: Vec<String>,
    pub organization: Option<String>,
    pub short_name: Option<String>,
    pub pronunciation: Option<String>,
    pub logo_hash: Option<String>,
    pub photo_hash: Option<String>,
}

/// Where the reverse of a seat change puts a participant back.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SeatBack {
    pub user_id: i32,
    pub room: Option<String>,
    pub seat: Option<String>,
}

/// The change that reverses a batch, as `participant_batch.undo` stores it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Stored {
    /// Reverses an enrolment.
    Unenroll { user_ids: Vec<i32> },
    /// Reverses an unenrolment: the rows as they were.
    Restore { rows: Vec<RestoreRow> },
    /// Reverses a seat or room change: where each one sat.
    Reseat { rows: Vec<SeatBack> },
}

/// What one batch does, for every participant it reaches.
enum Op {
    Enroll,
    Unenroll,
    SetSeat {
        room: Option<String>,
        seat: Option<String>,
    },
    MoveRoom {
        room: Option<String>,
    },
    Restore(HashMap<i32, RestoreRow>),
    Reseat(HashMap<i32, ParticipantPlacement>),
}

/// A batch to run: who it reaches and what it does.
pub struct Plan {
    targets: Resolve,
    op: Op,
    /// What staff asked for, recorded with the batch; `None` for an undo.
    action: Option<ParticipantBatchAction>,
    /// The batch this one undoes.
    undoes: Option<i64>,
}

enum Resolve {
    Request(ParticipantBatchTargets),
    Ids(Vec<i32>),
}

impl Plan {
    /// The batch staff asked for; `action` already normalized.
    pub fn requested(targets: ParticipantBatchTargets, action: ParticipantBatchAction) -> Self {
        let op = match &action {
            ParticipantBatchAction::Enroll => Op::Enroll,
            ParticipantBatchAction::Unenroll => Op::Unenroll,
            ParticipantBatchAction::SetSeat { room, seat } => Op::SetSeat {
                room: room.clone(),
                seat: seat.clone(),
            },
            ParticipantBatchAction::MoveRoom { room } => Op::MoveRoom { room: room.clone() },
        };
        Self {
            targets: Resolve::Request(targets),
            op,
            action: Some(action),
            undoes: None,
        }
    }

    fn reversing(stored: Stored, batch_id: i64) -> Self {
        let (ids, op) = match stored {
            Stored::Unenroll { user_ids } => (user_ids, Op::Unenroll),
            Stored::Restore { rows } => (
                rows.iter().map(|r| r.user_id).collect(),
                Op::Restore(rows.into_iter().map(|r| (r.user_id, r)).collect()),
            ),
            Stored::Reseat { rows } => (
                rows.iter().map(|r| r.user_id).collect(),
                Op::Reseat(
                    rows.into_iter()
                        .map(|r| {
                            (
                                r.user_id,
                                ParticipantPlacement {
                                    room: r.room,
                                    seat: r.seat,
                                },
                            )
                        })
                        .collect(),
                ),
            ),
        };
        Self {
            targets: Resolve::Ids(ids),
            op,
            action: None,
            undoes: Some(batch_id),
        }
    }
}

/// A user the batch reaches.
#[derive(Clone)]
struct Target {
    user_id: i32,
    username: String,
    display_name: String,
    deleted: bool,
}

impl Target {
    fn user(&self) -> ParticipantBatchUser {
        ParticipantBatchUser {
            user_id: self.user_id,
            username: self.username.clone(),
            display_name: self.display_name.clone(),
        }
    }
}

fn target_from_row(row: &QueryResult) -> Result<Target, DbErr> {
    Ok(Target {
        user_id: row.try_get("", "id")?,
        username: row.try_get("", "username")?,
        display_name: row.try_get("", "display_name")?,
        deleted: row.try_get("", "deleted")?,
    })
}

fn too_many() -> AppError {
    AppError::Validation(format!(
        "A batch reaches at most {PARTICIPANT_BATCH_MAX} participants"
    ))
}

/// Who `targets` names, in request order, each once, and the usernames or
/// ids that name no account.
async fn resolve(
    txn: &common::db::DatabaseTransaction,
    contest_id: i32,
    targets: &Resolve,
    enrolling: bool,
) -> Result<(Vec<Target>, Vec<String>), AppError> {
    const COLUMNS: &str = "u.id, u.username, u.display_name, u.deleted_at IS NOT NULL AS deleted";
    match targets {
        Resolve::Request(ParticipantBatchTargets::Usernames { usernames }) => {
            let mut seen = HashSet::new();
            let names: Vec<&str> = usernames
                .iter()
                .map(|u| u.trim())
                .filter(|u| !u.is_empty() && seen.insert(user::username_key(u)))
                .collect();
            if names.is_empty() {
                return Err(AppError::Validation(
                    "'usernames' must name at least one user".into(),
                ));
            }
            if names.len() > PARTICIPANT_BATCH_MAX {
                return Err(too_many());
            }
            let keys: Vec<String> = names.iter().map(|n| user::username_key(n)).collect();
            let found: HashMap<String, Target> = txn
                .query_all_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    format!(
                        "SELECT {COLUMNS}, {} AS key FROM \"user\" u \
                         WHERE u.deleted_at IS NULL AND {} = ANY($1)",
                        user::username_key_sql("u.username"),
                        user::username_key_sql("u.username"),
                    ),
                    [keys.into()],
                ))
                .await?
                .iter()
                .map(|row| Ok((row.try_get::<String>("", "key")?, target_from_row(row)?)))
                .collect::<Result<_, DbErr>>()?;
            let mut out = Vec::with_capacity(names.len());
            let mut missing = Vec::new();
            for name in names {
                match found.get(&user::username_key(name)) {
                    Some(t) => out.push(t.clone()),
                    None => missing.push(name.to_string()),
                }
            }
            Ok((out, missing))
        }
        Resolve::Request(ParticipantBatchTargets::UserIds { user_ids })
        | Resolve::Ids(user_ids) => {
            let mut seen = HashSet::new();
            let ids: Vec<i32> = user_ids
                .iter()
                .copied()
                .filter(|id| seen.insert(*id))
                .collect();
            if ids.is_empty() {
                return Err(AppError::Validation(
                    "'user_ids' must name at least one user".into(),
                ));
            }
            if ids.len() > PARTICIPANT_BATCH_MAX {
                return Err(too_many());
            }
            let found: HashMap<i32, Target> = txn
                .query_all_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    format!("SELECT {COLUMNS} FROM \"user\" u WHERE u.id = ANY($1)"),
                    [ids.clone().into()],
                ))
                .await?
                .iter()
                .map(|row| target_from_row(row).map(|t| (t.user_id, t)))
                .collect::<Result<_, DbErr>>()?;
            let mut out = Vec::with_capacity(ids.len());
            let mut missing = Vec::new();
            for id in ids {
                match found.get(&id) {
                    Some(t) => out.push(t.clone()),
                    None => missing.push(id.to_string()),
                }
            }
            Ok((out, missing))
        }
        Resolve::Request(ParticipantBatchTargets::Search { search, filters }) => {
            let term = escape_like(search.trim()).to_lowercase();
            let pattern = format!("%{term}%");
            let limit = i64::try_from(PARTICIPANT_BATCH_MAX + 1).unwrap_or(i64::MAX);
            let sql = if enrolling {
                if term.is_empty() {
                    return Err(AppError::Validation(
                        "Enrolling by search needs a search term".into(),
                    ));
                }
                format!(
                    "SELECT {COLUMNS} FROM \"user\" u \
                     WHERE u.deleted_at IS NULL \
                       AND (lower(u.username) LIKE $2 ESCAPE '\\' \
                            OR lower(u.display_name) LIKE $2 ESCAPE '\\') \
                     ORDER BY u.username, u.id LIMIT $3"
                )
            } else {
                format!(
                    "SELECT {COLUMNS} FROM contest_user cu JOIN \"user\" u ON u.id = cu.user_id \
                     WHERE cu.contest_id = $1 \
                       AND (lower(u.username) LIKE $2 ESCAPE '\\' \
                            OR lower(u.display_name) LIKE $2 ESCAPE '\\' \
                            OR lower(cu.room) LIKE $2 ESCAPE '\\' \
                            OR lower(cu.seat) LIKE $2 ESCAPE '\\' \
                            OR lower(cu.members::text) LIKE $2 ESCAPE '\\') \
                       {}{} \
                     ORDER BY cu.registered_at, cu.user_id LIMIT $3",
                    filters
                        .sql_conditions("cu")
                        .iter()
                        .map(|condition| format!("AND {condition} "))
                        .collect::<String>(),
                    if filters.room().is_some() {
                        "AND cu.room IS NOT DISTINCT FROM $4 "
                    } else {
                        ""
                    },
                )
            };
            let mut values: Vec<sea_orm::Value> =
                vec![contest_id.into(), pattern.into(), limit.into()];
            if let Some(room) = filters.room().filter(|_| !enrolling) {
                values.push(room.into());
            }
            let rows = txn
                .query_all_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    sql,
                    values,
                ))
                .await?;
            if rows.len() > PARTICIPANT_BATCH_MAX {
                return Err(too_many());
            }
            let out = rows
                .iter()
                .map(target_from_row)
                .collect::<Result<_, DbErr>>()?;
            Ok((out, Vec::new()))
        }
    }
}

/// Which of `user_ids` submitted or ran code in `contest_id`, or had their
/// own time changed there: removing them would erase their results or their
/// time log.
async fn active_in(
    txn: &common::db::DatabaseTransaction,
    contest_id: i32,
    user_ids: Vec<i32>,
) -> Result<HashSet<i32>, AppError> {
    if user_ids.is_empty() {
        return Ok(HashSet::new());
    }
    Ok(txn
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT user_id FROM submission WHERE contest_id = $1 AND user_id = ANY($2) \
             UNION SELECT user_id FROM code_run WHERE contest_id = $1 AND user_id = ANY($2) \
             UNION SELECT user_id FROM contest_time_adjustment \
                   WHERE contest_id = $1 AND user_id = ANY($2)",
            [contest_id.into(), user_ids.into()],
        ))
        .await?
        .iter()
        .map(|row| row.try_get::<i32>("", "user_id"))
        .collect::<Result<_, _>>()?)
}

fn placement(row: &contest_user::Model) -> ParticipantPlacement {
    ParticipantPlacement {
        room: row.room.clone(),
        seat: row.seat.clone(),
    }
}

/// Runs `plan` in `contest_id`: previews it with `dry_run`, otherwise makes
/// it and records it. The caller holds the contest row when it applies.
pub async fn run(
    txn: &common::db::DatabaseTransaction,
    contest_id: i32,
    plan: Plan,
    actor_id: i32,
    now: DateTime<Utc>,
    dry_run: bool,
) -> Result<ParticipantBatchResponse, AppError> {
    let enrolling = matches!(plan.op, Op::Enroll);
    let (targets, not_found) = resolve(txn, contest_id, &plan.targets, enrolling).await?;

    let ids: Vec<i32> = targets.iter().map(|t| t.user_id).collect();
    let mut rows = contest_user::Entity::find()
        .filter(contest_user::Column::ContestId.eq(contest_id))
        .filter(contest_user::Column::UserId.is_in(ids.iter().copied()))
        .order_by_asc(contest_user::Column::UserId);
    if !dry_run {
        rows = rows.lock_exclusive();
    }
    let rows: HashMap<i32, contest_user::Model> = rows
        .all(txn)
        .await?
        .into_iter()
        .map(|r| (r.user_id, r))
        .collect();

    let active = if matches!(plan.op, Op::Unenroll) {
        active_in(txn, contest_id, rows.keys().copied().collect()).await?
    } else {
        HashSet::new()
    };

    let mut changes = Vec::new();
    let mut unchanged = Vec::new();
    let mut kept = Vec::new();
    let keep = |t: &Target, reason| ParticipantBatchKept {
        user_id: t.user_id,
        username: t.username.clone(),
        display_name: t.display_name.clone(),
        reason,
    };
    let change = |t: &Target, before, after| ParticipantBatchChange {
        user_id: t.user_id,
        username: t.username.clone(),
        display_name: t.display_name.clone(),
        before,
        after,
    };

    for t in &targets {
        let row = rows.get(&t.user_id);
        match (&plan.op, row) {
            (Op::Enroll, Some(_)) => unchanged.push(t.user()),
            (Op::Enroll, None) if t.deleted => {
                kept.push(keep(t, ParticipantBatchKeptReason::AccountDeleted));
            }
            (Op::Enroll, None) => changes.push(change(
                t,
                None,
                Some(ParticipantPlacement {
                    room: None,
                    seat: None,
                }),
            )),
            (Op::Unenroll, None) => unchanged.push(t.user()),
            (Op::Unenroll, Some(r)) => {
                let own_time =
                    r.start_offset_seconds != 0 || r.extra_seconds != 0 || !r.pauses.0.is_empty();
                // A disqualification is a record the undo would not give
                // back, so a disqualified contestant stays.
                if own_time || r.disqualified_at.is_some() || active.contains(&t.user_id) {
                    kept.push(keep(t, ParticipantBatchKeptReason::HasActivity));
                } else {
                    changes.push(change(t, Some(placement(r)), None));
                }
            }
            (Op::Restore(_), Some(_)) => {
                kept.push(keep(t, ParticipantBatchKeptReason::AlreadyEnrolled));
            }
            (Op::Restore(back), None) => {
                let b = &back[&t.user_id];
                changes.push(change(
                    t,
                    None,
                    Some(ParticipantPlacement {
                        room: b.room.clone(),
                        seat: b.seat.clone(),
                    }),
                ));
            }
            (Op::SetSeat { .. } | Op::MoveRoom { .. } | Op::Reseat(_), None) => {
                kept.push(keep(t, ParticipantBatchKeptReason::NotEnrolled));
            }
            (Op::SetSeat { room, seat }, Some(r)) => {
                let after = ParticipantPlacement {
                    room: room.clone(),
                    seat: seat.clone(),
                };
                seat_change(t, r, after, &mut changes, &mut unchanged);
            }
            (Op::MoveRoom { room }, Some(r)) => {
                let after = ParticipantPlacement {
                    room: room.clone(),
                    seat: r.seat.clone(),
                };
                seat_change(t, r, after, &mut changes, &mut unchanged);
            }
            (Op::Reseat(back), Some(r)) => {
                let after = back[&t.user_id].clone();
                seat_change(t, r, after, &mut changes, &mut unchanged);
            }
        }
    }

    let mut batch_id = None;
    if !dry_run {
        if let Some(undoes) = plan.undoes {
            // Marks the batch undone first, so two undos of it cannot both
            // apply: the second waits on this row and then finds it undone.
            let marked = txn
                .execute_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "UPDATE participant_batch SET undone_by = -1 \
                     WHERE id = $1 AND contest_id = $2 AND undone_by IS NULL",
                    [undoes.into(), contest_id.into()],
                ))
                .await?;
            if marked.rows_affected() != 1 {
                return Err(AppError::Conflict("This batch was already undone".into()));
            }
        }
        if !changes.is_empty() || plan.undoes.is_some() {
            let undo = write(txn, contest_id, &plan.op, &changes, &rows, now).await?;
            let recorded = participant_batch::ActiveModel {
                contest_id: Set(contest_id),
                actor_id: Set(Some(actor_id)),
                action: Set(plan
                    .action
                    .as_ref()
                    .map(serde_json::to_value)
                    .transpose()
                    .map_err(|e| AppError::Internal(format!("batch action: {e}")))?),
                changed: Set(i32::try_from(changes.len()).unwrap_or(i32::MAX)),
                undo: Set(undo
                    .map(|u| serde_json::to_value(&u))
                    .transpose()
                    .map_err(|e| AppError::Internal(format!("batch undo: {e}")))?),
                undoes: Set(plan.undoes),
                undone_by: Set(None),
                created_at: Set(now),
                ..Default::default()
            }
            .insert(txn)
            .await?;
            if let Some(undoes) = plan.undoes {
                participant_batch::Entity::update_many()
                    .col_expr(
                        participant_batch::Column::UndoneBy,
                        sea_orm::prelude::Expr::value(recorded.id),
                    )
                    .filter(participant_batch::Column::Id.eq(undoes))
                    .exec(txn)
                    .await?;
            }
            batch_id = Some(recorded.id);
        }
    }

    Ok(ParticipantBatchResponse {
        applied: !dry_run,
        batch_id,
        changes,
        unchanged,
        kept,
        not_found,
    })
}

fn seat_change(
    t: &Target,
    row: &contest_user::Model,
    after: ParticipantPlacement,
    changes: &mut Vec<ParticipantBatchChange>,
    unchanged: &mut Vec<ParticipantBatchUser>,
) {
    let before = placement(row);
    if before == after {
        unchanged.push(t.user());
    } else {
        changes.push(ParticipantBatchChange {
            user_id: t.user_id,
            username: t.username.clone(),
            display_name: t.display_name.clone(),
            before: Some(before),
            after: Some(after),
        });
    }
}

/// Makes `changes` in one statement, and answers the change that reverses
/// it.
async fn write(
    txn: &common::db::DatabaseTransaction,
    contest_id: i32,
    op: &Op,
    changes: &[ParticipantBatchChange],
    rows: &HashMap<i32, contest_user::Model>,
    now: DateTime<Utc>,
) -> Result<Option<Stored>, AppError> {
    if changes.is_empty() {
        return Ok(None);
    }
    let ids: Vec<i32> = changes.iter().map(|c| c.user_id).collect();
    match op {
        Op::Enroll => {
            txn.execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO contest_user (contest_id, user_id, registered_at) \
                 SELECT $1, u, $2 FROM unnest($3::int[]) AS u \
                 ON CONFLICT (contest_id, user_id) DO NOTHING",
                [contest_id.into(), now.into(), ids.clone().into()],
            ))
            .await?;
            Ok(Some(Stored::Unenroll { user_ids: ids }))
        }
        Op::Restore(back) => {
            let restored: Vec<RestoreRow> = ids.iter().map(|id| back[id].clone()).collect();
            let json = serde_json::to_value(&restored)
                .map_err(|e| AppError::Internal(format!("batch restore: {e}")))?;
            txn.execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO contest_user \
                   (contest_id, user_id, registered_at, room, seat, machine, members, \
                    organization, short_name, pronunciation, logo_hash, photo_hash) \
                 SELECT $1, r.user_id, r.registered_at, r.room, r.seat, r.machine, r.members, \
                        r.organization, r.short_name, r.pronunciation, r.logo_hash, \
                        r.photo_hash \
                 FROM jsonb_to_recordset($2::jsonb) \
                      AS r(user_id int, registered_at timestamptz, room text, seat text, \
                           machine text, members jsonb, organization text, short_name text, \
                           pronunciation text, logo_hash text, photo_hash text) \
                 ON CONFLICT (contest_id, user_id) DO NOTHING",
                [contest_id.into(), json.into()],
            ))
            .await?;
            Ok(Some(Stored::Unenroll { user_ids: ids }))
        }
        Op::Unenroll => {
            let gone: Vec<RestoreRow> = ids
                .iter()
                .map(|id| {
                    let r = &rows[id];
                    RestoreRow {
                        user_id: *id,
                        registered_at: r.registered_at,
                        room: r.room.clone(),
                        seat: r.seat.clone(),
                        machine: r.machine.clone(),
                        members: r.members.0.clone(),
                        organization: r.organization.clone(),
                        short_name: r.short_name.clone(),
                        pronunciation: r.pronunciation.clone(),
                        logo_hash: r.logo_hash.clone(),
                        photo_hash: r.photo_hash.clone(),
                    }
                })
                .collect();
            txn.execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "DELETE FROM contest_user WHERE contest_id = $1 AND user_id = ANY($2)",
                [contest_id.into(), ids.into()],
            ))
            .await?;
            Ok(Some(Stored::Restore { rows: gone }))
        }
        Op::SetSeat { .. } | Op::MoveRoom { .. } | Op::Reseat(_) => {
            let plan = serde_json::Value::Array(
                changes
                    .iter()
                    .map(|c| {
                        let after = c.after.clone().unwrap_or(ParticipantPlacement {
                            room: None,
                            seat: None,
                        });
                        serde_json::json!({
                            "user_id": c.user_id,
                            "room": after.room,
                            "seat": after.seat,
                        })
                    })
                    .collect(),
            );
            txn.execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE contest_user cu SET room = p.room, seat = p.seat \
                 FROM jsonb_to_recordset($2::jsonb) AS p(user_id int, room text, seat text) \
                 WHERE cu.contest_id = $1 AND cu.user_id = p.user_id",
                [contest_id.into(), plan.into()],
            ))
            .await?;
            Ok(Some(Stored::Reseat {
                rows: changes
                    .iter()
                    .map(|c| {
                        let before = c.before.clone().unwrap_or(ParticipantPlacement {
                            room: None,
                            seat: None,
                        });
                        SeatBack {
                            user_id: c.user_id,
                            room: before.room,
                            seat: before.seat,
                        }
                    })
                    .collect(),
            }))
        }
    }
}

/// The plan that undoes batch `batch_id` of `contest_id`. Applying it marks
/// the batch undone in the same transaction, so a batch is undone once.
pub async fn undo_plan(
    txn: &common::db::DatabaseTransaction,
    contest_id: i32,
    batch_id: i64,
) -> Result<Plan, AppError> {
    let batch = participant_batch::Entity::find_by_id(batch_id)
        .filter(participant_batch::Column::ContestId.eq(contest_id))
        .one(txn)
        .await?
        .ok_or_else(|| AppError::NotFound("Batch not found".into()))?;
    if batch.undone_by.is_some() {
        return Err(AppError::Conflict("This batch was already undone".into()));
    }
    let Some(undo) = batch.undo else {
        return Err(AppError::Validation(
            "This batch changed nothing to undo".into(),
        ));
    };
    let stored: Stored = serde_json::from_value(undo).map_err(|e| {
        AppError::Internal(format!(
            "participant batch {batch_id} has an unreadable undo: {e}"
        ))
    })?;
    Ok(Plan::reversing(stored, batch_id))
}

/// A page of `contest_id`'s batches, newest first.
pub async fn list(
    db: &common::db::DatabaseConnection,
    contest_id: i32,
    offset: u64,
    limit: u64,
) -> Result<(Vec<ParticipantBatchSummary>, u64), AppError> {
    let select = participant_batch::Entity::find()
        .filter(participant_batch::Column::ContestId.eq(contest_id));
    let total = select.clone().count(db).await?;
    let batches = select
        .order_by_desc(participant_batch::Column::Id)
        .offset(Some(offset))
        .limit(Some(limit))
        .all(db)
        .await?;
    let actors: HashMap<i32, String> = user::Entity::find()
        .filter(user::Column::Id.is_in(batches.iter().filter_map(|b| b.actor_id)))
        .all(db)
        .await?
        .into_iter()
        .map(|u| (u.id, u.username))
        .collect();
    let mut data = Vec::with_capacity(batches.len());
    for b in batches {
        let action = b
            .action
            .map(serde_json::from_value::<ParticipantBatchAction>)
            .transpose()
            .map_err(|e| {
                AppError::Internal(format!(
                    "participant batch {} has an unreadable action: {e}",
                    b.id
                ))
            })?;
        data.push(ParticipantBatchSummary {
            id: b.id,
            action,
            changed: b.changed,
            actor_username: b.actor_id.and_then(|id| actors.get(&id).cloned()),
            undoes: b.undoes,
            undone_by: b.undone_by,
            can_undo: b.undo.is_some() && b.undone_by.is_none(),
            created_at: b.created_at,
        });
    }
    Ok((data, total))
}
