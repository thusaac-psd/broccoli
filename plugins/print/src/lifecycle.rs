//! The print job state machine. [`JobStatus`] names every state, [`Change`]
//! names every move together with the data it writes, and [`Change::edge`] is
//! the one table of which states each move may leave, under which condition,
//! and where it lands.
//! [`transition_sql`] turns a move into the single guarded `UPDATE` that
//! performs it, so no write path can change `status` without going through the
//! table.

use broccoli_server_sdk::prelude::Params;
use serde::{Deserialize, Serialize};

use crate::auth::RoomRoute;
use crate::models::STALL_SECS;
use crate::stations::ONLINE_WINDOW_SECS;

/// A claim that has not reported `printing` within this many seconds belongs
/// to a station that died, and any station may claim the job again. Until
/// another station does, the original station may still report on it.
pub const CLAIM_LEASE_SECS: i64 = 600;

/// One allowed source of a move: the state it leaves and the condition the job
/// must meet in that state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edge {
    pub from: JobStatus,
    pub when: When,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    Always,
    /// The job's claim is older than [`CLAIM_LEASE_SECS`].
    LeaseExpired,
    /// The job's printer looks stuck: the claim lapsed, the job has been
    /// printing for over [`STALL_SECS`], the holding station stopped
    /// checking in, or the printer reports an error. The staff view calls
    /// such a printer stalled.
    Stalled,
}

/// `Edge` literals, so the table's arrays are promoted to `'static`.
macro_rules! always {
    ($from:ident) => {
        Edge {
            from: $from,
            when: When::Always,
        }
    };
}

macro_rules! stalled {
    ($from:ident) => {
        Edge {
            from: $from,
            when: When::Stalled,
        }
    };
}

macro_rules! lease_expired {
    ($from:ident) => {
        Edge {
            from: $from,
            when: When::LeaseExpired,
        }
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    PendingApproval,
    Pending,
    Claimed,
    Printing,
    Done,
    Failed,
    Canceled,
}

impl JobStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PendingApproval => "pending_approval",
            Self::Pending => "pending",
            Self::Claimed => "claimed",
            Self::Printing => "printing",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Canceled => "canceled",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::String(s.to_string())).ok()
    }

    /// The state a new job starts in.
    pub fn initial(require_approval: bool) -> Self {
        if require_approval {
            Self::PendingApproval
        } else {
            Self::Pending
        }
    }
}

/// What a station reports about a job it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StationReport {
    Printing,
    Done,
    Failed,
    /// The station hands the job back unprinted, its printer having jammed,
    /// failed or stalled, so another printer takes it.
    Returned,
}

/// One move of a job, with everything that move writes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change<'a> {
    /// Staff releases a job held for approval to the stations.
    Approve,
    /// Staff withdraws a job that has not printed.
    Cancel,
    /// Staff sends a finished job back to the queue.
    Reprint,
    /// Staff routes a queued or finished job to a printer (or any printer)
    /// and queues it.
    Pin { printer: Option<&'a str> },
    /// A station takes a queued job, or one whose claim lease expired, to
    /// print on one of its printers. A job pinned to a printer goes only to
    /// that printer, an unpinned one only to a station that prints its
    /// contestant's room, and never onto a printer the station last
    /// reported in error.
    Claim {
        station: &'a str,
        printer: &'a str,
        route: &'a RoomRoute,
    },
    /// The station holding the job reports progress.
    Report {
        station: &'a str,
        report: StationReport,
        pages: Option<i32>,
        error: Option<&'a str>,
    },
}

use JobStatus::*;

impl Change<'_> {
    /// The sources this move may leave, and the state it lands in.
    pub fn edge(&self) -> (&'static [Edge], JobStatus) {
        match self {
            Change::Approve => (&[always!(PendingApproval)], Pending),
            Change::Cancel => (
                &[
                    always!(PendingApproval),
                    always!(Pending),
                    always!(Claimed),
                    always!(Printing),
                    always!(Failed),
                ],
                Canceled,
            ),
            // A job stuck in `printing` on a stalled printer (its station
            // died, its report was lost, the printer jammed) waits for staff
            // to send it again, since it may well be on paper. One printing
            // normally is left alone.
            Change::Reprint => (
                &[always!(Done), always!(Failed), stalled!(Printing)],
                Pending,
            ),
            Change::Pin { .. } => (&[always!(Pending), always!(Done), always!(Failed)], Pending),
            // A lapsed claim that never started printing goes back to any
            // station. One that reported `printing` has reached a printer, so
            // it is never taken over: a second station would print it again.
            Change::Claim { .. } => (&[always!(Pending), lease_expired!(Claimed)], Claimed),
            // A station resends a report whose answer it lost, so the holding
            // station's repeat of the state a job is already in is accepted
            // and changes nothing. Refusing it would tell the station it lost
            // a job it holds, and leave the job unprinted in `printing`.
            Change::Report { report, .. } => match report {
                StationReport::Printing => (&[always!(Claimed), always!(Printing)], Printing),
                StationReport::Done => {
                    (&[always!(Claimed), always!(Printing), always!(Done)], Done)
                }
                StationReport::Failed => (
                    &[always!(Claimed), always!(Printing), always!(Failed)],
                    Failed,
                ),
                StationReport::Returned => (&[always!(Claimed), always!(Printing)], Pending),
            },
        }
    }

    /// The column writes for this move besides `status`. Entering the queue
    /// clears the previous run, and entering `claimed` starts a new one, so a
    /// job never carries a claim, page count or error from an earlier attempt.
    fn assignments(&self, p: &mut Params) -> Vec<String> {
        const CLEAR_RUN: [&str; 6] = [
            "claimed_by = NULL",
            "claimed_printer = NULL",
            "claimed_at = NULL",
            "printed_at = NULL",
            "pages = NULL",
            "error = NULL",
        ];
        let mut sets: Vec<String> = Vec::new();
        match *self {
            Change::Approve | Change::Reprint => sets.extend(CLEAR_RUN.map(String::from)),
            Change::Cancel => {}
            Change::Pin { printer } => {
                sets.push(format!(
                    "target_printer = {}",
                    bind_opt(p, printer.filter(|s| !s.is_empty()))
                ));
                sets.extend(CLEAR_RUN.map(String::from));
            }
            Change::Claim {
                station, printer, ..
            } => {
                sets.push(format!("claimed_by = {}", p.bind(station.to_string())));
                sets.push(format!("claimed_printer = {}", p.bind(printer.to_string())));
                sets.push("claimed_at = NOW()".to_string());
                sets.extend(CLEAR_RUN[3..].iter().map(|s| s.to_string()));
            }
            // Back in the queue as if never claimed, saying why for staff;
            // a claim clears the note.
            Change::Report {
                report: StationReport::Returned,
                error,
                ..
            } => {
                sets.extend(CLEAR_RUN[..5].iter().map(|s| s.to_string()));
                sets.push(format!("error = {}", bind_opt(p, error)));
            }
            Change::Report {
                report,
                pages,
                error,
                ..
            } => {
                if report != StationReport::Printing {
                    sets.push("printed_at = NOW()".to_string());
                    sets.push(format!("pages = {}", bind_opt(p, pages)));
                    sets.push(format!("error = {}", bind_opt(p, error)));
                }
            }
        }
        sets
    }

    /// Which rows this move may touch: one in a source state meeting that
    /// source's condition. A claim must also land on a printer the job may
    /// print on, and a report must come from the station holding the claim,
    /// which a takeover by another station ends.
    fn guard(&self, p: &mut Params) -> String {
        let sources = self.sources(p);
        match *self {
            Change::Claim {
                station,
                printer,
                route,
            } => {
                let printer = p.bind(printer.to_string());
                let healthy = format!(
                    "NOT EXISTS (SELECT 1 FROM print_station s, jsonb_array_elements(s.printers) e \
                     WHERE s.name = {} AND e->>'name' = {printer} AND e->>'state' = 'error')",
                    p.bind(station.to_string())
                );
                format!(
                    "({sources}) AND {} AND {healthy} AND {}",
                    fits_printer(&printer),
                    routes_room(p, route)
                )
            }
            Change::Report { station, .. } => format!(
                "({sources}) AND claimed_by = {}",
                p.bind(station.to_string())
            ),
            _ => format!("({sources})"),
        }
    }

    /// The source states this move may leave, each under its condition.
    fn sources(&self, p: &mut Params) -> String {
        let (sources, _) = self.edge();
        sources
            .iter()
            .map(|edge| {
                let status = format!("status = {}", p.bind(edge.from.as_str()));
                match edge.when {
                    When::Always => status,
                    When::LeaseExpired => format!("({status} AND {})", lease_expired_sql(p)),
                    When::Stalled => format!("({status} AND {})", stalled_sql(p)),
                }
            })
            .collect::<Vec<_>>()
            .join(" OR ")
    }
}

/// Whether the job's claim is older than [`CLAIM_LEASE_SECS`], as SQL.
pub fn lease_expired_sql(p: &mut Params) -> String {
    format!(
        "COALESCE(claimed_at <= NOW() - ({}::int * INTERVAL '1 second'), false)",
        p.bind(CLAIM_LEASE_SECS)
    )
}

/// Whether the job's printer looks stuck ([`When::Stalled`]), as SQL over an
/// unaliased `print_job` row.
pub fn stalled_sql(p: &mut Params) -> String {
    let lease = lease_expired_sql(p);
    let stall = p.bind(STALL_SECS);
    let online = p.bind(ONLINE_WINDOW_SECS);
    format!(
        "({lease} \
          OR COALESCE(print_job.claimed_at <= NOW() - ({stall}::int * INTERVAL '1 second'), false) \
          OR NOT EXISTS (SELECT 1 FROM print_station s \
                WHERE s.name = print_job.claimed_by \
                  AND NOW() - s.last_seen < ({online}::int * INTERVAL '1 second')) \
          OR EXISTS (SELECT 1 FROM print_station s, jsonb_array_elements(s.printers) e \
                WHERE s.name = print_job.claimed_by \
                  AND e->>'name' = print_job.claimed_printer AND e->>'state' = 'error'))"
    )
}

/// A move staff make on a job from the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum StaffMove {
    Approve,
    Cancel,
    Reprint,
    Pin,
}

impl StaffMove {
    const ALL: [StaffMove; 4] = [Self::Approve, Self::Cancel, Self::Reprint, Self::Pin];

    fn change(self) -> Change<'static> {
        match self {
            Self::Approve => Change::Approve,
            Self::Cancel => Change::Cancel,
            Self::Reprint => Change::Reprint,
            Self::Pin => Change::Pin { printer: None },
        }
    }
}

/// The staff moves the edge table lets a job in `status` take now, given
/// whether its claim's lease expired and whether its printer looks stuck, so
/// the queue offers only those.
pub fn staff_moves(status: JobStatus, lease_expired: bool, stalled: bool) -> Vec<StaffMove> {
    StaffMove::ALL
        .into_iter()
        .filter(|m| {
            m.change().edge().0.iter().any(|edge| {
                edge.from == status
                    && match edge.when {
                        When::Always => true,
                        When::LeaseExpired => lease_expired,
                        When::Stalled => stalled,
                    }
            })
        })
        .collect()
}

/// Whether a job may print on one of `printers`, an SQL list of printer
/// names: an unpinned job prints anywhere, a pinned one only on its printer.
fn fits_printer(printers: &str) -> String {
    format!("(target_printer IS NULL OR target_printer IN ({printers}))")
}

/// `None` emits a literal NULL rather than a bound parameter.
pub(crate) fn bind_opt<T: Into<serde_json::Value>>(p: &mut Params, v: Option<T>) -> String {
    match v {
        Some(v) => p.bind(v),
        None => "NULL".to_string(),
    }
}

/// Whether the station `route` describes prints the job's room: a pinned
/// job goes by its pin alone; otherwise a station listing rooms takes its
/// rooms' jobs, and one listing none every other job, those of contestants
/// with no room included. Rooms compare trimmed and case-folded.
fn routes_room(p: &mut Params, route: &RoomRoute) -> String {
    let room = "(SELECT lower(btrim(cu.room)) FROM contest_user cu \
                WHERE cu.contest_id = print_job.contest_id AND cu.user_id = print_job.user_id)";
    let rooms = |p: &mut Params, rooms: &[String]| {
        format!(
            "(SELECT jsonb_array_elements_text({}::jsonb))",
            p.bind(serde_json::Value::from(rooms.to_vec()))
        )
    };
    if !route.own.is_empty() {
        format!(
            "(target_printer IS NOT NULL OR {room} IN {})",
            rooms(p, &route.own)
        )
    } else if route.listed.is_empty() {
        "TRUE".to_string()
    } else {
        format!(
            "(target_printer IS NOT NULL OR COALESCE({room} NOT IN {}, TRUE))",
            rooms(p, &route.listed)
        )
    }
}

/// The predicate selecting jobs `station` may claim now onto one of the
/// printers its last heartbeat listed and did not report in error, for
/// listing.
pub(crate) fn claimable(p: &mut Params, station: &str, route: &RoomRoute) -> String {
    let sources = Change::Claim {
        station,
        printer: "",
        route,
    }
    .sources(p);
    let printers = format!(
        "SELECT e->>'name' FROM print_station s, jsonb_array_elements(s.printers) e \
         WHERE s.name = {} AND COALESCE(e->>'state', '') <> 'error'",
        p.bind(station.to_string())
    );
    format!(
        "({sources}) AND {} AND {}",
        fits_printer(&printers),
        routes_room(p, route)
    )
}

/// The guarded `UPDATE` performing `change` on job `id`. `contest_filter`
/// confines it to one contest. It affects one row when the move is allowed and
/// none otherwise.
pub fn transition_sql(
    p: &mut Params,
    id: i64,
    change: &Change<'_>,
    contest_filter: Option<i32>,
) -> String {
    let (_, to) = change.edge();
    let mut sets = vec![format!("status = {}", p.bind(to.as_str()))];
    sets.extend(change.assignments(p));
    let mut sql = format!(
        "UPDATE print_job SET {} WHERE id = {} AND {}",
        sets.join(", "),
        p.bind(id),
        change.guard(p)
    );
    if let Some(cid) = contest_filter {
        sql.push_str(&format!(" AND contest_id = {}", p.bind(cid)));
    }
    sql
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [JobStatus; 7] = [
        PendingApproval,
        Pending,
        Claimed,
        Printing,
        Done,
        Failed,
        Canceled,
    ];

    /// Whether `change` may leave `from` at all, under any condition.
    fn allowed(change: Change<'_>, from: JobStatus) -> bool {
        change.edge().0.iter().any(|edge| edge.from == from)
    }

    #[test]
    fn status_strings_round_trip() {
        for status in ALL {
            assert_eq!(JobStatus::parse(status.as_str()), Some(status));
        }
        assert_eq!(JobStatus::parse("bogus"), None);
    }

    #[test]
    fn requeueing_moves_never_bypass_approval_or_revive_canceled_or_in_flight_jobs() {
        let pin = Change::Pin { printer: None };
        for change in [Change::Reprint, pin] {
            for from in [PendingApproval, Canceled, Claimed] {
                assert!(!allowed(change, from), "{change:?} from {from:?}");
            }
        }
        assert!(!allowed(pin, Printing));
        let resend = Change::Reprint.edge().0.iter().find(|e| e.from == Printing);
        assert_eq!(
            resend.map(|e| e.when),
            Some(When::Stalled),
            "a job printing normally is never sent again"
        );
        assert!(allowed(Change::Reprint, Done));
        assert!(allowed(Change::Reprint, Failed));
        assert!(allowed(pin, Pending));
    }

    #[test]
    fn the_queue_offers_exactly_the_moves_the_table_allows() {
        use StaffMove::*;
        assert_eq!(
            staff_moves(PendingApproval, false, false),
            vec![Approve, Cancel]
        );
        assert_eq!(staff_moves(Pending, false, false), vec![Cancel, Pin]);
        assert_eq!(staff_moves(Claimed, true, true), vec![Cancel]);
        assert_eq!(staff_moves(Printing, false, false), vec![Cancel]);
        assert_eq!(staff_moves(Printing, false, true), vec![Cancel, Reprint]);
        assert_eq!(staff_moves(Done, false, false), vec![Reprint, Pin]);
        assert_eq!(
            staff_moves(Failed, false, false),
            vec![Cancel, Reprint, Pin]
        );
        assert_eq!(staff_moves(Canceled, true, true), vec![]);
    }

    #[test]
    fn only_approval_releases_a_job_held_for_approval() {
        let staff_moves = [
            Change::Approve,
            Change::Cancel,
            Change::Reprint,
            Change::Pin { printer: None },
        ];
        let releases: Vec<_> = staff_moves
            .into_iter()
            .filter(|c| allowed(*c, PendingApproval) && c.edge().1 != Canceled)
            .collect();
        assert_eq!(releases, vec![Change::Approve]);
    }

    #[test]
    fn only_a_claim_takes_over_a_held_job_and_only_once_its_lease_expired() {
        let claim = Change::Claim {
            station: "s",
            printer: "main",
            route: &RoomRoute::default(),
        };
        let edge = claim.edge().0.iter().find(|e| e.from == Claimed);
        assert_eq!(edge.map(|e| e.when), Some(When::LeaseExpired));
    }

    #[test]
    fn a_job_that_reached_a_printer_is_never_claimed_again_but_staff_can_resend_it() {
        let claim = Change::Claim {
            station: "s",
            printer: "main",
            route: &RoomRoute::default(),
        };
        assert!(!claim.edge().0.iter().any(|e| e.from == Printing));
        assert!(allowed(Change::Reprint, Printing));
    }

    #[test]
    fn done_jobs_cannot_be_canceled_and_canceled_jobs_stay_canceled() {
        assert!(!allowed(Change::Cancel, Done));
        for change in [
            Change::Approve,
            Change::Reprint,
            Change::Pin { printer: None },
            Change::Claim {
                station: "s",
                printer: "main",
                route: &RoomRoute::default(),
            },
        ] {
            assert!(!allowed(change, Canceled), "{change:?}");
        }
    }

    #[test]
    fn a_report_requires_the_reporting_station_to_hold_the_claim_and_nothing_else() {
        let mut p = Params::new();
        let change = Change::Report {
            station: "room-a",
            report: StationReport::Done,
            pages: Some(2),
            error: None,
        };
        let sql = transition_sql(&mut p, 7, &change, None);
        assert!(sql.contains("claimed_by = $"), "{sql}");
        assert!(
            !sql.contains("claimed_at <="),
            "a report from the holding station is accepted however late: {sql}"
        );
        assert!(sql.contains("printed_at = NOW()"), "{sql}");
        let args = p.into_args();
        assert!(args.contains(&serde_json::json!("room-a")));
        assert!(args.contains(&serde_json::json!("done")));
    }

    /// A station resends a report whose answer it lost. The repeat finds the
    /// job already in that state and is accepted, so the station prints the
    /// job it holds and does not log a printed job as lost. A report never
    /// moves a finished job to the other ending.
    #[test]
    fn the_holding_stations_repeated_report_is_accepted_and_never_changes_the_ending() {
        let report = |report| Change::Report {
            station: "s",
            report,
            pages: None,
            error: None,
        };
        assert!(allowed(report(StationReport::Printing), Printing));
        assert!(allowed(report(StationReport::Done), Done));
        assert!(allowed(report(StationReport::Failed), Failed));
        assert!(!allowed(report(StationReport::Done), Failed));
        assert!(!allowed(report(StationReport::Failed), Done));
        assert!(!allowed(report(StationReport::Printing), Done));
        for r in [
            StationReport::Printing,
            StationReport::Done,
            StationReport::Failed,
        ] {
            for from in [Pending, PendingApproval, Canceled] {
                assert!(!allowed(report(r), from), "{r:?} from {from:?}");
            }
        }
    }

    #[test]
    fn a_printing_report_does_not_finish_the_run() {
        let mut p = Params::new();
        let change = Change::Report {
            station: "room-a",
            report: StationReport::Printing,
            pages: None,
            error: None,
        };
        let sql = transition_sql(&mut p, 7, &change, None);
        assert!(!sql.contains("printed_at"), "{sql}");
    }

    #[test]
    fn a_claim_starts_a_fresh_run_and_may_take_over_an_expired_lease() {
        let mut p = Params::new();
        let change = Change::Claim {
            station: "room-b",
            printer: "main",
            route: &RoomRoute::default(),
        };
        let sql = transition_sql(&mut p, 7, &change, Some(3));
        assert!(sql.contains("claimed_at = NOW()"), "{sql}");
        assert!(sql.contains("printed_at = NULL"), "{sql}");
        assert!(sql.contains("pages = NULL"), "{sql}");
        assert!(sql.contains("error = NULL"), "{sql}");
        assert!(sql.contains(" OR (status = $"), "{sql}");
        assert!(sql.contains("claimed_at <= NOW() -"), "{sql}");
        assert!(sql.contains("AND contest_id = $"), "{sql}");
    }

    #[test]
    fn a_claim_lands_a_pinned_job_only_on_the_printer_it_is_pinned_to() {
        let mut p = Params::new();
        let change = Change::Claim {
            station: "room-b",
            printer: "main",
            route: &RoomRoute::default(),
        };
        let sql = transition_sql(&mut p, 7, &change, None);
        assert!(
            sql.contains("AND (target_printer IS NULL OR target_printer IN ($"),
            "{sql}"
        );
    }

    #[test]
    fn requeueing_clears_every_field_of_the_previous_run() {
        for change in [Change::Reprint, Change::Pin { printer: Some("x") }] {
            let mut p = Params::new();
            let sql = transition_sql(&mut p, 1, &change, None);
            for col in [
                "claimed_by",
                "claimed_printer",
                "claimed_at",
                "printed_at",
                "pages",
                "error",
            ] {
                assert!(sql.contains(&format!("{col} = NULL")), "{change:?}: {sql}");
            }
        }
    }

    #[test]
    fn a_returned_job_goes_back_to_the_queue_unclaimed_saying_why() {
        let returned = Change::Report {
            station: "global/hall",
            report: StationReport::Returned,
            pages: None,
            error: Some("printer 'main' jammed"),
        };
        assert_eq!(returned.edge().1, Pending);
        assert!(allowed(returned, Claimed));
        assert!(allowed(returned, Printing));
        assert!(!allowed(returned, Done));
        let mut p = Params::new();
        let sql = transition_sql(&mut p, 1, &returned, None);
        for col in [
            "claimed_by",
            "claimed_printer",
            "claimed_at",
            "printed_at",
            "pages",
        ] {
            assert!(sql.contains(&format!("{col} = NULL")), "{sql}");
        }
        assert!(!sql.contains("error = NULL"), "{sql}");
        assert!(!sql.contains("target_printer"), "a pin stays: {sql}");
        assert!(sql.contains("AND claimed_by = $"), "{sql}");
    }

    #[test]
    fn a_claim_never_lands_on_a_printer_reported_in_error() {
        let mut p = Params::new();
        let change = Change::Claim {
            station: "global/hall",
            printer: "main",
            route: &RoomRoute::default(),
        };
        let sql = transition_sql(&mut p, 7, &change, None);
        assert!(sql.contains("e->>'state' = 'error'"), "{sql}");
    }

    #[test]
    fn a_station_takes_its_rooms_or_every_room_no_station_names() {
        let own = RoomRoute {
            own: vec!["hall a".into()],
            listed: vec!["hall a".into(), "hall b".into()],
        };
        let rest = RoomRoute {
            own: Vec::new(),
            listed: own.listed.clone(),
        };
        let mut p = Params::new();
        let sql = routes_room(&mut p, &own);
        assert!(
            sql.contains("target_printer IS NOT NULL OR") && sql.contains(") IN (SELECT"),
            "{sql}"
        );
        let sql = routes_room(&mut p, &rest);
        assert!(
            sql.contains("COALESCE(") && sql.contains("NOT IN (SELECT"),
            "{sql}"
        );
        assert_eq!(routes_room(&mut p, &RoomRoute::default()), "TRUE");
    }
}
