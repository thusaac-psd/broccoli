pub mod info;
pub mod list;
pub mod problems;
pub mod register;

use clap::{Args, Subcommand};

#[derive(Args)]
pub struct ContestArgs {
    #[command(subcommand)]
    pub command: ContestCommand,
}

#[derive(Subcommand)]
pub enum ContestCommand {
    /// List available contests
    #[command(visible_alias = "ls")]
    List,
    /// Show contest details and your registration status
    #[command(visible_alias = "i", alias = "show")]
    Info(InfoArgs),
    /// Register for a contest
    #[command(visible_alias = "reg")]
    Register(RegisterArgs),
    /// Unregister from a contest
    #[command(visible_alias = "unreg")]
    Unregister(RegisterArgs),
    /// List or download contest problems
    #[command(visible_alias = "p", alias = "probs")]
    Problems(ProblemsArgs),
}

pub use info::InfoArgs;
pub use problems::ProblemsArgs;
pub use register::RegisterArgs;

use broccoli_cli_core::api::contest::{
    ContestPhase, ContestResponse, ContestTimeline, ContestUserContextResponse, ContestWindow,
};
use chrono::{DateTime, TimeDelta, Utc};

/// How a contest's phase reads in the terminal.
pub fn phase_label(phase: ContestPhase) -> &'static str {
    match phase {
        ContestPhase::Unactivated => "Not yet visible",
        ContestPhase::Upcoming => "Upcoming",
        ContestPhase::Running => "Running",
        ContestPhase::Ended => "Ended",
        ContestPhase::Deactivated => "Deactivated",
    }
}

/// The times a contestant's countdown reads: their own window when an
/// organizer has timed them apart (a late start, extra time, a pause of their
/// own), else the contest's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnTimes {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub paused_since: Option<DateTime<Utc>>,
}

impl OwnTimes {
    /// From the contest and, when it was read, the viewer's own context in
    /// it (`GET /contests/{id}/me`).
    pub fn of(contest: &ContestResponse, me: Option<&ContestUserContextResponse>) -> Self {
        Self::from_parts(
            contest.start_time,
            &contest.timeline,
            me.and_then(|me| me.window.as_ref()),
        )
    }

    fn from_parts(
        contest_start: DateTime<Utc>,
        timeline: &ContestTimeline,
        window: Option<&ContestWindow>,
    ) -> Self {
        match window {
            Some(window) => Self {
                start: window.starts_at,
                end: window.ends_at,
                // Their clock stops for the contest's pause and their own,
                // from whichever began first.
                paused_since: match (timeline.paused_since, window.paused_since) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                },
            },
            None => Self {
                start: contest_start,
                end: timeline.ends_at,
                paused_since: timeline.paused_since,
            },
        }
    }

    /// The contest's `phase` as the viewer lives it at `now`, the server's
    /// time: a late starter is still before the start of a running contest,
    /// and one with extra time still inside one that ended.
    pub fn phase(&self, phase: ContestPhase, now: DateTime<Utc>) -> ContestPhase {
        match phase {
            ContestPhase::Running | ContestPhase::Ended if now < self.start => {
                ContestPhase::Upcoming
            }
            ContestPhase::Ended if now < self.end => ContestPhase::Running,
            phase => phase,
        }
    }

    /// Where the viewer's own timeline stands at `now`, the server's time.
    pub fn countdown(&self, now: DateTime<Utc>) -> Countdown {
        Countdown::at(self.start, self.end, self.paused_since, now)
    }
}

/// Where a contest's timeline stands at `now`, the server's time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Countdown {
    /// Time left until the start.
    StartsIn(TimeDelta),
    /// Time left until the end.
    EndsIn(TimeDelta),
    /// The contest is paused with this much contest time left.
    Paused(TimeDelta),
    Ended,
}

impl Countdown {
    /// `end` is the contest's end with its finished pauses
    /// (`timeline.ends_at`), and `paused_since` its pause going on.
    pub fn at(
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        paused_since: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Self {
        if now < start {
            Self::StartsIn(start - now)
        } else if let Some(since) = paused_since {
            Self::Paused(end - since)
        } else if now < end {
            Self::EndsIn(end - now)
        } else {
            Self::Ended
        }
    }
}

/// A timestamp in this machine's time zone, labelled with its UTC offset:
/// a lab machine's zone may be wrong, and the label shows which one it is.
pub fn local_time(ts: &DateTime<Utc>) -> String {
    in_zone(ts, &chrono::Local)
}

fn in_zone<Tz: chrono::TimeZone>(ts: &DateTime<Utc>, zone: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    ts.with_timezone(zone)
        .format("%Y-%m-%d %H:%M UTC%:z")
        .to_string()
}

/// `1d 2h 3m`, `2h 3m` or `3m`: a span to the minute.
pub fn span_minutes(span: TimeDelta) -> String {
    let (days, hours, minutes) = (
        span.num_days(),
        span.num_hours() % 24,
        span.num_minutes() % 60,
    );
    if days > 0 {
        format!("{days}d {hours}h {minutes}m")
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}

#[cfg(test)]
mod tests {
    use super::{ContestPhase, ContestTimeline, ContestWindow, Countdown, OwnTimes};
    use chrono::{DateTime, TimeDelta, Utc};

    fn at(text: &str) -> DateTime<Utc> {
        text.parse().expect("RFC 3339")
    }

    fn timeline(ends_at: &str, paused_since: Option<&str>) -> ContestTimeline {
        ContestTimeline {
            ends_at: at(ends_at),
            paused_since: paused_since.map(at),
            closes_at: at("2026-01-01T15:00:00Z"),
            held_since: None,
        }
    }

    #[test]
    fn a_contestant_timed_apart_counts_down_their_own_window() {
        let contest = timeline("2026-01-01T13:00:00Z", None);
        let window = ContestWindow {
            starts_at: at("2026-01-01T10:15:00Z"),
            ends_at: at("2026-01-01T13:45:00Z"),
            paused_since: None,
        };
        let own = OwnTimes::from_parts(at("2026-01-01T10:00:00Z"), &contest, Some(&window));
        // A late starter is not running yet when the contest is.
        assert_eq!(
            own.countdown(at("2026-01-01T10:05:00Z")),
            Countdown::StartsIn(TimeDelta::minutes(10))
        );
        let phase = |phase, now| own.phase(phase, at(now));
        assert_eq!(
            phase(ContestPhase::Running, "2026-01-01T10:05:00Z"),
            ContestPhase::Upcoming
        );
        assert_eq!(
            phase(ContestPhase::Running, "2026-01-01T10:15:00Z"),
            ContestPhase::Running
        );
        assert_eq!(
            phase(ContestPhase::Ended, "2026-01-01T13:15:00Z"),
            ContestPhase::Running
        );
        assert_eq!(
            phase(ContestPhase::Ended, "2026-01-01T13:45:00Z"),
            ContestPhase::Ended
        );
        // Extra time: still running past the contest's end.
        assert_eq!(
            own.countdown(at("2026-01-01T13:15:00Z")),
            Countdown::EndsIn(TimeDelta::minutes(30))
        );
    }

    #[test]
    fn a_contestant_paused_alone_or_with_the_contest_counts_from_the_first_pause() {
        let window = ContestWindow {
            starts_at: at("2026-01-01T10:00:00Z"),
            ends_at: at("2026-01-01T13:00:00Z"),
            paused_since: Some(at("2026-01-01T11:00:00Z")),
        };
        let alone = OwnTimes::from_parts(
            at("2026-01-01T10:00:00Z"),
            &timeline("2026-01-01T13:00:00Z", None),
            Some(&window),
        );
        assert_eq!(
            alone.countdown(at("2026-01-01T11:30:00Z")),
            Countdown::Paused(TimeDelta::hours(2))
        );
        let both = OwnTimes::from_parts(
            at("2026-01-01T10:00:00Z"),
            &timeline("2026-01-01T13:00:00Z", Some("2026-01-01T10:30:00Z")),
            Some(&window),
        );
        assert_eq!(both.paused_since, Some(at("2026-01-01T10:30:00Z")));
    }

    #[test]
    fn without_a_window_the_contests_times_stand() {
        let own = OwnTimes::from_parts(
            at("2026-01-01T10:00:00Z"),
            &timeline("2026-01-01T13:00:00Z", None),
            None,
        );
        assert_eq!(own.start, at("2026-01-01T10:00:00Z"));
        assert_eq!(own.end, at("2026-01-01T13:00:00Z"));
    }

    use super::*;

    fn ts(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    #[test]
    fn a_time_says_which_zone_it_is_in() {
        let at = ts("2030-01-01T10:00:00Z");
        let beijing = chrono::FixedOffset::east_opt(8 * 3600).unwrap();
        assert_eq!(in_zone(&at, &beijing), "2030-01-01 18:00 UTC+08:00");
        assert_eq!(in_zone(&at, &Utc), "2030-01-01 10:00 UTC+00:00");
    }

    #[test]
    fn the_countdown_targets_the_start_then_the_end() {
        let (start, end) = (ts("2030-01-01T10:00:00Z"), ts("2030-01-01T15:00:00Z"));
        assert_eq!(
            Countdown::at(start, end, None, ts("2030-01-01T09:00:00Z")),
            Countdown::StartsIn(TimeDelta::hours(1))
        );
        assert_eq!(
            Countdown::at(start, end, None, start),
            Countdown::EndsIn(TimeDelta::hours(5))
        );
        assert_eq!(Countdown::at(start, end, None, end), Countdown::Ended);
        // Paused an hour in, with four hours left, however long it stays
        // paused; past the scheduled end too.
        let since = ts("2030-01-01T11:00:00Z");
        for now in [since, ts("2030-01-01T16:30:00Z")] {
            assert_eq!(
                Countdown::at(start, end, Some(since), now),
                Countdown::Paused(TimeDelta::hours(4))
            );
        }
    }

    #[test]
    fn spans_read_to_the_minute() {
        assert_eq!(span_minutes(TimeDelta::minutes(3)), "3m");
        assert_eq!(span_minutes(TimeDelta::minutes(123)), "2h 3m");
        assert_eq!(span_minutes(TimeDelta::minutes(24 * 60 + 61)), "1d 1h 1m");
    }
}
