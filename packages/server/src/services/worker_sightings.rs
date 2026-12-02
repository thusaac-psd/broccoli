//! The workers the servers saw live recently, so one that stops heartbeating
//! shows as offline, with when it was last seen, instead of vanishing from
//! the list. A worker's liveness key (`common::liveness`) expires seconds
//! after its last heartbeat; its sighting stays for [`FORGET_AFTER_HOURS`]
//! or until an administrator forgets it (a lab PC taken out of the fleet).
//!
//! Every server records the workers it reads live on its sampler tick
//! ([`record`]), stamped by the database clock, so sightings from different
//! servers compare on one clock.

use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, DbBackend, DbErr, FromQueryResult, Statement};

/// A sighting older than this is dropped: the worker left the fleet.
pub const FORGET_AFTER_HOURS: i64 = 12;

/// A worker seen live, as [`record`] takes it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Seen {
    pub worker_id: String,
    pub hostname: Option<String>,
    pub ip_addresses: Vec<String>,
}

/// Records `seen` as live now and drops sightings past
/// [`FORGET_AFTER_HOURS`], in one statement.
pub async fn record<C: ConnectionTrait>(db: &C, seen: &[Seen]) -> Result<(), DbErr> {
    let rows = serde_json::to_value(seen).map_err(|e| DbErr::Custom(e.to_string()))?;
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!(
            "WITH seen AS (SELECT * FROM jsonb_to_recordset($1::jsonb) \
                               AS r(worker_id text, hostname text, ip_addresses jsonb)), \
                  forgotten AS (DELETE FROM worker_sighting \
                                WHERE last_seen_at < NOW() - interval '{FORGET_AFTER_HOURS} hours' \
                                  AND worker_id NOT IN (SELECT worker_id FROM seen)) \
             INSERT INTO worker_sighting (worker_id, hostname, ip_addresses) \
             SELECT worker_id, hostname, COALESCE(ip_addresses, '[]'::jsonb) FROM seen \
             ON CONFLICT (worker_id) DO UPDATE \
                 SET hostname = COALESCE(EXCLUDED.hostname, worker_sighting.hostname), \
                     ip_addresses = CASE WHEN EXCLUDED.ip_addresses = '[]'::jsonb \
                                         THEN worker_sighting.ip_addresses \
                                         ELSE EXCLUDED.ip_addresses END, \
                     last_seen_at = NOW()"
        ),
        [rows.into()],
    ))
    .await?;
    Ok(())
}

/// A worker seen recently that is not live now.
#[derive(Debug, Clone, PartialEq, FromQueryResult)]
pub struct Offline {
    pub worker_id: String,
    pub hostname: Option<String>,
    pub ip_addresses: serde_json::Value,
    pub last_seen_at: DateTime<Utc>,
    pub seconds_since_last_seen: i64,
}

/// The sightings of workers not in `live`, the longest gone last.
pub async fn offline<C: ConnectionTrait>(db: &C, live: &[String]) -> Result<Vec<Offline>, DbErr> {
    let live = serde_json::to_value(live).map_err(|e| DbErr::Custom(e.to_string()))?;
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT worker_id, hostname, ip_addresses, last_seen_at, \
                    GREATEST(EXTRACT(EPOCH FROM NOW() - last_seen_at), 0)::bigint \
                        AS seconds_since_last_seen \
             FROM worker_sighting \
             WHERE worker_id NOT IN (SELECT jsonb_array_elements_text($1::jsonb)) \
             ORDER BY last_seen_at DESC, worker_id",
            [live.into()],
        ))
        .await?;
    rows.iter()
        .map(|row| Offline::from_query_result(row, ""))
        .collect()
}

/// Forgets worker `worker_id`'s sighting. `false` when there was none.
pub async fn forget<C: ConnectionTrait>(db: &C, worker_id: &str) -> Result<bool, DbErr> {
    Ok(db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "DELETE FROM worker_sighting WHERE worker_id = $1",
            [worker_id.into()],
        ))
        .await?
        .rows_affected()
        > 0)
}
