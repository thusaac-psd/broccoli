//! The show and its log in the plugin's tables (`schema`).

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::show::{self, Auto, Move, Note, Shot, Show};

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
    auto: Option<Auto>,
    on_air_at_ms: Option<i64>,
    manual_at_ms: Option<i64>,
    changed_at_ms: i64,
    changed_by: String,
    now_ms: i64,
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
                auto: row.auto.unwrap_or_default(),
                on_air_at_ms: row.on_air_at_ms,
                manual_at_ms: row.manual_at_ms,
            },
            changed_at_ms: Some(row.changed_at_ms),
            changed_by: Some(row.changed_by),
        }
    }
}

const COLUMNS: &str = "version, program, preview, previous, held, pinned_run, auto, \
     on_air_at_ms, manual_at_ms, \
     (extract(epoch FROM changed_at) * 1000)::bigint AS changed_at_ms, changed_by, \
     (extract(epoch FROM clock_timestamp()) * 1000)::bigint AS now_ms";

/// `contest_id`'s show as it stands now, and whether reading it found
/// auto-cut's driving console gone: the read stops auto-cut then (`stop_lapsed`)
/// and tells the pages, so every console hears it at once. The blank show
/// while nothing was ever moved.
pub fn read(host: &Host, contest_id: i32) -> Result<(Stored, bool), SdkError> {
    let row: Option<Row> = host.db.query_one_with_args(
        &format!("SELECT {COLUMNS} FROM studio_show WHERE contest_id = $1"),
        &[Value::from(contest_id)],
    )?;
    let Some(row) = row else {
        let blank = Stored {
            show: Show::default(),
            changed_at_ms: None,
            changed_by: None,
        };
        return Ok((blank, false));
    };
    let now_ms = row.now_ms;
    let mut stored = Stored::from(row);
    let (show, lapsed) = show::settle(&stored.show, now_ms);
    stored.show = show;
    Ok((stored, lapsed))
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
    decide: impl FnOnce(&Show, i64) -> Result<Show, R>,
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
    let Some(row) = row else {
        return Err(SdkError::Other("The show's row is missing".into()));
    };
    let now_ms = row.now_ms;
    let (current, lapsed) = show::settle(&Stored::from(row).show, now_ms);
    if lapsed {
        // The console went away before this move: the log says so before
        // the move, which writes auto-cut off with it.
        insert_log(
            &txn,
            contest_id,
            &current,
            "auto-lapsed",
            None,
            current.auto.last.as_ref(),
            (None, ""),
        )?;
    }
    let next = match decide(&current, now_ms) {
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
           pinned_run = $8::bigint, auto = $9::jsonb, on_air_at_ms = $10::bigint, \
           manual_at_ms = $11::bigint \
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
            serde_json::to_value(&next.auto).unwrap_or(Value::Null),
            next.on_air_at_ms.map_or(Value::Null, Value::from),
            next.manual_at_ms.map_or(Value::Null, Value::from),
        ],
    )?;
    let updated: Option<Row> = txn.query_one_with_args(
        &format!("SELECT {COLUMNS} FROM studio_show WHERE contest_id = $1"),
        &[Value::from(contest_id)],
    )?;
    let logged = match mv {
        Move::Preview(_) => Some(json(&next.preview)),
        Move::Take | Move::Undo | Move::AutoCut { .. } | Move::AutoReturn { .. } => {
            Some(json(&next.program))
        }
        Move::UpdateSlate { .. } | Move::ChatOff => Some(json(&next.program)),
        Move::Hold(_) | Move::Pin(_) | Move::AutoOn { .. } | Move::AutoOff | Move::AutoPause(_) => {
            None
        }
    };
    // Auto-cut's own moves say why; a move that turned it off says that.
    let note = match mv {
        Move::AutoCut { .. } | Move::AutoReturn { .. } => next.auto.last.as_ref(),
        _ if current.auto.driver.is_some() && next.auto.driver.is_none() => next.auto.last.as_ref(),
        _ => None,
    };
    let auto_name;
    let by_name = if matches!(mv, Move::AutoCut { .. } | Move::AutoReturn { .. }) {
        auto_name = format!("auto:{}", by.name);
        auto_name.as_str()
    } else {
        by.name
    };
    insert_log(
        &txn,
        contest_id,
        &next,
        mv.action(),
        logged,
        note,
        (by.user_id, by_name),
    )?;
    txn.commit()?;
    Ok(Ok(updated.map(Stored::from).unwrap_or(Stored {
        show: next,
        changed_at_ms: None,
        changed_by: Some(by.name.to_owned()),
    })))
}

/// Tells `contest_id`'s show that `console`, driving auto-cut, is still
/// there. False when it does not drive auto-cut, or went unheard so long
/// that auto-cut stopped. A beat is no move: the version stays, so it never
/// races a director's move.
pub fn beat(host: &Host, contest_id: i32, console: &str) -> Result<Kept, SdkError> {
    keep_auto(host, contest_id, Some(console))
}

/// Stops auto-cut on `contest_id`'s show if its driving console went
/// unheard; answers whether this call stopped it.
pub fn stop_lapsed(host: &Host, contest_id: i32) -> Result<bool, SdkError> {
    Ok(keep_auto(host, contest_id, None)?.lapsed)
}

/// What a beat or a lapse check did.
pub struct Kept {
    /// The console still drives auto-cut, and its beat is noted.
    pub driving: bool,
    /// Auto-cut's console was found gone, and auto-cut stopped: a move, so
    /// the version grows and the log says so.
    pub lapsed: bool,
}

/// Settles auto-cut on `contest_id`'s show, with the row locked: notes
/// `console`'s beat while it drives, or stops a lapsed auto-cut.
fn keep_auto(host: &Host, contest_id: i32, console: Option<&str>) -> Result<Kept, SdkError> {
    let txn = host.db.begin()?;
    let row: Option<Row> = txn.query_one_with_args(
        &format!("SELECT {COLUMNS} FROM studio_show WHERE contest_id = $1 FOR UPDATE"),
        &[Value::from(contest_id)],
    )?;
    let Some(row) = row else {
        txn.rollback()?;
        return Ok(Kept {
            driving: false,
            lapsed: false,
        });
    };
    let now_ms = row.now_ms;
    let (mut current, lapsed) = show::settle(&Stored::from(row).show, now_ms);
    let driving = match (current.auto.driver.as_mut(), console) {
        (Some(driver), Some(console)) if driver.console == console => {
            driver.beat_at_ms = now_ms;
            true
        }
        _ => false,
    };
    if lapsed {
        current.version += 1;
        insert_log(
            &txn,
            contest_id,
            &current,
            "auto-lapsed",
            None,
            current.auto.last.as_ref(),
            (None, ""),
        )?;
    }
    if lapsed || driving {
        txn.execute_with_args(
            "UPDATE studio_show SET auto = $2::jsonb, version = $3 WHERE contest_id = $1",
            &[
                Value::from(contest_id),
                serde_json::to_value(&current.auto).unwrap_or(Value::Null),
                Value::from(current.version),
            ],
        )?;
    }
    txn.commit()?;
    Ok(Kept { driving, lapsed })
}

/// Logs `action` on `show`, as it stands after the move.
fn insert_log(
    txn: &broccoli_server_sdk::Transaction,
    contest_id: i32,
    show: &Show,
    action: &str,
    shot: Option<Value>,
    note: Option<&Note>,
    (by_user, by_name): (Option<i32>, &str),
) -> Result<(), SdkError> {
    txn.execute_with_args(
        "INSERT INTO studio_show_log \
           (contest_id, version, action, shot, held, at, by_user, by_name, note) \
         VALUES ($1, $2, $3, $4::jsonb, $5, now(), $6::integer, $7, $8::jsonb)",
        &[
            Value::from(contest_id),
            Value::from(show.version),
            Value::from(action),
            shot.unwrap_or(Value::Null),
            Value::from(show.held),
            by_user.map_or(Value::Null, Value::from),
            Value::from(by_name),
            note.map_or(Value::Null, |n| {
                serde_json::to_value(n).unwrap_or(Value::Null)
            }),
        ],
    )?;
    Ok(())
}

/// One logged move, as the log export writes it: its time as UTC text.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportedMove {
    pub action: String,
    pub shot: Option<Shot>,
    pub held: bool,
    /// UTC, to the millisecond.
    pub at: String,
    pub by: String,
    pub note: Option<Note>,
}

/// The SQL that writes a timestamp column `column` as UTC text, to the
/// millisecond.
pub fn utc_text(column: &str) -> String {
    format!("to_char({column} AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"')")
}

/// Up to `limit` moves on `contest_id`'s show, oldest first.
pub fn export_log(host: &Host, contest_id: i32, limit: i64) -> Result<Vec<ExportedMove>, SdkError> {
    host.db.query_with_args(
        &format!(
            "SELECT action, shot, held, {} AS at, by_name AS by, note \
             FROM studio_show_log WHERE contest_id = $1 ORDER BY id LIMIT $2",
            utc_text("at")
        ),
        &[Value::from(contest_id), Value::from(limit)],
    )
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
    /// Auto-cut's reason for its move, or why it stopped.
    pub note: Option<Note>,
}

/// The `limit` latest moves on `contest_id`'s show, newest first.
pub fn log(host: &Host, contest_id: i32, limit: i64) -> Result<Vec<LogEntry>, SdkError> {
    host.db.query_with_args(
        "SELECT id, version, action, shot, held, \
                (extract(epoch FROM at) * 1000)::bigint AS at_ms, by_name AS by, note \
         FROM studio_show_log WHERE contest_id = $1 ORDER BY id DESC LIMIT $2",
        &[Value::from(contest_id), Value::from(limit)],
    )
}
