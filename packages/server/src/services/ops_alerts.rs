//! The alerts of the operations view: what needs an administrator now,
//! decided from the overview's figures by one pure rule ([`assess`]), so
//! every administrator, and every browser that notifies one, sees the same
//! alerts. The thresholds are the defaults a contest of thousands needs; a
//! verdict a contestant waits minutes for is already an incident.

use crate::models::system::{AlertKind, AlertSeverity, FleetIntake, OpsAlert};
use crate::services::ops_pulse::Minute;

/// The 95th percentile verdict wait, in seconds, that warns, and that is
/// critical.
pub const SLOW_WARNING_SECS: f64 = 60.0;
pub const SLOW_CRITICAL_SECS: f64 = 180.0;
/// The oldest submission's wait, in seconds, that warns, and that is
/// critical.
pub const WAITING_WARNING_SECS: f64 = 120.0;
pub const WAITING_CRITICAL_SECS: f64 = 300.0;
/// System errors in the error window that are critical (one warns).
pub const SYSTEM_ERRORS_CRITICAL: u64 = 10;
/// Users cut off from the server that warn, and that are critical: one
/// machine is the machine, a few at once is a room or the platform.
pub const UNREACHABLE_WARNING: u64 = 3;
pub const UNREACHABLE_CRITICAL: u64 = 20;
/// Complete minutes the backlog's growth is summed over, and the growth (and
/// backlog) that warns.
pub const BEHIND_MINUTES: usize = 5;
pub const BEHIND_GROWTH: u64 = 30;

/// What [`assess`] reads.
#[derive(Debug, Clone, Default)]
pub struct Inputs<'a> {
    pub queue_unreachable: bool,
    pub intake: Option<FleetIntake>,
    pub offline_workers: u64,
    pub incompatible_workers: u64,
    pub latency_p95_secs: Option<f64>,
    pub oldest_waiting_secs: Option<f64>,
    pub system_errors: u64,
    /// The pulse's per-minute trend, the current partial minute last.
    pub trend: &'a [Minute],
    /// Submissions queued and not held or parked.
    pub queued: u64,
    pub parked: u64,
    pub dead_letters: u64,
    pub servers_not_ready: u64,
    pub servers_mixed: bool,
    /// A hold is in place. The trend counts held submissions as arriving
    /// and never judges them, so its growth says nothing; the oldest wait,
    /// which leaves held work out, still tells falling behind.
    pub held: bool,
    /// Users whose browsers could not reach the server, or got server
    /// errors, recently.
    pub unreachable_users: u64,
    pub open_reports: u64,
}

/// The alerts `inputs` call for, critical first, each kind at most once.
pub fn assess(inputs: &Inputs<'_>) -> Vec<OpsAlert> {
    use AlertKind as K;
    use AlertSeverity::{Critical, Warning};
    let mut alerts = Vec::new();
    let mut push = |kind, severity, count: Option<u64>, seconds: Option<f64>| {
        alerts.push(OpsAlert {
            kind,
            severity,
            count,
            seconds,
        });
    };

    if inputs.queue_unreachable {
        push(K::QueueUnreachable, Critical, None, None);
    } else {
        // The worker list is stale while the queue is unreachable.
        match inputs.intake {
            Some(FleetIntake::NoWorkers) => push(K::NoWorkers, Critical, None, None),
            Some(FleetIntake::NoneAccepting) => push(K::NoneAccepting, Critical, None, None),
            Some(FleetIntake::Accepting) | None => {}
        }
        if inputs.offline_workers > 0 {
            push(
                K::WorkersOffline,
                Warning,
                Some(inputs.offline_workers),
                None,
            );
        }
        if inputs.incompatible_workers > 0 {
            push(
                K::IncompatibleWorkers,
                Warning,
                Some(inputs.incompatible_workers),
                None,
            );
        }
    }
    if let Some(p95) = inputs.latency_p95_secs
        && p95 >= SLOW_WARNING_SECS
    {
        let severity = if p95 >= SLOW_CRITICAL_SECS {
            Critical
        } else {
            Warning
        };
        push(K::VerdictsSlow, severity, None, Some(p95));
    }
    if let Some(oldest) = inputs.oldest_waiting_secs
        && oldest >= WAITING_WARNING_SECS
    {
        let severity = if oldest >= WAITING_CRITICAL_SECS {
            Critical
        } else {
            Warning
        };
        push(K::OldestWaiting, severity, None, Some(oldest));
    }
    if !inputs.held
        && let Some(growth) = backlog_growth(inputs.trend)
        && growth >= BEHIND_GROWTH
        && inputs.queued >= BEHIND_GROWTH
    {
        push(K::FallingBehind, Warning, Some(growth), None);
    }
    if inputs.system_errors > 0 {
        let severity = if inputs.system_errors >= SYSTEM_ERRORS_CRITICAL {
            Critical
        } else {
            Warning
        };
        push(K::SystemErrors, severity, Some(inputs.system_errors), None);
    }
    if inputs.parked > 0 {
        push(K::SubmissionsParked, Warning, Some(inputs.parked), None);
    }
    if inputs.dead_letters > 0 {
        push(K::DeadLetters, Warning, Some(inputs.dead_letters), None);
    }
    if inputs.servers_not_ready > 0 {
        push(
            K::ServersNotReady,
            Warning,
            Some(inputs.servers_not_ready),
            None,
        );
    }
    if inputs.servers_mixed {
        push(K::ServersMixed, Warning, None, None);
    }
    if inputs.unreachable_users >= UNREACHABLE_WARNING {
        let severity = if inputs.unreachable_users >= UNREACHABLE_CRITICAL {
            Critical
        } else {
            Warning
        };
        push(
            K::ContestantsDisconnected,
            severity,
            Some(inputs.unreachable_users),
            None,
        );
    }
    if inputs.open_reports > 0 {
        push(
            K::TechnicalReports,
            Warning,
            Some(inputs.open_reports),
            None,
        );
    }
    alerts.sort_by_key(|a| a.severity);
    alerts
}

/// Submitted minus judged over the last [`BEHIND_MINUTES`] complete minutes
/// (the current, partial minute left out), when every one of them grew the
/// backlog; `None` otherwise.
fn backlog_growth(trend: &[Minute]) -> Option<u64> {
    let complete = trend.len().checked_sub(1)?;
    let window = trend.get(complete.checked_sub(BEHIND_MINUTES)?..complete)?;
    window
        .iter()
        .all(|m| m.submitted > m.judged)
        .then(|| window.iter().map(|m| (m.submitted - m.judged) as u64).sum())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minute(submitted: i64, judged: i64) -> Minute {
        Minute {
            minute: chrono::DateTime::UNIX_EPOCH,
            submitted,
            judged,
            p95_secs: None,
            system_errors: 0,
        }
    }

    fn kinds(alerts: &[OpsAlert]) -> Vec<(AlertKind, AlertSeverity)> {
        alerts.iter().map(|a| (a.kind, a.severity)).collect()
    }

    #[test]
    fn a_healthy_fleet_raises_nothing() {
        let trend = vec![minute(10, 10); 10];
        let alerts = assess(&Inputs {
            intake: Some(FleetIntake::Accepting),
            latency_p95_secs: Some(8.0),
            oldest_waiting_secs: Some(3.0),
            trend: &trend,
            queued: 4,
            ..Default::default()
        });
        assert!(alerts.is_empty(), "{alerts:?}");
    }

    #[test]
    fn an_unreachable_queue_hides_the_stale_worker_alerts() {
        let alerts = assess(&Inputs {
            queue_unreachable: true,
            intake: Some(FleetIntake::NoWorkers),
            offline_workers: 3,
            ..Default::default()
        });
        assert_eq!(
            kinds(&alerts),
            [(AlertKind::QueueUnreachable, AlertSeverity::Critical)]
        );
    }

    #[test]
    fn thresholds_pick_the_severity_and_critical_comes_first() {
        let alerts = assess(&Inputs {
            intake: Some(FleetIntake::Accepting),
            dead_letters: 2,
            latency_p95_secs: Some(SLOW_WARNING_SECS),
            oldest_waiting_secs: Some(WAITING_CRITICAL_SECS),
            system_errors: 1,
            ..Default::default()
        });
        assert_eq!(
            kinds(&alerts),
            [
                (AlertKind::OldestWaiting, AlertSeverity::Critical),
                (AlertKind::VerdictsSlow, AlertSeverity::Warning),
                (AlertKind::SystemErrors, AlertSeverity::Warning),
                (AlertKind::DeadLetters, AlertSeverity::Warning),
            ]
        );
        let alerts = assess(&Inputs {
            system_errors: SYSTEM_ERRORS_CRITICAL,
            latency_p95_secs: Some(SLOW_WARNING_SECS - 0.1),
            ..Default::default()
        });
        assert_eq!(
            kinds(&alerts),
            [(AlertKind::SystemErrors, AlertSeverity::Critical)]
        );
    }

    #[test]
    fn falling_behind_needs_every_complete_minute_to_grow_the_backlog() {
        // Five complete minutes each adding 10, then the partial minute.
        let mut trend = vec![minute(5, 5); 4];
        trend.extend(vec![minute(20, 10); BEHIND_MINUTES]);
        trend.push(minute(0, 50));
        let behind = Inputs {
            trend: &trend,
            queued: 60,
            ..Default::default()
        };
        assert_eq!(
            assess(&behind),
            [OpsAlert {
                kind: AlertKind::FallingBehind,
                severity: AlertSeverity::Warning,
                count: Some(50),
                seconds: None,
            }]
        );
        assert!(
            assess(&Inputs {
                held: true,
                ..behind.clone()
            })
            .is_empty(),
            "a hold grows the backlog by design"
        );
        assert!(
            assess(&Inputs {
                queued: 5,
                ..behind.clone()
            })
            .is_empty(),
            "a small backlog is not behind"
        );
        trend[6] = minute(10, 10);
        assert!(
            assess(&Inputs {
                trend: &trend,
                queued: 60,
                ..Default::default()
            })
            .is_empty()
        );
    }

    #[test]
    fn one_cut_off_browser_is_that_machine_and_many_are_an_incident() {
        let at = |n| {
            kinds(&assess(&Inputs {
                unreachable_users: n,
                ..Default::default()
            }))
        };
        assert!(at(UNREACHABLE_WARNING - 1).is_empty());
        assert_eq!(
            at(UNREACHABLE_WARNING),
            [(AlertKind::ContestantsDisconnected, AlertSeverity::Warning)]
        );
        assert_eq!(
            at(UNREACHABLE_CRITICAL),
            [(AlertKind::ContestantsDisconnected, AlertSeverity::Critical)]
        );
    }

    #[test]
    fn a_short_trend_cannot_be_behind() {
        let trend = vec![minute(50, 0); BEHIND_MINUTES];
        assert_eq!(backlog_growth(&trend), None);
    }
}
