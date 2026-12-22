//! A contest's slates in the plugin's tables (`schema`): each slate's latest
//! version, and the versions before it that the show may still name.

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::slate::Slate;

/// The most slates a contest keeps.
pub const SLATES_MAX: i64 = 100;
/// How many of a slate's latest versions are kept besides those the show
/// names: enough for a director's preview to outlive a few quick saves.
pub const KEPT: i64 = 10;

/// One slate as listed: what the console and the editor pick from.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "SlateSummary"))]
pub struct Summary {
    pub id: i64,
    pub name: String,
    pub version: i64,
    /// Epoch milliseconds.
    pub changed_at_ms: i64,
    pub changed_by: String,
    /// The broadcast pictures it draws, by hash.
    pub pictures: Vec<String>,
}

/// One slate at one version.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "StoredSlate"))]
pub struct Stored {
    pub id: i64,
    pub name: String,
    pub version: i64,
    pub slate: Slate,
}

#[derive(Deserialize)]
struct Row {
    id: i64,
    name: String,
    version: i64,
    body: Slate,
    changed_at_ms: i64,
    changed_by: String,
}

const COLUMNS: &str = "id, name, version, body, \
     (extract(epoch FROM changed_at) * 1000)::bigint AS changed_at_ms, changed_by";

/// `contest_id`'s slates, oldest first. A stored slate that does not parse
/// fails the read: it is never listed as something else.
pub fn list(host: &Host, contest_id: i32) -> Result<Vec<Summary>, SdkError> {
    let rows: Vec<Row> = host.db.query_with_args(
        &format!("SELECT {COLUMNS} FROM studio_slate WHERE contest_id = $1 ORDER BY id"),
        &[Value::from(contest_id)],
    )?;
    Ok(rows
        .into_iter()
        .map(|row| Summary {
            pictures: row.body.pictures(),
            id: row.id,
            name: row.name,
            version: row.version,
            changed_at_ms: row.changed_at_ms,
            changed_by: row.changed_by,
        })
        .collect())
}

/// Slate `id` of `contest_id`, at `version` or its latest.
pub fn read(
    host: &Host,
    contest_id: i32,
    id: i64,
    version: Option<i64>,
) -> Result<Option<Stored>, SdkError> {
    #[derive(Deserialize)]
    struct At {
        id: i64,
        name: String,
        version: i64,
        body: Slate,
    }
    let row: Option<At> = match version {
        None => host.db.query_one_with_args(
            "SELECT id, name, version, body FROM studio_slate \
             WHERE contest_id = $1 AND id = $2",
            &[Value::from(contest_id), Value::from(id)],
        )?,
        Some(version) => host.db.query_one_with_args(
            "SELECT s.id, s.name, v.version, v.body \
             FROM studio_slate s JOIN studio_slate_version v ON v.slate_id = s.id \
             WHERE s.contest_id = $1 AND s.id = $2 AND v.version = $3",
            &[
                Value::from(contest_id),
                Value::from(id),
                Value::from(version),
            ],
        )?,
    };
    Ok(row.map(|r| Stored {
        id: r.id,
        name: r.name,
        version: r.version,
        slate: r.body,
    }))
}

/// Why a write is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The contest holds [`SLATES_MAX`] slates.
    Full,
    /// No such slate in the contest.
    Missing,
    /// Saved since the version the editor read; this one it is at.
    Changed(i64),
}

/// Adds a slate to `contest_id`, already checked, at version 1.
pub fn create(
    host: &Host,
    contest_id: i32,
    name: &str,
    slate: &Slate,
    by: &str,
) -> Result<Result<Stored, Refused>, SdkError> {
    #[derive(Deserialize)]
    struct Count {
        n: i64,
    }
    #[derive(Deserialize)]
    struct Id {
        id: i64,
    }
    let txn = host.db.begin()?;
    // Serialises creates in one contest, so the count holds.
    txn.execute_with_args(
        "SELECT pg_advisory_xact_lock(hashtext('studio_slate'), $1::int)",
        &[Value::from(contest_id)],
    )?;
    let count: Option<Count> = txn.query_one_with_args(
        "SELECT count(*)::bigint AS n FROM studio_slate WHERE contest_id = $1",
        &[Value::from(contest_id)],
    )?;
    if count.map_or(0, |c| c.n) >= SLATES_MAX {
        txn.rollback()?;
        return Ok(Err(Refused::Full));
    }
    // The host wraps a query in a SELECT, so an insert can't answer its id
    // with RETURNING: take the id first.
    let id: Option<Id> =
        txn.query_one("SELECT nextval(pg_get_serial_sequence('studio_slate', 'id')) AS id")?;
    let id = id
        .map(|i| i.id)
        .ok_or_else(|| SdkError::Other("No slate id".into()))?;
    let body = serde_json::to_value(slate)?;
    txn.execute_with_args(
        "INSERT INTO studio_slate (id, contest_id, name, version, body, changed_at, changed_by) \
         VALUES ($1, $2, $3, 1, $4::jsonb, now(), $5)",
        &[
            Value::from(id),
            Value::from(contest_id),
            Value::from(name),
            body.clone(),
            Value::from(by),
        ],
    )?;
    txn.execute_with_args(
        "INSERT INTO studio_slate_version (slate_id, version, body) VALUES ($1, 1, $2::jsonb)",
        &[Value::from(id), body],
    )?;
    txn.commit()?;
    Ok(Ok(Stored {
        id,
        name: name.to_owned(),
        version: 1,
        slate: slate.clone(),
    }))
}

/// Saves `slate` (already checked) and `name` over slate `id` as read at
/// `expected`, as its next version, and drops the versions neither kept
/// nor named by the show.
pub fn save(
    host: &Host,
    contest_id: i32,
    id: i64,
    expected: i64,
    name: &str,
    slate: &Slate,
    by: &str,
) -> Result<Result<Stored, Refused>, SdkError> {
    #[derive(Deserialize)]
    struct Version {
        version: i64,
    }
    let txn = host.db.begin()?;
    let current: Option<Version> = txn.query_one_with_args(
        "SELECT version FROM studio_slate WHERE contest_id = $1 AND id = $2 FOR UPDATE",
        &[Value::from(contest_id), Value::from(id)],
    )?;
    let Some(current) = current else {
        txn.rollback()?;
        return Ok(Err(Refused::Missing));
    };
    if current.version != expected {
        txn.rollback()?;
        return Ok(Err(Refused::Changed(current.version)));
    }
    let version = current.version + 1;
    let body = serde_json::to_value(slate)?;
    txn.execute_with_args(
        "UPDATE studio_slate SET name = $3, version = $4, body = $5::jsonb, \
           changed_at = now(), changed_by = $6 \
         WHERE contest_id = $1 AND id = $2",
        &[
            Value::from(contest_id),
            Value::from(id),
            Value::from(name),
            Value::from(version),
            body.clone(),
            Value::from(by),
        ],
    )?;
    txn.execute_with_args(
        "INSERT INTO studio_slate_version (slate_id, version, body) VALUES ($1, $2, $3::jsonb)",
        &[Value::from(id), Value::from(version), body],
    )?;
    // The show names a slate's version in its shots' params (`slate`,
    // `version`), as the preview handler stamps them.
    txn.execute_with_args(
        "DELETE FROM studio_slate_version v \
         WHERE v.slate_id = $2 AND v.version <= $3 - $4 \
           AND NOT EXISTS ( \
             SELECT 1 FROM studio_show s, \
               LATERAL (VALUES (s.program), (s.preview), (s.previous), \
                 (s.replay->'back'), (s.replay->'back_previous')) AS shot(j) \
             WHERE s.contest_id = $1 AND shot.j->>'scene' = 'slate' \
               AND shot.j->'params'->'slate' = to_jsonb(v.slate_id) \
               AND shot.j->'params'->'version' = to_jsonb(v.version))",
        &[
            Value::from(contest_id),
            Value::from(id),
            Value::from(version),
            Value::from(KEPT),
        ],
    )?;
    txn.commit()?;
    Ok(Ok(Stored {
        id,
        name: name.to_owned(),
        version,
        slate: slate.clone(),
    }))
}

/// Deletes slate `id` and its versions; `false` when there is none.
pub fn delete(host: &Host, contest_id: i32, id: i64) -> Result<bool, SdkError> {
    let deleted = host.db.execute_with_args(
        "DELETE FROM studio_slate WHERE contest_id = $1 AND id = $2",
        &[Value::from(contest_id), Value::from(id)],
    )?;
    Ok(deleted > 0)
}
