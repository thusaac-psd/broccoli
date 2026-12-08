//! The `balloons` config namespace, at contest scope.

use broccoli_server_sdk::{Host, error::SdkError};
use serde::Deserialize;

use crate::board::ContestRow;

pub const NAMESPACE: &str = "balloons";

/// The `balloons` namespace. Its defaults and bounds live in its schema in
/// `plugin.toml`; the host fills the defaults in, so every field is present.
#[derive(Debug, Clone, Deserialize)]
pub struct BalloonConfig {
    /// Whether runners see the queue of this contest.
    pub enabled: bool,
    /// Balloons for solves in this many last minutes of the contest wait until
    /// it ends; 0 holds none. After [`load`], the hold the contest applies
    /// ([`hold_minutes_for`]), not the raw setting.
    pub hold_last_minutes: i32,
}

/// The hold, in minutes, of a contest lasting `duration_ms`. A saved hold
/// stands as set. The schema's default (60, the same as the ICPC scoreboard
/// freeze's) applies only when it is at most half the contest, the rule the
/// freeze's default follows too: a contest that never set either holds the
/// balloons of exactly the solves its board hides, and a short round with a
/// live board holds none.
pub fn hold_minutes_for(hold_minutes: i32, saved: bool, duration_ms: i64) -> i32 {
    if !saved && i64::from(hold_minutes) * 60_000 * 2 > duration_ms {
        0
    } else {
        hold_minutes
    }
}

/// The config of `contest`, its hold resolved for the contest's length.
pub fn load(host: &Host, contest: &ContestRow) -> Result<BalloonConfig, SdkError> {
    let result = host.config.get_contest(contest.id, NAMESPACE)?;
    let mut config: BalloonConfig = result.parse()?;
    let saved = result
        .stored
        .as_ref()
        .is_some_and(|stored| stored.get("hold_last_minutes").is_some());
    config.hold_last_minutes = hold_minutes_for(
        config.hold_last_minutes,
        saved,
        contest.time.clock.duration_ms(),
    );
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;

    #[test]
    fn the_default_hold_matches_the_default_freeze() {
        // A five-hour round that set nothing holds the last hour.
        assert_eq!(hold_minutes_for(60, false, 300 * MIN), 60);
        // Exactly half the contest still holds.
        assert_eq!(hold_minutes_for(60, false, 120 * MIN), 60);
    }

    #[test]
    fn a_short_round_that_set_nothing_holds_none() {
        assert_eq!(hold_minutes_for(60, false, 90 * MIN), 0);
    }

    #[test]
    fn a_saved_hold_stands_as_set() {
        assert_eq!(hold_minutes_for(60, true, 90 * MIN), 60);
        assert_eq!(hold_minutes_for(0, true, 300 * MIN), 0);
        assert_eq!(hold_minutes_for(90, true, 300 * MIN), 90);
    }
}
