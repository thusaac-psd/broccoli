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
use crate::models::PrinterRef;
use crate::stations::ONLINE_WINDOW_SECS;

/// A claim that has not reported `printing` within this many seconds is given
/// up even while its station checks in, and any station may claim the job
/// again. Until another does, the original claim may still report on it.
pub const CLAIM_LEASE_SECS: i64 = 600;

/// A printer counts as stuck once a job is printing on it and nothing came out
/// for this long, plus [`STALL_PAGE_SECS`] a page of the longest job printing
/// there. The station's own rule (`stall_after` in `client/src/pacing.rs`, 120
/// seconds plus the same per page) fires first and hands its jobs back, so
/// this one catches only a station that cannot.
pub const STALL_SECS: i64 = 300;
pub const STALL_PAGE_SECS: i64 = 15;

/// How many times stations may hand a job back before it waits behind the
/// others: a job that no printer takes would otherwise be offered first, as the
/// oldest, forever, and rest every printer it is tried on.
pub const RETURNS_IN_TURN: i64 = 2;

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
    /// The claim keeps nobody out: it is the claiming station's own, whose
    /// answer it lost, or its station stopped checking in, or it is older
    /// than [`CLAIM_LEASE_SECS`].
    ClaimLapsed,
    /// The job's printer looks stuck: nothing came out of it for too long
    /// ([`STALL_SECS`]), the holding station stopped checking in, or the
    /// printer reports an error. The staff view calls such a printer
    /// stalled.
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

macro_rules! claim_lapsed {
    ($from:ident) => {
        Edge {
            from: $from,
            when: When::ClaimLapsed,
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
    Pin { target: Option<&'a PrinterRef> },
    /// A station takes a queued job, or one whose claim lapsed, to print on
    /// one of its printers. A job pinned to a printer goes only to that
    /// printer, an unpinned one only to a station that prints its
    /// contestant's room, and never onto a printer the station last
    /// reported in error.
    Claim {
        station: &'a str,
        printer: &'a str,
        route: &'a RoomRoute,
        /// This claim's own name, which every report on it must give.
        claim_id: &'a str,
    },
    /// The station holding the job by `claim_id` reports progress.
    Report {
        claim_id: &'a str,
        report: StationReport,
        pages: Option<i32>,
        error: Option<&'a str>,
        /// A failed job that may be, or may yet come, on paper.
        may_be_printed: bool,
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
            // A lapsed claim that never started printing goes to any station.
            // One that reported `printing` has reached a printer, so it is
            // never taken over: a second station would print it again.
            Change::Claim { .. } => (&[always!(Pending), claim_lapsed!(Claimed)], Claimed),
            // A station resends a report whose answer it lost, so a claim's
            // repeat of the state it already put the job in is accepted and
            // changes nothing. Refusing it would tell the station it lost a
            // job it holds, and leave the job unprinted in `printing`.
            Change::Report { report, .. } => match report {
                StationReport::Printing => (&[always!(Claimed), always!(Printing)], Printing),
                StationReport::Done => {
                    (&[always!(Claimed), always!(Printing), always!(Done)], Done)
                }
                StationReport::Failed => (
                    &[always!(Claimed), always!(Printing), always!(Failed)],
                    Failed,
                ),
                StationReport::Returned => (
                    &[always!(Claimed), always!(Printing), always!(Pending)],
                    Pending,
                ),
            },
        }
    }

    /// The column writes for this move besides `status`. Entering the queue
    /// clears the previous run, and entering `claimed` starts a new one, so a
    /// job never carries a claim, page count or error from an earlier attempt.
    fn assignments(&self, p: &mut Params) -> Vec<String> {
        const UNCLAIM: [&str; 3] = [
            "claimed_by = NULL",
            "claimed_printer = NULL",
            "claimed_at = NULL",
        ];
        const CLEAR_RESULT: [&str; 4] = [
            "printed_at = NULL",
            "pages = NULL",
            "error = NULL",
            "may_be_printed = false",
        ];
        let mut sets: Vec<String> = Vec::new();
        let requeue = |sets: &mut Vec<String>| {
            sets.push("claim_id = NULL".to_string());
            sets.push("returns = 0".to_string());
            sets.extend(UNCLAIM.map(String::from));
            sets.extend(CLEAR_RESULT.map(String::from));
        };
        match *self {
            Change::Approve | Change::Reprint => requeue(&mut sets),
            Change::Cancel => {}
            Change::Pin { target } => {
                let station = target.map(|t| t.station.clone());
                let printer = target.map(|t| t.printer.clone());
                sets.push(format!("target_station = {}", bind_opt(p, station)));
                sets.push(format!("target_printer = {}", bind_opt(p, printer)));
                requeue(&mut sets);
            }
            Change::Claim {
                station,
                printer,
                claim_id,
                ..
            } => {
                sets.push(format!("claim_id = {}", p.bind(claim_id.to_string())));
                sets.push(format!("claimed_by = {}", p.bind(station.to_string())));
                sets.push(format!("claimed_printer = {}", p.bind(printer.to_string())));
                sets.push("claimed_at = NOW()".to_string());
                sets.extend(CLEAR_RESULT.map(String::from));
            }
            // Back in the queue as if never claimed, saying why for staff; a
            // claim clears the note. The claim's name stays, so a repeat of
            // this report is known for one, and is not counted.
            Change::Report {
                report: StationReport::Returned,
                error,
                ..
            } => {
                sets.extend(UNCLAIM.map(String::from));
                sets.push(format!("error = {}", bind_opt(p, error)));
                sets.push("returns = returns + (status <> 'pending')::int".to_string());
            }
            Change::Report {
                report: StationReport::Printing,
                ..
            } => {}
            Change::Report {
                report,
                pages,
                error,
                may_be_printed,
                ..
            } => {
                sets.push("printed_at = COALESCE(printed_at, NOW())".to_string());
                sets.push(format!("pages = {}", bind_opt(p, pages)));
                sets.push(format!("error = {}", bind_opt(p, error)));
                let doubtful = report == StationReport::Failed && may_be_printed;
                sets.push(format!("may_be_printed = {}", p.bind(doubtful)));
            }
        }
        sets
    }

    /// Which rows this move may touch: one in a source state meeting that
    /// source's condition. A claim must also land on a printer the job may
    /// print on. A report must name the job's current claim, which only the
    /// station that made it knows: a claim ends when staff cancel or requeue
    /// the job or another claim takes it, and a late report on it then says
    /// nothing about the copy that follows.
    fn guard(&self, p: &mut Params) -> String {
        let sources = self.sources(p);
        match *self {
            Change::Claim {
                station,
                printer,
                route,
                ..
            } => {
                let printer = p.bind(printer.to_string());
                let healthy = format!(
                    "NOT EXISTS (SELECT 1 FROM print_station s, jsonb_array_elements(s.printers) e \
                     WHERE s.name = {} AND e->>'name' = {printer} AND e->>'state' = 'error')",
                    p.bind(station.to_string())
                );
                format!(
                    "({sources}) AND {} AND {healthy} AND {}",
                    fits_printer(p, station, &printer),
                    routes_room(p, route)
                )
            }
            Change::Report { claim_id, .. } => {
                format!(
                    "({sources}) AND claim_id = {}",
                    p.bind(claim_id.to_string())
                )
            }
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
                    When::ClaimLapsed => {
                        let own = match self {
                            Change::Claim { station, .. } => p.bind(station.to_string()),
                            _ => "NULL".to_string(),
                        };
                        format!("({status} AND {})", claim_lapsed_sql(p, &own))
                    }
                    When::Stalled => format!("({status} AND {})", stalled_sql(p)),
                }
            })
            .collect::<Vec<_>>()
            .join(" OR ")
    }
}

/// Whether the station holding the job checks in, as SQL.
fn holder_online_sql(p: &mut Params) -> String {
    format!(
        "EXISTS (SELECT 1 FROM print_station s WHERE s.name = print_job.claimed_by \
           AND NOW() - s.last_seen < ({}::int * INTERVAL '1 second'))",
        p.bind(ONLINE_WINDOW_SECS)
    )
}

/// Whether the job's claim keeps `station` out no longer
/// ([`When::ClaimLapsed`]), as SQL.
fn claim_lapsed_sql(p: &mut Params, station: &str) -> String {
    format!(
        "(claimed_by = {station} \
          OR COALESCE(claimed_at <= NOW() - ({}::int * INTERVAL '1 second'), false) \
          OR NOT {})",
        p.bind(CLAIM_LEASE_SECS),
        holder_online_sql(p)
    )
}

/// Whether the job is printing on a printer nothing came out of for too long
/// ([`STALL_SECS`]), as SQL over an unaliased `print_job` row. The printer's
/// last finished job restarts the wait, so a job queued behind a long one is
/// not taken for stuck.
pub fn overdue_sql(p: &mut Params) -> String {
    format!(
        "(CASE WHEN status = 'printing' THEN COALESCE( \
            NOW() - GREATEST(print_job.claimed_at, \
              (SELECT MAX(d.printed_at) FROM print_job d \
               WHERE d.claimed_by = print_job.claimed_by \
                 AND d.claimed_printer = print_job.claimed_printer AND d.status = 'done')) \
            > ({}::int + {}::int * (SELECT MAX(COALESCE(b.pages_est, 1)) FROM print_job b \
               WHERE b.claimed_by = print_job.claimed_by \
                 AND b.claimed_printer = print_job.claimed_printer AND b.status = 'printing')) \
              * INTERVAL '1 second', false) \
          ELSE false END)",
        p.bind(STALL_SECS),
        p.bind(STALL_PAGE_SECS)
    )
}

/// Whether the printing job's printer looks stuck ([`When::Stalled`]), as SQL
/// over an unaliased `print_job` row; false for a job in any other state.
pub fn stalled_sql(p: &mut Params) -> String {
    let overdue = overdue_sql(p);
    let online = holder_online_sql(p);
    format!(
        "(CASE WHEN status = 'printing' THEN {overdue} \
          OR NOT {online} \
          OR EXISTS (SELECT 1 FROM print_station s, jsonb_array_elements(s.printers) e \
                WHERE s.name = print_job.claimed_by \
                  AND e->>'name' = print_job.claimed_printer AND e->>'state' = 'error') \
          ELSE false END)"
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
            Self::Pin => Change::Pin { target: None },
        }
    }
}

/// The staff moves the edge table lets a job in `status` take now, given
/// whether its printer looks stuck, so the queue offers only those.
pub fn staff_moves(status: JobStatus, stalled: bool) -> Vec<StaffMove> {
    StaffMove::ALL
        .into_iter()
        .filter(|m| {
            m.change().edge().0.iter().any(|edge| {
                edge.from == status
                    && match edge.when {
                        When::Always => true,
                        // Only a station's claim waits for another to lapse.
                        When::ClaimLapsed => false,
                        When::Stalled => stalled,
                    }
            })
        })
        .collect()
}

/// Whether a job may print on one of `station`'s `printers`, an SQL list of
/// printer names: an unpinned job prints anywhere, a pinned one only on its
/// station's printer of that name, since two stations may both have a "main".
fn fits_printer(p: &mut Params, station: &str, printers: &str) -> String {
    format!(
        "(target_printer IS NULL OR (target_station = {} AND target_printer IN ({printers})))",
        p.bind(station.to_string())
    )
}

/// `names` as an SQL list.
fn name_list(p: &mut Params, names: &[String]) -> String {
    format!(
        "SELECT jsonb_array_elements_text({}::jsonb)",
        p.bind(serde_json::Value::from(names.to_vec()))
    )
}

/// `None` emits a literal NULL rather than a bound parameter.
pub(crate) fn bind_opt<T: Into<serde_json::Value>>(p: &mut Params, v: Option<T>) -> String {
    match v {
        Some(v) => p.bind(v),
        None => "NULL".to_string(),
    }
}

/// The room the job's contestant sits in, trimmed and case-folded, as SQL.
pub(crate) const ROOM_KEY: &str = "(SELECT lower(btrim(cu.room)) FROM contest_user cu \
     WHERE cu.contest_id = print_job.contest_id AND cu.user_id = print_job.user_id)";

/// Whether the station `route` describes prints the job's room: a pinned
/// job goes by its pin alone; otherwise a station listing rooms takes its
/// rooms' jobs, and one listing none every other job, those of contestants
/// with no room included. Rooms compare trimmed and case-folded.
pub(crate) fn routes_room(p: &mut Params, route: &RoomRoute) -> String {
    if !route.own.is_empty() {
        return format!(
            "(target_printer IS NOT NULL OR {ROOM_KEY} IN ({}))",
            name_list(p, &route.own)
        );
    }
    let mut elsewhere = Vec::new();
    if !route.listed.is_empty() {
        elsewhere.push(format!(
            "COALESCE({ROOM_KEY} NOT IN ({}), TRUE)",
            name_list(p, &route.listed)
        ));
    }
    for (contest, rooms) in route.contests.iter().filter(|(_, r)| !r.is_empty()) {
        elsewhere.push(format!(
            "(contest_id IS DISTINCT FROM {} OR COALESCE({ROOM_KEY} NOT IN ({}), TRUE))",
            p.bind(*contest),
            name_list(p, rooms)
        ));
    }
    if elsewhere.is_empty() {
        "TRUE".to_string()
    } else {
        format!(
            "(target_printer IS NOT NULL OR ({}))",
            elsewhere.join(" AND ")
        )
    }
}

/// Whether one of `station`'s `printers` may take the job, whatever state it
/// is in: the pin and the room, never NULL.
pub(crate) fn takes(
    p: &mut Params,
    station: &str,
    printers: &[String],
    route: &RoomRoute,
) -> String {
    let printers = name_list(p, printers);
    format!(
        "COALESCE({} AND {}, false)",
        fits_printer(p, station, &printers),
        routes_room(p, route)
    )
}

/// The predicate selecting jobs `station` may claim now onto one of
/// `printers`, for listing.
pub(crate) fn claimable(
    p: &mut Params,
    station: &str,
    printers: &[String],
    route: &RoomRoute,
) -> String {
    let sources = Change::Claim {
        station,
        printer: "",
        route,
        claim_id: "",
    }
    .sources(p);
    format!("({sources}) AND {}", takes(p, station, printers, route))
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
        let pin = Change::Pin { target: None };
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
        assert_eq!(staff_moves(PendingApproval, false), vec![Approve, Cancel]);
        assert_eq!(staff_moves(Pending, false), vec![Cancel, Pin]);
        assert_eq!(staff_moves(Claimed, true), vec![Cancel]);
        assert_eq!(staff_moves(Printing, false), vec![Cancel]);
        assert_eq!(staff_moves(Printing, true), vec![Cancel, Reprint]);
        assert_eq!(staff_moves(Done, false), vec![Reprint, Pin]);
        assert_eq!(staff_moves(Failed, false), vec![Cancel, Reprint, Pin]);
        assert_eq!(staff_moves(Canceled, true), vec![]);
    }

    #[test]
    fn only_approval_releases_a_job_held_for_approval() {
        let staff_moves = [
            Change::Approve,
            Change::Cancel,
            Change::Reprint,
            Change::Pin { target: None },
        ];
        let releases: Vec<_> = staff_moves
            .into_iter()
            .filter(|c| allowed(*c, PendingApproval) && c.edge().1 != Canceled)
            .collect();
        assert_eq!(releases, vec![Change::Approve]);
    }

    #[test]
    fn only_a_claim_takes_over_a_held_job_and_only_once_its_claim_lapsed() {
        let claim = Change::Claim {
            station: "s",
            printer: "main",
            route: &RoomRoute::default(),
            claim_id: "c1",
        };
        let edge = claim.edge().0.iter().find(|e| e.from == Claimed);
        assert_eq!(edge.map(|e| e.when), Some(When::ClaimLapsed));
    }

    #[test]
    fn a_job_that_reached_a_printer_is_never_claimed_again_but_staff_can_resend_it() {
        let claim = Change::Claim {
            station: "s",
            printer: "main",
            route: &RoomRoute::default(),
            claim_id: "c1",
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
            Change::Pin { target: None },
            Change::Claim {
                station: "s",
                printer: "main",
                route: &RoomRoute::default(),
                claim_id: "c1",
            },
        ] {
            assert!(!allowed(change, Canceled), "{change:?}");
        }
    }

    #[test]
    fn a_report_requires_the_jobs_current_claim_and_nothing_else() {
        let mut p = Params::new();
        let change = Change::Report {
            claim_id: "c1",
            report: StationReport::Done,
            pages: Some(2),
            error: None,
            may_be_printed: false,
        };
        let sql = transition_sql(&mut p, 7, &change, None);
        assert!(sql.contains("AND claim_id = $"), "{sql}");
        assert!(
            !sql.contains("claimed_at <="),
            "a report on the current claim is accepted however late: {sql}"
        );
        assert!(
            sql.contains("printed_at = COALESCE(printed_at, NOW())"),
            "{sql}"
        );
        let args = p.into_args();
        assert!(args.contains(&serde_json::json!("c1")));
        assert!(args.contains(&serde_json::json!("done")));
    }

    /// A station resends a report whose answer it lost. The repeat finds the
    /// job already in that state and is accepted, so the station prints the
    /// job it holds and does not log a printed job as lost. A report never
    /// moves a finished job to the other ending.
    #[test]
    fn the_holding_stations_repeated_report_is_accepted_and_never_changes_the_ending() {
        let report = |report| Change::Report {
            claim_id: "c1",
            report,
            pages: None,
            error: None,
            may_be_printed: false,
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
            claim_id: "c1",
            report: StationReport::Printing,
            pages: None,
            error: None,
            may_be_printed: false,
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
            claim_id: "c1",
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
            claim_id: "c1",
        };
        let sql = transition_sql(&mut p, 7, &change, None);
        assert!(
            sql.contains("AND (target_printer IS NULL OR (target_station = $"),
            "{sql}"
        );
    }

    #[test]
    fn requeueing_clears_every_field_of_the_previous_run() {
        let printer = PrinterRef {
            station: "global/hall".into(),
            printer: "x".into(),
        };
        for change in [
            Change::Reprint,
            Change::Pin {
                target: Some(&printer),
            },
        ] {
            let mut p = Params::new();
            let sql = transition_sql(&mut p, 1, &change, None);
            for col in [
                "claim_id",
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
            claim_id: "c1",
            report: StationReport::Returned,
            pages: None,
            error: Some("printer 'main' jammed"),
            may_be_printed: false,
        };
        assert_eq!(returned.edge().1, Pending);
        assert!(allowed(returned, Claimed));
        assert!(allowed(returned, Printing));
        assert!(!allowed(returned, Done));
        let mut p = Params::new();
        let sql = transition_sql(&mut p, 1, &returned, None);
        for col in ["claimed_by", "claimed_printer", "claimed_at"] {
            assert!(sql.contains(&format!("{col} = NULL")), "{sql}");
        }
        assert!(!sql.contains("error = NULL"), "{sql}");
        assert!(!sql.contains("target_printer"), "a pin stays: {sql}");
        assert!(
            allowed(returned, Pending) && !sql.contains("claim_id = NULL"),
            "a repeated return is known by its claim: {sql}"
        );
    }

    #[test]
    fn a_return_is_counted_once_and_a_reprint_starts_afresh() {
        let returned = Change::Report {
            claim_id: "c1",
            report: StationReport::Returned,
            pages: None,
            error: None,
            may_be_printed: false,
        };
        let sql = |change| transition_sql(&mut Params::new(), 1, change, None);
        assert!(sql(&returned).contains("returns = returns + (status <> 'pending')::int"));
        assert!(sql(&Change::Reprint).contains("returns = 0"));
    }

    #[test]
    fn a_claim_never_lands_on_a_printer_reported_in_error() {
        let mut p = Params::new();
        let change = Change::Claim {
            station: "global/hall",
            printer: "main",
            route: &RoomRoute::default(),
            claim_id: "c1",
        };
        let sql = transition_sql(&mut p, 7, &change, None);
        assert!(sql.contains("e->>'state' = 'error'"), "{sql}");
    }

    #[test]
    fn a_station_takes_its_rooms_or_every_room_no_station_names() {
        let own = RoomRoute {
            own: vec!["hall a".into()],
            listed: vec!["hall a".into(), "hall b".into()],
            contests: Vec::new(),
        };
        let rest = RoomRoute {
            own: Vec::new(),
            listed: own.listed.clone(),
            contests: vec![(3, vec!["hall c".into()]), (4, Vec::new())],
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
        assert_eq!(
            sql.matches("contest_id IS DISTINCT FROM").count(),
            1,
            "the rooms contest 3's own stations list are theirs: {sql}"
        );
        assert_eq!(routes_room(&mut p, &RoomRoute::default()), "TRUE");
    }
}
