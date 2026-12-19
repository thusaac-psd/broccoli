//! The delivery feed a venue plugin serves for broadcast overlays: what its
//! runners are carrying to the teams' seats now, and what they handed over
//! in the last [`HANDED_FOR_MS`], in one shape whatever is handed out, so a
//! floor map draws it without knowing the plugin. The plugin declares the
//! route as a `[[server.feeds]]` of kind [`KIND`], and a reader finds it by
//! that kind (`listContestFeeds`).
//!
//! A feed lists only what the public may know now: a hand-out for a result
//! the contest still holds back is never in it, not even as a count. A
//! reader also draws a hand-out only where the public board shows the
//! result, so a stale feed cannot put on air what the board does not show.

use serde::{Deserialize, Serialize};

/// The `kind` of a delivery feed in `[[server.feeds]]`.
pub const KIND: &str = "deliveries";

/// How long a handed hand-out stays in the feed.
pub const HANDED_FOR_MS: i64 = 120_000;

/// A contest's deliveries, as a broadcast reader may see them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryFeed {
    /// By team, then problem.
    pub deliveries: Vec<Delivery>,
}

/// One hand-out: a team's for one problem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delivery {
    pub user_id: i32,
    pub problem_id: i32,
    /// The problem's colour, `#rrggbb`, when the venue set one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub state: DeliveryState,
    /// When it was taken out ([`DeliveryState::Out`]) or handed over
    /// ([`DeliveryState::Handed`]), epoch milliseconds.
    pub at_ms: i64,
}

/// Where a hand-out is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryState {
    /// A runner is carrying it to the seat.
    Out,
    /// Handed over, within the last [`HANDED_FOR_MS`].
    Handed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_feed_reads_as_a_floor_map_expects_it() {
        let feed = DeliveryFeed {
            deliveries: vec![
                Delivery {
                    user_id: 3,
                    problem_id: 7,
                    color: Some("#ff0000".into()),
                    state: DeliveryState::Out,
                    at_ms: 1_000,
                },
                Delivery {
                    user_id: 4,
                    problem_id: 7,
                    color: None,
                    state: DeliveryState::Handed,
                    at_ms: 2_000,
                },
            ],
        };
        let json = serde_json::to_value(&feed).unwrap();
        assert_eq!(json["deliveries"][0]["state"], "out");
        assert_eq!(json["deliveries"][1]["state"], "handed");
        assert!(json["deliveries"][1].get("color").is_none());
        let back: DeliveryFeed = serde_json::from_value(json).unwrap();
        assert_eq!(back, feed);
    }
}
