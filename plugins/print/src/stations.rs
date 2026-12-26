//! `print_station` persistence.

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;
use broccoli_server_sdk::prelude::Params;

use crate::auth::{RoomRoute, room_key};
use crate::config::StationCredential;
use crate::lifecycle::{self, bind_opt};
use crate::models::{HeartbeatRequest, PrinterWork, StationRow, UNSERVED_IDS, UnservedJobs};

/// A station counts as online if it checked in within this window.
pub const ONLINE_WINDOW_SECS: i64 = 45;

/// Records a station's check-in. A printer in error keeps the time its
/// error began from the station's previous check-in, or starts it now; one
/// out of error drops it.
pub fn heartbeat(host: &Host, station: &str, req: &HeartbeatRequest) -> Result<(), SdkError> {
    let printers_json = serde_json::to_string(&req.printers).unwrap_or_else(|_| "[]".to_string());
    let mut p = Params::new();
    let name = p.bind(station.to_string());
    let printers = format!(
        "(SELECT COALESCE(jsonb_agg(CASE WHEN n->>'state' = 'error' THEN \
            n || jsonb_build_object('error_since', COALESCE( \
              (SELECT (o->>'error_since')::float8 FROM print_station s, \
                 jsonb_array_elements(s.printers) o \
               WHERE s.name = {name} AND o->>'name' = n->>'name' \
                 AND o->>'state' = 'error' AND o ? 'error_since' LIMIT 1), \
              EXTRACT(EPOCH FROM NOW())::float8)) \
            ELSE n - 'error_since' END), '[]'::jsonb) \
          FROM jsonb_array_elements({}::jsonb) n)",
        p.bind(printers_json),
    );
    let sql = format!(
        "INSERT INTO print_station (name, printers, version, queue_seen, last_seen) \
         VALUES ({name}, {printers}, {}, {}, NOW()) \
         ON CONFLICT (name) DO UPDATE SET \
            printers = EXCLUDED.printers, \
            version = EXCLUDED.version, \
            queue_seen = EXCLUDED.queue_seen, \
            last_seen = NOW()",
        bind_opt(&mut p, req.version.clone()),
        bind_opt(&mut p, req.queue_seen),
    );
    host.db.execute_with_args(&sql, &p.into_args())?;
    Ok(())
}

/// What every printer did, from the jobs claimed onto it, in contest
/// `contest_id` or in every contest.
pub fn printer_work(host: &Host, contest_id: Option<i32>) -> Result<Vec<PrinterWork>, SdkError> {
    let mut p = Params::new();
    let contest = match contest_id {
        Some(id) => format!(" AND contest_id = {}", p.bind(id)),
        None => String::new(),
    };
    let overdue = lifecycle::overdue_sql(&mut p);
    let sql = format!(
        "SELECT claimed_by AS station, claimed_printer AS printer, \
            COALESCE(SUM(pages) FILTER (WHERE status = 'done'), 0)::bigint AS pages_printed, \
            COUNT(*) FILTER (WHERE status = 'done') AS jobs_done, \
            COUNT(*) FILTER (WHERE status IN ('claimed', 'printing')) AS jobs_in_printer, \
            COUNT(*) FILTER (WHERE overdue) AS jobs_stuck, \
            EXTRACT(EPOCH FROM MIN(claimed_at) FILTER (WHERE overdue))::float8 AS stuck_since, \
            EXTRACT(EPOCH FROM MAX(printed_at) FILTER (WHERE status = 'done'))::float8 \
                AS last_printed_at \
         FROM (SELECT claimed_by, claimed_printer, claimed_at, printed_at, pages, status, \
                 {overdue} AS overdue FROM print_job \
               WHERE claimed_by IS NOT NULL AND claimed_printer IS NOT NULL{contest}) work \
         GROUP BY claimed_by, claimed_printer"
    );
    host.db.query_with_args(&sql, &p.into_args())
}

/// The rooms contestants of `contest_id` sit in, as the seat plan spells them,
/// one spelling a room.
pub fn contest_rooms(host: &Host, contest_id: i32) -> Result<Vec<String>, SdkError> {
    #[derive(serde::Deserialize)]
    struct Room {
        room: String,
    }
    let mut p = Params::new();
    let sql = format!(
        "SELECT MIN(btrim(room)) AS room FROM contest_user \
         WHERE contest_id = {} AND COALESCE(btrim(room), '') <> '' \
         GROUP BY lower(btrim(room)) ORDER BY 1",
        p.bind(contest_id)
    );
    let rows: Vec<Room> = host.db.query_with_args(&sql, &p.into_args())?;
    Ok(rows.into_iter().map(|r| r.room).collect())
}

/// Those of `rooms` that no station of `stations` prints: none when a station
/// with a token lists no rooms, since it prints every room no other station
/// names.
pub fn unserved_rooms(rooms: &[String], stations: &[&StationCredential]) -> Vec<String> {
    let live = || stations.iter().filter(|s| !s.token.is_empty());
    if live().any(|s| s.rooms.iter().all(|r| r.trim().is_empty())) {
        return Vec::new();
    }
    let served: Vec<String> = live()
        .flat_map(|s| s.rooms.iter().map(|r| room_key(r)))
        .collect();
    rooms
        .iter()
        .filter(|room| !served.contains(&room_key(room)))
        .cloned()
        .collect()
}

/// Those of a station's `rooms` that nobody of the contest sits in, which has
/// contestants in `seated`.
pub fn empty_rooms(rooms: &[String], seated: &[String]) -> Vec<String> {
    let seated: Vec<String> = seated.iter().map(|r| room_key(r)).collect();
    rooms
        .iter()
        .filter(|r| !r.trim().is_empty() && !seated.contains(&room_key(r)))
        .cloned()
        .collect()
}

/// An online station and those of its printers that are not in error.
pub struct Serving {
    pub name: String,
    pub printers: Vec<String>,
    pub route: RoomRoute,
}

/// The queued jobs of `contest_id` none of `serving` would take, by the same
/// rule their claims go by, room by room.
pub fn unserved_jobs(
    host: &Host,
    contest_id: i32,
    serving: &[Serving],
) -> Result<Vec<UnservedJobs>, SdkError> {
    let mut p = Params::new();
    let contest = p.bind(contest_id);
    let taken: Vec<String> = serving
        .iter()
        .filter(|s| !s.printers.is_empty())
        .map(|s| lifecycle::takes(&mut p, &s.name, &s.printers, &s.route))
        .collect();
    let taken = if taken.is_empty() {
        "false".to_string()
    } else {
        taken.join(" OR ")
    };
    let sql = format!(
        "SELECT MIN(room) AS room, COUNT(*) AS jobs, \
            (array_agg(id ORDER BY created_at, id))[1:{UNSERVED_IDS}] AS job_ids \
         FROM (SELECT id, created_at, \
                 (SELECT NULLIF(btrim(cu.room), '') FROM contest_user cu \
                  WHERE cu.contest_id = print_job.contest_id \
                    AND cu.user_id = print_job.user_id) AS room \
               FROM print_job \
               WHERE status = 'pending' AND contest_id = {contest} AND NOT ({taken})) waiting \
         GROUP BY lower(room) ORDER BY 1 NULLS LAST"
    );
    host.db.query_with_args(&sql, &p.into_args())
}

/// How many jobs wait for a printer, for approval, and for someone to look at
/// why they failed.
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct JobCounts {
    pub pending: i64,
    pub approval: i64,
    pub failed: i64,
}

/// The counts of contest `contest_id`, or of every contest.
pub fn job_counts(host: &Host, contest_id: Option<i32>) -> Result<JobCounts, SdkError> {
    let mut p = Params::new();
    let contest = match contest_id {
        Some(id) => format!(" AND contest_id = {}", p.bind(id)),
        None => String::new(),
    };
    let sql = format!(
        "SELECT COUNT(*) FILTER (WHERE status = 'pending') AS pending, \
            COUNT(*) FILTER (WHERE status = 'pending_approval') AS approval, \
            COUNT(*) FILTER (WHERE status = 'failed') AS failed \
         FROM print_job \
         WHERE status IN ('pending', 'pending_approval', 'failed'){contest}"
    );
    Ok(host
        .db
        .query_one_with_args(&sql, &p.into_args())?
        .unwrap_or_default())
}

/// The stations named in `configured`, and any other still holding jobs (of
/// `contest_id` when given): a station of another contest or of an event long
/// over is no part of this one's printing.
pub fn list_stations(
    host: &Host,
    configured: &[&str],
    contest_id: Option<i32>,
) -> Result<Vec<StationRow>, SdkError> {
    let mut p = Params::new();
    let contest = match contest_id {
        Some(id) => format!(" AND j.contest_id = {}", p.bind(id)),
        None => String::new(),
    };
    let sql = format!(
        "SELECT name, printers, version, queue_seen, \
            EXTRACT(EPOCH FROM last_seen) AS last_seen, \
            (NOW() - last_seen) < INTERVAL '{ONLINE_WINDOW_SECS} seconds' AS online \
         FROM print_station s \
         WHERE name IN (SELECT jsonb_array_elements_text({}::jsonb)) \
            OR EXISTS (SELECT 1 FROM print_job j WHERE j.claimed_by = s.name \
                 AND j.status IN ('claimed', 'printing'){contest}) \
         ORDER BY last_seen DESC",
        p.bind(serde_json::json!(configured))
    );
    host.db.query_with_args(&sql, &p.into_args())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn heartbeat_upserts_station() {
        let host = Host::mock();
        host.db.queue_execute_result(1);
        let printer = |name: &str| crate::models::PrinterHealth {
            name: name.into(),
            state: crate::models::PrinterState::Ready,
            reason: None,
            os_queue: Some(0),
            error_since: None,
        };
        let req = HeartbeatRequest {
            printers: vec![printer("main"), printer("overflow")],
            version: Some("0.1.0".into()),
            queue_seen: Some(3),
            holding: Vec::new(),
        };
        heartbeat(&host, "room-a", &req).unwrap();
        let sql = &host.db.executions()[0].sql;
        assert!(sql.contains("INSERT INTO print_station"));
        assert!(sql.contains("ON CONFLICT (name) DO UPDATE"));
        assert!(sql.contains("::jsonb"));
    }

    #[test]
    fn list_stations_computes_online() {
        let host = Host::mock();
        host.db.queue_query_result(json!([
            { "name": "a", "printers": [{ "name": "main", "state": "ready" }], "online": true, "last_seen": 1.0 },
            { "name": "b", "printers": [], "online": false, "last_seen": 2.0 }
        ]));
        let rows = list_stations(&host, &["a", "b"], None).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows[0].online);
        assert!(!rows[1].online);
    }

    #[test]
    fn a_room_is_unserved_or_empty_whatever_its_spelling() {
        let station = |token: &str, rooms: &[&str]| StationCredential {
            name: "s".into(),
            token: token.into(),
            rooms: rooms.iter().map(|r| r.to_string()).collect(),
        };
        let seated = ["Hall A".to_string(), "Hall B".to_string()];
        let a = station("t", &[" hall a", "Hall 9"]);
        let unset = station("", &[]);
        assert_eq!(unserved_rooms(&seated, &[&a, &unset]), ["Hall B"]);
        assert_eq!(empty_rooms(&a.rooms, &seated), ["Hall 9"]);
        let rest = station("t2", &[]);
        assert!(unserved_rooms(&seated, &[&a, &rest]).is_empty());
    }
}
