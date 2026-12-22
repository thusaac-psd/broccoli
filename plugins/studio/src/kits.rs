//! A contest's brand kit in the plugin's tables (`schema`): one row per
//! contest, its version growing with every save.

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::kit::Kit;

/// The kit at a version. A contest that never saved one has the empty kit
/// at version 0.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "StoredKit"))]
pub struct Stored {
    pub version: i64,
    pub kit: Kit,
}

/// `contest_id`'s kit. A stored kit that does not parse fails the read.
pub fn read(host: &Host, contest_id: i32) -> Result<Stored, SdkError> {
    #[derive(Deserialize)]
    struct Row {
        version: i64,
        body: Kit,
    }
    let row: Option<Row> = host.db.query_one_with_args(
        "SELECT version, body FROM studio_brand_kit WHERE contest_id = $1",
        &[Value::from(contest_id)],
    )?;
    Ok(row.map_or_else(
        || Stored {
            version: 0,
            kit: Kit::default(),
        },
        |r| Stored {
            version: r.version,
            kit: r.body,
        },
    ))
}

/// Saves `kit` (already checked) over the one read at `expected`; refused
/// with the version it is at when someone saved since.
pub fn save(
    host: &Host,
    contest_id: i32,
    expected: i64,
    kit: &Kit,
    by: &str,
) -> Result<Result<Stored, i64>, SdkError> {
    #[derive(Deserialize)]
    struct Version {
        version: i64,
    }
    let txn = host.db.begin()?;
    // The first save makes the row; later ones lock it.
    txn.execute_with_args(
        "INSERT INTO studio_brand_kit (contest_id, version, body, changed_at, changed_by) \
         VALUES ($1, 0, '{}'::jsonb, now(), $2) ON CONFLICT (contest_id) DO NOTHING",
        &[Value::from(contest_id), Value::from(by)],
    )?;
    let current: Option<Version> = txn.query_one_with_args(
        "SELECT version FROM studio_brand_kit WHERE contest_id = $1 FOR UPDATE",
        &[Value::from(contest_id)],
    )?;
    let current = current.map_or(0, |c| c.version);
    if current != expected {
        txn.rollback()?;
        return Ok(Err(current));
    }
    let version = current + 1;
    txn.execute_with_args(
        "UPDATE studio_brand_kit SET version = $2, body = $3::jsonb, \
           changed_at = now(), changed_by = $4 \
         WHERE contest_id = $1",
        &[
            Value::from(contest_id),
            Value::from(version),
            serde_json::to_value(kit)?,
            Value::from(by),
        ],
    )?;
    txn.commit()?;
    Ok(Ok(Stored {
        version,
        kit: kit.clone(),
    }))
}
