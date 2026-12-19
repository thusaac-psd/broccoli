//! Whether a contest's results are held: the rule its contest type declares
//! ([`ResultsHold`]) and the value a route reads from it now
//! ([`ResultsHeld`]).
//!
//! A contest type answers its `results_hold` query with the rule, never a
//! boolean: the host works the value out on each request from the rule, the
//! contest's length as it stands and the clock, so the instant a hold starts
//! the next request reads it held, whatever the host has cached.

use serde::{Deserialize, Serialize};

use super::ContestClock;

/// The minutes a contest holds by default when the contest type keeps no
/// saved value: an hour, applied only when it is at most half the contest.
pub const DEFAULT_HOLD_MINUTES: i32 = 60;

/// What the host's `results_hold` query asks a contest type about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResultsHoldQuery {
    pub contest_id: i32,
}

/// How a contest type holds a contest's results back from the public.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ResultsHold {
    /// Results are public as they come.
    Never,
    /// Results are never public while this rule stands.
    Always,
    /// Held until the contest ends, then public.
    UntilEnd,
    /// Held from `minutes` before the end until staff reveal them, the end
    /// included. `opened_ms`, the contest time a hold already open started
    /// at, keeps it there: an end moved later while it is open makes the
    /// hold longer and never shows what it held.
    LastMinutes {
        minutes: i32,
        revealed: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opened_ms: Option<i64>,
    },
}

/// Whether a contest's results are held now, as a route that asks for it
/// reads it. A reader that shows something only while results are public
/// treats `Unknown` as `Held`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ResultsHeld {
    /// By the contest type's rule, results are held now.
    Held,
    /// By that rule, they are public.
    Open,
    /// The contest type declares no rule, or its answer failed or came too
    /// late.
    Unknown,
}

impl ResultsHeld {
    /// Whether results are known to be public: `Unknown` is not.
    pub fn is_open(self) -> bool {
        self == Self::Open
    }
}

/// The minutes a contest holds: a saved value stands; with none saved, the
/// default hour, when it is at most half the contest, else none.
pub fn hold_minutes(saved: Option<i32>, duration_ms: i64) -> i32 {
    match saved {
        Some(minutes) => minutes,
        None if i64::from(DEFAULT_HOLD_MINUTES) * 60_000 * 2 > duration_ms => 0,
        None => DEFAULT_HOLD_MINUTES,
    }
}

/// The contest time a hold of the last `minutes` starts at, from the
/// contest's length as it stands: `i64::MAX` when nothing is held.
pub fn hold_from_ms(minutes: i32, duration_ms: i64) -> i64 {
    if minutes > 0 {
        (duration_ms - i64::from(minutes) * 60_000).max(0)
    } else {
        i64::MAX
    }
}

impl ResultsHold {
    /// Whether this rule holds results at wall instant `now_ms` of a contest
    /// on `clock`.
    ///
    /// - `Never` and `Always` hold the same at every instant.
    /// - `UntilEnd` holds until the contest ends, and from before it starts.
    /// - `LastMinutes` holds from its window to the reveal, after the end
    ///   too; before the start it holds only when its window takes in the
    ///   whole contest. Its window opens at the contest's length as it
    ///   stands less `minutes`, or where it already opened, if earlier.
    pub fn holds_at(self, clock: &ContestClock, now_ms: i64) -> bool {
        let ended = now_ms >= clock.end_at_ms(now_ms);
        match self {
            Self::Never => false,
            Self::Always => true,
            Self::UntilEnd => !ended,
            Self::LastMinutes { revealed: true, .. } => false,
            Self::LastMinutes {
                minutes, opened_ms, ..
            } => {
                if minutes <= 0 {
                    return false;
                }
                let from =
                    hold_from_ms(minutes, clock.duration_ms()).min(opened_ms.unwrap_or(i64::MAX));
                ended || clock.elapsed_ms(now_ms).max(0) >= from
            }
        }
    }

    /// The value a route reads at `now_ms`.
    pub fn at(self, clock: &ContestClock, now_ms: i64) -> ResultsHeld {
        if self.holds_at(clock, now_ms) {
            ResultsHeld::Held
        } else {
            ResultsHeld::Open
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;
    /// A five-hour contest starting at wall time 1000 minutes.
    fn clock() -> ContestClock {
        ContestClock::new(1000 * MIN, 1300 * MIN, Vec::new())
    }
    /// The wall instant `minutes` into the contest.
    fn at(minutes: i64) -> i64 {
        1000 * MIN + minutes * MIN
    }
    const FREEZE: ResultsHold = ResultsHold::LastMinutes {
        minutes: 60,
        revealed: false,
        opened_ms: None,
    };

    #[test]
    fn a_freeze_holds_from_its_window_through_the_end_until_revealed() {
        assert_eq!(
            FREEZE.at(&clock(), at(-30)),
            ResultsHeld::Open,
            "before start"
        );
        assert_eq!(FREEZE.at(&clock(), at(239)), ResultsHeld::Open);
        assert_eq!(
            FREEZE.at(&clock(), at(240)),
            ResultsHeld::Held,
            "the window"
        );
        assert_eq!(FREEZE.at(&clock(), at(299)), ResultsHeld::Held);
        assert_eq!(
            FREEZE.at(&clock(), at(300)),
            ResultsHeld::Held,
            "after the end"
        );
        assert_eq!(FREEZE.at(&clock(), at(900)), ResultsHeld::Held);
        let revealed = ResultsHold::LastMinutes {
            minutes: 60,
            revealed: true,
            opened_ms: None,
        };
        assert_eq!(revealed.at(&clock(), at(301)), ResultsHeld::Open);
    }

    #[test]
    fn an_end_moved_later_before_the_window_moves_it_and_after_keeps_it() {
        // Extended by 30 minutes: before the window opened, it opens at 270.
        let extended = ContestClock::new(1000 * MIN, 1330 * MIN, Vec::new());
        assert_eq!(FREEZE.at(&clock(), at(200)), ResultsHeld::Open);
        assert_eq!(FREEZE.at(&extended, at(250)), ResultsHeld::Open);
        assert_eq!(FREEZE.at(&extended, at(270)), ResultsHeld::Held);
        // At minute 250, inside the window that opened at 240: it stays open
        // from 240, so nothing it held shows.
        let opened = ResultsHold::LastMinutes {
            minutes: 60,
            revealed: false,
            opened_ms: Some(240 * MIN),
        };
        assert_eq!(opened.at(&extended, at(250)), ResultsHeld::Held);
        assert_eq!(opened.at(&extended, at(329)), ResultsHeld::Held);
        assert_eq!(opened.at(&extended, at(239)), ResultsHeld::Open);
    }

    #[test]
    fn a_freeze_over_the_whole_contest_holds_before_the_start() {
        let whole = ResultsHold::LastMinutes {
            minutes: 300,
            revealed: false,
            opened_ms: None,
        };
        assert_eq!(whole.at(&clock(), at(-30)), ResultsHeld::Held);
        let none = ResultsHold::LastMinutes {
            minutes: 0,
            revealed: false,
            opened_ms: Some(0),
        };
        assert_eq!(none.at(&clock(), at(299)), ResultsHeld::Open);
        assert_eq!(none.at(&clock(), at(301)), ResultsHeld::Open);
    }

    #[test]
    fn every_rule_before_during_and_after() {
        let each = |rule: ResultsHold| {
            [-30, 100, 400].map(|minute| rule.at(&clock(), at(minute)) == ResultsHeld::Held)
        };
        assert_eq!(each(ResultsHold::Never), [false, false, false]);
        assert_eq!(each(ResultsHold::Always), [true, true, true]);
        assert_eq!(each(ResultsHold::UntilEnd), [true, true, false]);
    }

    #[test]
    fn a_pause_moves_the_window_and_the_end_with_it() {
        let paused = ContestClock::new(
            1000 * MIN,
            1300 * MIN,
            vec![super::super::ContestPause {
                started_ms: at(100),
                ended_ms: Some(at(110)),
            }],
        );
        // Ten paused minutes: contest minute 240 is wall minute 250.
        assert_eq!(FREEZE.at(&paused, at(249)), ResultsHeld::Open);
        assert_eq!(FREEZE.at(&paused, at(250)), ResultsHeld::Held);
        assert_eq!(
            ResultsHold::UntilEnd.at(&paused, at(305)),
            ResultsHeld::Held
        );
        assert_eq!(
            ResultsHold::UntilEnd.at(&paused, at(310)),
            ResultsHeld::Open
        );
    }

    #[test]
    fn the_default_hour_applies_only_to_a_contest_twice_as_long() {
        assert_eq!(hold_minutes(None, 300 * MIN), 60);
        assert_eq!(hold_minutes(None, 119 * MIN), 0);
        assert_eq!(hold_minutes(None, 120 * MIN), 60);
        assert_eq!(hold_minutes(Some(15), 30 * MIN), 15);
        assert_eq!(hold_from_ms(60, 300 * MIN), 240 * MIN);
        assert_eq!(hold_from_ms(0, 300 * MIN), i64::MAX);
        assert_eq!(hold_from_ms(400, 300 * MIN), 0);
    }

    #[test]
    fn the_rule_and_the_value_read_as_the_wire_says() {
        assert_eq!(
            serde_json::to_value(FREEZE).unwrap(),
            serde_json::json!({ "kind": "last_minutes", "minutes": 60, "revealed": false })
        );
        assert_eq!(
            serde_json::from_value::<ResultsHold>(serde_json::json!(
                { "kind": "last_minutes", "minutes": 60, "revealed": false, "opened_ms": 5 }
            ))
            .unwrap(),
            ResultsHold::LastMinutes {
                minutes: 60,
                revealed: false,
                opened_ms: Some(5)
            }
        );
        assert_eq!(
            serde_json::from_value::<ResultsHold>(serde_json::json!({ "kind": "until_end" }))
                .unwrap(),
            ResultsHold::UntilEnd
        );
        assert_eq!(
            serde_json::to_value(ResultsHeld::Unknown).unwrap(),
            serde_json::json!("unknown")
        );
    }
}
