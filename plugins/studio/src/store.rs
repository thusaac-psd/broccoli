//! The show and its log in the plugin's tables (`schema`).

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::show::{Move, Shot, Show};

/// A show as read, with when and by whom it last changed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stored {
    #[serde(flatten)]
    pub show: Show,
    /// Epoch milliseconds; absent while nothing was ever moved.
    pub changed_at_ms: Option<i64>,
    pub changed_by: Option<String>,
}

#[derive(Deserialize)]
struct Row {
    version: i64,
    program: Shot,
    preview: Shot,
    previous: Option<Shot>,
    held: bool,
    pinned_run: Option<i64>,
    changed_at_ms: i64,
    changed_by: String,
}

impl From<Row> for Stored {
    fn from(row: Row) -> Self {
        Self {
            show: Show {
                version: row.version,
                program: row.program,
                preview: row.preview,
                previous: row.previous,
                held: row.held,
                pinned_run: row.pinned_run,
            },
            changed_at_ms: Some(row.changed_at_ms),
            changed_by: Some(row.changed_by),
        }
    }
}

const COLUMNS: &str = "version, program, preview, previous, held, pinned_run, \
     (extract(epoch FROM changed_at) * 1000)::bigint AS changed_at_ms, changed_by";

/// `contest_id`'s show; the blank one while nothing was ever moved.
pub fn read(host: &Host, contest_id: i32) -> Result<Stored, SdkError> {
    let row: Option<Row> = host.db.query_one_with_args(
        &format!("SELECT {COLUMNS} FROM studio_show WHERE contest_id = $1"),
        &[Value::from(contest_id)],
    )?;
    Ok(row.map(Stored::from).unwrap_or_else(|| Stored {
        show: Show::default(),
        changed_at_ms: None,
        changed_by: None,
    }))
}

/// Who makes a move.
pub struct Mover<'a> {
    pub user_id: Option<i32>,
    pub name: &'a str,
}

/// Makes `decide`'s move on `contest_id`'s show, read and written in one
/// transaction with the row locked, so two consoles' moves never interleave,
/// and logs it. `decide` answers the show after the move, or a refusal,
/// which leaves everything as it was.
pub fn make_move<R>(
    host: &Host,
    contest_id: i32,
    mv: &Move,
    by: Mover<'_>,
    decide: impl FnOnce(&Show) -> Result<Show, R>,
) -> Result<Result<Stored, R>, SdkError> {
    let txn = host.db.begin()?;
    let blank = serde_json::to_value(Shot::blank()).unwrap_or(Value::Null);
    txn.execute_with_args(
        "INSERT INTO studio_show \
           (contest_id, version, program, preview, previous, held, changed_at, changed_by) \
         VALUES ($1, 0, $2::jsonb, $2::jsonb, NULL, false, now(), '') \
         ON CONFLICT (contest_id) DO NOTHING",
        &[Value::from(contest_id), blank],
    )?;
    let row: Option<Row> = txn.query_one_with_args(
        &format!("SELECT {COLUMNS} FROM studio_show WHERE contest_id = $1 FOR UPDATE"),
        &[Value::from(contest_id)],
    )?;
    let current = row.map(|r| Stored::from(r).show).unwrap_or_default();
    let next = match decide(&current) {
        Ok(next) => next,
        Err(refused) => {
            txn.rollback()?;
            return Ok(Err(refused));
        }
    };
    let json = |shot: &Shot| serde_json::to_value(shot).unwrap_or(Value::Null);
    // A read answers SELECTs only: write, then read the row back.
    txn.execute_with_args(
        "UPDATE studio_show SET version = $2, program = $3::jsonb, preview = $4::jsonb, \
           previous = $5::jsonb, held = $6, changed_at = now(), changed_by = $7, \
           pinned_run = $8::bigint \
         WHERE contest_id = $1",
        &[
            Value::from(contest_id),
            Value::from(next.version),
            json(&next.program),
            json(&next.preview),
            next.previous.as_ref().map_or(Value::Null, json),
            Value::from(next.held),
            Value::from(by.name),
            next.pinned_run.map_or(Value::Null, Value::from),
        ],
    )?;
    let updated: Option<Row> = txn.query_one_with_args(
        &format!("SELECT {COLUMNS} FROM studio_show WHERE contest_id = $1"),
        &[Value::from(contest_id)],
    )?;
    let logged = match mv {
        Move::Preview(_) => Some(json(&next.preview)),
        Move::Take | Move::Undo => Some(json(&next.program)),
        Move::Hold(_) => None,
        Move::Pin(_) => None,
        Move::UpdateSlate { .. } => Some(json(&next.program)),
    };
    txn.execute_with_args(
        "INSERT INTO studio_show_log \
           (contest_id, version, action, shot, held, at, by_user, by_name) \
         VALUES ($1, $2, $3, $4::jsonb, $5, now(), $6, $7)",
        &[
            Value::from(contest_id),
            Value::from(next.version),
            Value::from(mv.action()),
            logged.unwrap_or(Value::Null),
            Value::from(next.held),
            by.user_id.map_or(Value::Null, Value::from),
            Value::from(by.name),
        ],
    )?;
    txn.commit()?;
    Ok(Ok(updated.map(Stored::from).unwrap_or(Stored {
        show: next,
        changed_at_ms: None,
        changed_by: Some(by.name.to_owned()),
    })))
}

/// One logged move.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub id: i64,
    pub version: i64,
    pub action: String,
    pub shot: Option<Shot>,
    pub held: bool,
    /// Epoch milliseconds.
    pub at_ms: i64,
    pub by: String,
}

/// The `limit` latest moves on `contest_id`'s show, newest first.
pub fn log(host: &Host, contest_id: i32, limit: i64) -> Result<Vec<LogEntry>, SdkError> {
    host.db.query_with_args(
        "SELECT id, version, action, shot, held, \
                (extract(epoch FROM at) * 1000)::bigint AS at_ms, by_name AS by \
         FROM studio_show_log WHERE contest_id = $1 ORDER BY id DESC LIMIT $2",
        &[Value::from(contest_id), Value::from(limit)],
    )
}
