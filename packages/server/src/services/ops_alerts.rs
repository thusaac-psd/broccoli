//! The alerts of the operations view: what needs an administrator now,
//! decided from the overview's figures by one pure rule ([`assess`]), so
//! every administrator, and every browser that notifies one, sees the same
//! alerts. The thresholds are the defaults a contest of thousands needs; a
//! verdict a contestant waits minutes for is already an incident.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::models::system::{AlertKind, AlertSeverity, FleetIntake, OpsAlert};
use crate::services::broadcast_watch::OnAir;
use crate::services::ops_pulse::Minute;
use crate::services::waiting_questions::Waiting;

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
/// Users cut off from the server just now that warn, and that are critical:
/// one machine is the machine, a few at once is a room or the platform.
/// These are floors. A large contest always has browsers dropping off Wi-Fi
/// and laptops going to sleep, so the count that alerts also has to stand
/// out from that background ([`unreachable_thresholds`]).
pub const UNREACHABLE_WARNING: u64 = 3;
pub const UNREACHABLE_CRITICAL: u64 = 20;
/// How many times the background rate the users cut off just now must reach
/// to warn, and to be critical.
pub const UNREACHABLE_WARNING_TIMES: u64 = 3;
pub const UNREACHABLE_CRITICAL_TIMES: u64 = 6;
/// Complete minutes the backlog's growth is summed over, and the growth (and
/// backlog) that warns.
pub const BEHIND_MINUTES: usize = 5;
pub const BEHIND_GROWTH: u64 = 30;
/// Seconds a question may wait on a judge before it is overdue and the
/// alert critical.
pub const QUESTION_OVERDUE_SECS: f64 = 15.0 * 60.0;

/// What [`assess`] reads.
#[derive(Debug, Clone, Default)]
pub struct Inputs<'a> {
    pub queue_unreachable: bool,
    pub intake: Option<FleetIntake>,
    pub offline_workers: u64,
    /// When the latest of them was last seen.
    pub newest_offline_at: Option<DateTime<Utc>>,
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
    /// When the latest unresolved one failed.
    pub newest_dead_letter_at: Option<DateTime<Utc>>,
    pub servers_not_ready: u64,
    pub servers_mixed: bool,
    /// A hold is in place. The trend counts held submissions as arriving
    /// and never judges them, so its growth says nothing; the oldest wait,
    /// which leaves held work out, still tells falling behind.
    pub held: bool,
    /// Users whose browsers could not reach the server, or got server
    /// errors, in the last `client_issues::BURST_MINUTES`.
    pub unreachable_users: u64,
    /// Users cut off in the rest of `client_issues::RECENT_MINUTES`, before
    /// those: the background `unreachable_users` has to stand out from.
    pub unreachable_before: u64,
    pub open_reports: u64,
    /// When the latest open report arrived.
    pub newest_report_at: Option<DateTime<Utc>>,
    /// The questions waiting on a judge.
    pub questions: Waiting,
    /// The broadcast sources on air that need an operator.
    pub on_air: OnAir,
}

/// The alerts `inputs` call for, critical first, each kind at most once.
pub fn assess(inputs: &Inputs<'_>) -> Vec<OpsAlert> {
    use AlertKind as K;
    use AlertSeverity::{Critical, Warning};
    let mut alerts = Vec::new();
    let mut push = |kind, severity, count: Option<u64>, seconds: Option<f64>| {
        alerts.push(OpsAlert {
            kind,
            topic: kind.topic(),
            severity,
            count,
            seconds,
            newest_at: match kind {
                K::WorkersOffline => inputs.newest_offline_at,
                K::DeadLetters => inputs.newest_dead_letter_at,
                K::TechnicalReports => inputs.newest_report_at,
                _ => None,
            },
            contest_id: None,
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
    let (unreachable_warning, unreachable_critical) =
        unreachable_thresholds(inputs.unreachable_before);
    if inputs.unreachable_users >= unreachable_warning {
        let severity = if inputs.unreachable_users >= unreachable_critical {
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
    let questions = &inputs.questions;
    if questions.count > 0 {
        let severity = if questions.oldest_secs.unwrap_or(0.0) >= QUESTION_OVERDUE_SECS {
            Critical
        } else {
            Warning
        };
        alerts.push(OpsAlert {
            kind: K::QuestionsWaiting,
            topic: K::QuestionsWaiting.topic(),
            severity,
            count: Some(questions.count),
            seconds: questions.oldest_secs,
            newest_at: questions.newest_at,
            contest_id: questions.contest_id,
        });
    }
    // Each names the contest when its sources are all in one.
    let on_air = &inputs.on_air;
    for (kind, severity, count, contest_id) in [
        (
            K::BroadcastSilent,
            Critical,
            on_air.silent,
            on_air.silent_contest,
        ),
        (
            K::BroadcastDegraded,
            Warning,
            on_air.degraded,
            on_air.degraded_contest,
        ),
        (
            K::BroadcastBehind,
            Warning,
            on_air.behind,
            on_air.behind_contest,
        ),
        (
            K::BroadcastNotStreaming,
            Warning,
            on_air.not_streaming,
            on_air.not_streaming_contest,
        ),
    ] {
        if count > 0 {
            alerts.push(OpsAlert {
                kind,
                topic: kind.topic(),
                severity,
                count: Some(count),
                seconds: None,
                newest_at: None,
                contest_id,
            });
        }
    }
    alerts.sort_by_key(|a| a.severity);
    alerts
}

/// The alerts of `alerts` a viewer holding the permissions `holds` answers
/// for may see (`AlertTopic::permission`).
pub fn for_viewer(alerts: Vec<OpsAlert>, holds: impl Fn(&str) -> bool) -> Vec<OpsAlert> {
    alerts
        .into_iter()
        .filter(|a| holds(a.topic.permission()))
        .collect()
}

/// What a check of the alerts remembers of one, to tell news by
/// ([`news`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    pub kind: AlertKind,
    pub severity: AlertSeverity,
    pub newest_at: Option<DateTime<Utc>>,
}

impl From<&OpsAlert> for Seen {
    fn from(alert: &OpsAlert) -> Self {
        Self {
            kind: alert.kind,
            severity: alert.severity,
            newest_at: alert.newest_at,
        }
    }
}

/// Minutes without a new dead letter after which the next one is news. A
/// broken plugin can fail work all contest long: a stream of dead letters is
/// one piece of news, told when it starts. The browsers use the same number
/// (`features/ops/alerts.ts`, `DEAD_LETTER_QUIET_MINUTES`), pinned by
/// `browsers_wait_as_long_between_dead_letters`.
pub const DEAD_LETTER_QUIET_MINUTES: i64 = 10;

/// How much later than the last one seen something new behind `kind` must
/// come to be news.
fn quiet(kind: AlertKind) -> chrono::Duration {
    match kind {
        AlertKind::DeadLetters => chrono::Duration::minutes(DEAD_LETTER_QUIET_MINUTES),
        _ => chrono::Duration::zero(),
    }
}

/// The alerts of `now` that are news after `before`: raised since, turned
/// critical since, or with something new since (a later `newest_at`, such
/// as another question while questions already wait, or another worker gone
/// offline while one already is). The browsers tell news by the same rule
/// (`features/ops/alerts.ts`, `newAlerts`).
pub fn news<'a>(before: &[Seen], now: &'a [OpsAlert]) -> Vec<&'a OpsAlert> {
    now.iter()
        .filter(|alert| {
            before
                .iter()
                .find(|seen| seen.kind == alert.kind)
                .is_none_or(|seen| {
                    alert.severity < seen.severity
                        || alert.newest_at.is_some_and(|at| {
                            seen.newest_at
                                .is_none_or(|was| at > was + quiet(alert.kind))
                        })
                })
        })
        .collect()
}

/// The users cut off just now that warn, and that are critical, given how
/// many were cut off in the minutes before (`before`).
///
/// `before` covers the part of `client_issues::RECENT_MINUTES` that precedes
/// the last `client_issues::BURST_MINUTES`; scaled to the length of the
/// burst window it is the background: what this contest's browsers do when
/// nothing is wrong. An outage is a count several times that, never under
/// the floors, so a contest of hundreds stays quiet through its ordinary
/// trickle and a room of three losing the network together still warns.
pub fn unreachable_thresholds(before: u64) -> (u64, u64) {
    use crate::services::client_issues::{BURST_MINUTES, RECENT_MINUTES};
    let burst = BURST_MINUTES as u64;
    let background_minutes = (RECENT_MINUTES - BURST_MINUTES) as u64;
    let times = |factor: u64| (before * burst * factor).div_ceil(background_minutes);
    (
        UNREACHABLE_WARNING.max(times(UNREACHABLE_WARNING_TIMES)),
        UNREACHABLE_CRITICAL.max(times(UNREACHABLE_CRITICAL_TIMES)),
    )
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

    /// The alerts of a platform with one worker offline since `offline` and a
    /// dead letter from `failed`, in seconds.
    fn standing(offline: i64, failed: i64) -> Vec<OpsAlert> {
        assess(&Inputs {
            intake: Some(FleetIntake::Accepting),
            offline_workers: 1,
            newest_offline_at: DateTime::from_timestamp(offline, 0),
            dead_letters: 1,
            newest_dead_letter_at: DateTime::from_timestamp(failed, 0),
            ..Default::default()
        })
    }

    fn told(before: &[OpsAlert], now: &[OpsAlert]) -> Vec<AlertKind> {
        let seen: Vec<Seen> = before.iter().map(Seen::from).collect();
        news(&seen, now).iter().map(|a| a.kind).collect()
    }

    #[test]
    fn another_worker_going_offline_is_news_while_one_already_is() {
        let before = standing(100, 100);
        assert_eq!(told(&before, &standing(100, 100)), []);
        assert_eq!(
            told(&before, &standing(130, 100)),
            [AlertKind::WorkersOffline]
        );
        // The latest one came back, an older one is still gone.
        assert_eq!(told(&before, &standing(50, 100)), []);
    }

    #[test]
    fn a_stream_of_dead_letters_is_news_once_until_it_pauses() {
        let quiet = DEAD_LETTER_QUIET_MINUTES * 60;
        assert_eq!(told(&standing(0, 0), &standing(0, quiet)), []);
        assert_eq!(
            told(&standing(0, quiet), &standing(0, 2 * quiet + 1)),
            [AlertKind::DeadLetters]
        );
    }

    #[test]
    fn browsers_wait_as_long_between_dead_letters() {
        let browser = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../web/src/features/ops/alerts.ts"
        ))
        .unwrap();
        assert!(browser.contains(&format!(
            "DEAD_LETTER_QUIET_MINUTES = {DEAD_LETTER_QUIET_MINUTES};"
        )));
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
                topic: crate::models::system::AlertTopic::System,
                severity: AlertSeverity::Warning,
                count: Some(50),
                seconds: None,
                newest_at: None,
                contest_id: None,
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

    /// The first hour of a contest of 630 teams: about 25 browsers dropped
    /// off in the twelve minutes before, a handful in the last three. That
    /// trickle is Wi-Fi and sleeping laptops, not an incident, and it used
    /// to sit at critical all day.
    #[test]
    fn a_large_contests_ordinary_trickle_of_disconnects_stays_quiet() {
        let at = |now, before| {
            kinds(&assess(&Inputs {
                unreachable_users: now,
                unreachable_before: before,
                ..Default::default()
            }))
        };
        assert_eq!(unreachable_thresholds(25), (19, 38));
        assert!(at(9, 25).is_empty());
        assert!(at(18, 25).is_empty());
        assert_eq!(
            at(19, 25),
            [(AlertKind::ContestantsDisconnected, AlertSeverity::Warning)]
        );
        assert_eq!(
            at(38, 25),
            [(AlertKind::ContestantsDisconnected, AlertSeverity::Critical)]
        );
        // Everyone dropping at once stands out from any background.
        assert_eq!(
            at(400, 25),
            [(AlertKind::ContestantsDisconnected, AlertSeverity::Critical)]
        );
    }

    #[test]
    fn a_quiet_background_leaves_the_floors_in_charge() {
        assert_eq!(
            unreachable_thresholds(0),
            (UNREACHABLE_WARNING, UNREACHABLE_CRITICAL)
        );
        assert_eq!(
            unreachable_thresholds(2),
            (UNREACHABLE_WARNING, UNREACHABLE_CRITICAL)
        );
    }

    #[test]
    fn waiting_questions_alert_judges_and_turn_critical_when_overdue() {
        let at = |oldest: f64| {
            assess(&Inputs {
                questions: Waiting {
                    count: 2,
                    oldest_secs: Some(oldest),
                    newest_at: Some(chrono::DateTime::UNIX_EPOCH),
                    contest_id: Some(4),
                },
                ..Default::default()
            })
        };
        let alerts = at(60.0);
        assert_eq!(
            kinds(&alerts),
            [(AlertKind::QuestionsWaiting, AlertSeverity::Warning)]
        );
        assert_eq!(alerts[0].contest_id, Some(4));
        assert_eq!(alerts[0].newest_at, Some(chrono::DateTime::UNIX_EPOCH));
        assert_eq!(
            kinds(&at(QUESTION_OVERDUE_SECS)),
            [(AlertKind::QuestionsWaiting, AlertSeverity::Critical)]
        );
        assert!(assess(&Inputs::default()).is_empty());
    }

    #[test]
    fn a_viewer_sees_only_the_alerts_their_permissions_answer_for() {
        use broccoli_server_sdk::permissions as perm;
        let alerts = assess(&Inputs {
            open_reports: 1,
            questions: Waiting {
                count: 1,
                oldest_secs: Some(1.0),
                ..Default::default()
            },
            ..Default::default()
        });
        let judge = for_viewer(alerts.clone(), |p| p == perm::CONTEST_MANAGE);
        assert_eq!(
            kinds(&judge),
            [(AlertKind::QuestionsWaiting, AlertSeverity::Warning)]
        );
        let ops = for_viewer(alerts, |p| p == perm::SYSTEM_VIEW);
        assert_eq!(
            kinds(&ops),
            [(AlertKind::TechnicalReports, AlertSeverity::Warning)]
        );
    }

    #[test]
    fn news_is_a_new_kind_an_escalation_or_something_sent_since() {
        let t = |secs| chrono::DateTime::from_timestamp(secs, 0);
        let alert = |kind: AlertKind, severity, newest_at| OpsAlert {
            kind,
            topic: kind.topic(),
            severity,
            count: Some(1),
            seconds: None,
            newest_at,
            contest_id: None,
        };
        let q = AlertKind::QuestionsWaiting;
        let before = [Seen {
            kind: q,
            severity: AlertSeverity::Warning,
            newest_at: t(100),
        }];
        let count = |now: &[OpsAlert]| news(&before, now).len();
        assert_eq!(count(&[alert(q, AlertSeverity::Warning, t(100))]), 0);
        assert_eq!(
            count(&[alert(q, AlertSeverity::Warning, t(50))]),
            0,
            "the latest question answered leaves an older one: not news"
        );
        assert_eq!(count(&[alert(q, AlertSeverity::Warning, t(200))]), 1);
        assert_eq!(count(&[alert(q, AlertSeverity::Critical, t(100))]), 1);
        assert_eq!(
            count(&[alert(AlertKind::DeadLetters, AlertSeverity::Warning, None)]),
            1
        );
        let calmer = [Seen {
            severity: AlertSeverity::Critical,
            ..before[0].clone()
        }];
        assert!(news(&calmer, &[alert(q, AlertSeverity::Warning, t(100))]).is_empty());
    }

    #[test]
    fn a_short_trend_cannot_be_behind() {
        let trend = vec![minute(50, 0); BEHIND_MINUTES];
        assert_eq!(backlog_growth(&trend), None);
    }

    #[test]
    fn on_air_sources_alert_by_how_they_stand_and_name_their_contest() {
        let alerts = assess(&Inputs {
            on_air: OnAir {
                silent: 2,
                silent_contest: Some(7),
                degraded: 3,
                degraded_contest: Some(8),
                behind: 1,
                behind_contest: None,
                not_streaming: 1,
                not_streaming_contest: Some(7),
            },
            ..Default::default()
        });
        let shown: Vec<_> = alerts
            .iter()
            .map(|a| (a.kind, a.severity, a.count, a.contest_id))
            .collect();
        assert_eq!(
            shown,
            [
                (
                    AlertKind::BroadcastSilent,
                    AlertSeverity::Critical,
                    Some(2),
                    Some(7)
                ),
                (
                    AlertKind::BroadcastDegraded,
                    AlertSeverity::Warning,
                    Some(3),
                    Some(8)
                ),
                (
                    AlertKind::BroadcastBehind,
                    AlertSeverity::Warning,
                    Some(1),
                    None
                ),
                (
                    AlertKind::BroadcastNotStreaming,
                    AlertSeverity::Warning,
                    Some(1),
                    Some(7)
                ),
            ]
        );
        assert!(assess(&Inputs::default()).is_empty());
    }
}
