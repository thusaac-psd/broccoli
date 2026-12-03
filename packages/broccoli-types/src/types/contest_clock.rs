//! Contest time: the one rule that turns a wall instant into how far a
//! contest has run, with its pauses taken out.
//!
//! An organizer can pause a running contest (after an outage, say) and resume
//! it. While it is paused nobody submits and its clock stands still, so every
//! time measured on the contest's clock (a submission's elapsed time, a
//! penalty, where the scoreboard freeze starts, the end) moves later by the
//! time it stood paused. The host keeps each contest's pauses and hands them
//! to whoever reads the contest; [`ContestClock`] is the arithmetic, shared
//! by the host and every plugin so they all agree to the millisecond.
//!
//! Every instant is epoch milliseconds on the platform clock (the database's).

use serde::{Deserialize, Serialize};

/// One pause of a contest: from `started_ms` until `ended_ms`, still going
/// while `ended_ms` is `None`. A contest's pauses never overlap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct ContestPause {
    pub started_ms: i64,
    pub ended_ms: Option<i64>,
}

impl ContestPause {
    /// Milliseconds of this pause inside `[from_ms, until_ms)`; a pause still
    /// going runs until `until_ms`.
    fn overlap_ms(&self, from_ms: i64, until_ms: i64) -> i64 {
        let from = self.started_ms.max(from_ms);
        let until = self.ended_ms.map_or(until_ms, |end| end.min(until_ms));
        (until - from).max(0)
    }

    /// Milliseconds of this pause from `from_ms` on; a pause still going
    /// counts until `now_ms`.
    fn length_from_ms(&self, from_ms: i64, now_ms: i64) -> i64 {
        let from = self.started_ms.max(from_ms);
        (self.ended_ms.unwrap_or(now_ms) - from).max(0)
    }
}

/// A contest's pauses, oldest first, as the host stores them on the contest
/// row (`contest.pauses`) and hands them to plugins.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "sea-orm", derive(sea_orm::FromJsonQueryResult))]
#[serde(transparent)]
pub struct ContestPauses(pub Vec<ContestPause>);

/// A contest's clock: its scheduled start and end and its pauses.
///
/// Contest time starts at `start_ms` and stands still during every pause
/// after it. The contest runs for `end_ms - start_ms` of contest time, so it
/// ends at `end_ms` moved later by every pause so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContestClock {
    pub start_ms: i64,
    pub end_ms: i64,
    pub pauses: Vec<ContestPause>,
}

impl ContestClock {
    pub fn new(start_ms: i64, end_ms: i64, pauses: Vec<ContestPause>) -> Self {
        Self {
            start_ms,
            end_ms,
            pauses,
        }
    }

    /// The clock of a contestant who starts `offset_ms` late: the same
    /// length and pauses from a start and an end moved later by the offset,
    /// so they get the full length, and only the pauses after their own
    /// start move their end.
    pub fn with_offset(&self, offset_ms: i64) -> Self {
        Self {
            start_ms: self.start_ms + offset_ms,
            end_ms: self.end_ms + offset_ms,
            pauses: self.pauses.clone(),
        }
    }

    /// The contest time it runs for.
    pub fn duration_ms(&self) -> i64 {
        self.end_ms - self.start_ms
    }

    /// The contest time at wall instant `at_ms`: the time since the start
    /// with the pauses before `at_ms` taken out. Negative before the start;
    /// it stands still during a pause.
    pub fn elapsed_ms(&self, at_ms: i64) -> i64 {
        let paused: i64 = self
            .pauses
            .iter()
            .map(|p| p.overlap_ms(self.start_ms, at_ms))
            .sum();
        at_ms - self.start_ms - paused
    }

    /// Whether the contest is paused at `at_ms`.
    pub fn paused_at(&self, at_ms: i64) -> bool {
        self.pauses
            .iter()
            .any(|p| p.started_ms <= at_ms && p.ended_ms.is_none_or(|end| at_ms < end))
    }

    /// The pause still going, if any.
    pub fn open_pause(&self) -> Option<&ContestPause> {
        self.pauses.iter().find(|p| p.ended_ms.is_none())
    }

    /// How far every pause after the start moves the end, as of `now_ms`: a
    /// pause still going counts until `now_ms`.
    pub fn paused_total_ms(&self, now_ms: i64) -> i64 {
        self.pauses
            .iter()
            .map(|p| p.length_from_ms(self.start_ms, now_ms))
            .sum()
    }

    /// When the contest ends, as of `now_ms`: the scheduled end moved by
    /// every pause so far. While a pause goes on, the end moves with it.
    pub fn end_at_ms(&self, now_ms: i64) -> i64 {
        self.end_ms + self.paused_total_ms(now_ms)
    }

    /// The wall instant the contest time reaches `elapsed_ms`, as of
    /// `now_ms`: the instant `start_ms + elapsed_ms` moved by every pause
    /// that began before it was reached. A pause still going counts until
    /// `now_ms`.
    pub fn wall_ms(&self, elapsed_ms: i64, now_ms: i64) -> i64 {
        let mut pauses = self.pauses.clone();
        pauses.sort_by_key(|p| p.started_ms);
        let mut at = self.start_ms + elapsed_ms;
        for p in &pauses {
            let from = p.started_ms.max(self.start_ms);
            if from < at {
                at += p.length_from_ms(self.start_ms, now_ms);
            }
        }
        at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;
    /// The contest starts at minute 0 (epoch `T0`) and runs 300 minutes.
    const T0: i64 = 1_700_000_000_000;

    fn at(minute: i64) -> i64 {
        T0 + minute * MIN
    }

    fn pause(from: i64, until: Option<i64>) -> ContestPause {
        ContestPause {
            started_ms: at(from),
            ended_ms: until.map(at),
        }
    }

    fn clock(pauses: Vec<ContestPause>) -> ContestClock {
        ContestClock::new(at(0), at(300), pauses)
    }

    #[test]
    fn without_pauses_contest_time_is_wall_time_since_the_start() {
        let c = clock(vec![]);
        assert_eq!(c.duration_ms(), 300 * MIN);
        assert_eq!(c.elapsed_ms(at(-5)), -5 * MIN);
        assert_eq!(c.elapsed_ms(at(0)), 0);
        assert_eq!(c.elapsed_ms(at(120)), 120 * MIN);
        assert_eq!(c.end_at_ms(at(10)), at(300));
        assert!(!c.paused_at(at(10)));
    }

    #[test]
    fn a_closed_pause_stops_the_clock_and_moves_the_end() {
        // Paused from minute 100 to minute 130.
        let c = clock(vec![pause(100, Some(130))]);
        assert_eq!(c.elapsed_ms(at(99)), 99 * MIN);
        assert_eq!(c.elapsed_ms(at(100)), 100 * MIN);
        assert_eq!(c.elapsed_ms(at(115)), 100 * MIN);
        assert_eq!(c.elapsed_ms(at(130)), 100 * MIN);
        assert_eq!(c.elapsed_ms(at(131)), 101 * MIN);
        assert_eq!(c.end_at_ms(at(200)), at(330));
        assert_eq!(c.elapsed_ms(at(330)), 300 * MIN);
        assert!(c.paused_at(at(100)));
        assert!(c.paused_at(at(129)));
        assert!(!c.paused_at(at(130)));
        assert!(!c.paused_at(at(99)));
    }

    #[test]
    fn an_open_pause_holds_the_clock_and_the_end_moves_with_it() {
        let c = clock(vec![pause(100, None)]);
        assert!(c.paused_at(at(150)));
        assert_eq!(c.open_pause(), Some(&pause(100, None)));
        assert_eq!(c.elapsed_ms(at(150)), 100 * MIN);
        assert_eq!(c.end_at_ms(at(150)), at(350));
        assert_eq!(c.end_at_ms(at(160)), at(360));
    }

    #[test]
    fn pauses_add_up() {
        let c = clock(vec![pause(10, Some(20)), pause(50, Some(55))]);
        assert_eq!(c.elapsed_ms(at(15)), 10 * MIN);
        assert_eq!(c.elapsed_ms(at(30)), 20 * MIN);
        assert_eq!(c.elapsed_ms(at(60)), 45 * MIN);
        assert_eq!(c.end_at_ms(at(60)), at(315));
    }

    #[test]
    fn a_pause_across_the_scheduled_end_carries_the_contest_past_it() {
        // Paused at minute 290 of 300 and resumed at minute 320: 10 minutes
        // remain, so the contest ends at minute 330.
        let open = clock(vec![pause(290, None)]);
        assert_eq!(open.end_at_ms(at(310)), at(320));
        assert!(open.end_at_ms(at(310)) > at(310));
        let closed = clock(vec![pause(290, Some(320))]);
        assert_eq!(closed.end_at_ms(at(325)), at(330));
        assert_eq!(closed.elapsed_ms(at(325)), 295 * MIN);
    }

    #[test]
    fn a_pause_before_the_start_counts_only_from_the_start() {
        let c = clock(vec![pause(-10, Some(5))]);
        assert_eq!(c.elapsed_ms(at(10)), 5 * MIN);
        assert_eq!(c.end_at_ms(at(10)), at(305));
    }

    #[test]
    fn wall_ms_inverts_elapsed_ms() {
        // A freeze at contest minute 240 with a pause at minute 100 to 130
        // starts at wall minute 270, and one during the freeze moves the end
        // but not the freeze start.
        let c = clock(vec![pause(100, Some(130)), pause(280, Some(290))]);
        assert_eq!(c.wall_ms(240 * MIN, at(300)), at(270));
        assert_eq!(c.wall_ms(300 * MIN, at(300)), at(340));
        assert_eq!(c.end_at_ms(at(300)), at(340));
        for minute in [0, 50, 99, 131, 250, 279, 291, 339] {
            assert_eq!(
                c.wall_ms(c.elapsed_ms(at(minute)), at(400)),
                at(minute),
                "minute {minute}"
            );
        }
    }

    #[test]
    fn a_late_start_gets_the_full_length_and_only_its_own_pauses() {
        // Starts 20 minutes late. A pause at minute 10 to 15 came before
        // their start; one at minute 100 to 130 stops their clock too.
        let c = clock(vec![pause(10, Some(15)), pause(100, Some(130))]);
        let late = c.with_offset(20 * MIN);
        assert_eq!(late.duration_ms(), 300 * MIN);
        assert_eq!(late.elapsed_ms(at(20)), 0);
        assert_eq!(late.elapsed_ms(at(10)), -10 * MIN);
        assert_eq!(late.elapsed_ms(at(100)), 80 * MIN);
        assert_eq!(late.elapsed_ms(at(140)), 90 * MIN);
        assert_eq!(late.end_at_ms(at(200)), at(350));
        assert_eq!(late.elapsed_ms(at(350)), 300 * MIN);
        // The contest's own end moves by both pauses.
        assert_eq!(c.end_at_ms(at(200)), at(335));
        assert_eq!(c.with_offset(0), c);
    }

    #[test]
    fn pauses_are_stored_as_a_plain_json_array() {
        let pauses = ContestPauses(vec![pause(1, Some(2)), pause(3, None)]);
        let json = serde_json::to_value(&pauses).unwrap();
        assert_eq!(
            json,
            serde_json::json!([
                {"started_ms": at(1), "ended_ms": at(2)},
                {"started_ms": at(3), "ended_ms": null},
            ])
        );
        let back: ContestPauses = serde_json::from_value(json).unwrap();
        assert_eq!(back, pauses);
    }
}
