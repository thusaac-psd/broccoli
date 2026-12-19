//! The delivery feed a venue plugin serves for broadcast overlays: what its
//! runners are carrying to the teams' seats now, and what has reached them,
//! in one shape whatever is handed out, so a floor map draws it without
//! knowing the plugin. The plugin declares the route as a
//! `[[server.feeds]]` of kind [`KIND`], and a reader finds it by that kind
//! (`listContestFeeds`).
//!
//! A feed lists only what the public may know now: a hand-out for a result
//! the contest still holds back is never in it, not even as a count. A
//! reader also draws a hand-out only where the public board shows the
//! result, so a stale feed cannot put on air what the board does not show.
//!
//! A feed of a whole contest runs to a hand-out per team and problem, so a
//! reader asks again with the [`DeliveryFeed::version`] it holds
//! (`?version=`), and while nothing changed the answer carries the version
//! alone.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The `kind` of a delivery feed in `[[server.feeds]]`.
pub const KIND: &str = "deliveries";

/// The query parameter a reader sends the version it holds in.
pub const VERSION_PARAM: &str = "version";

/// A contest's deliveries, as a broadcast reader may see them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryFeed {
    /// Moves whenever anything below does.
    pub version: String,
    /// Each problem's colour, `#rrggbb`, by problem id, for the problems the
    /// venue gave one. None while unchanged since the reader's version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colors: Option<BTreeMap<i32, String>>,
    /// By team, then problem. None while unchanged since the reader's
    /// version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deliveries: Option<Vec<Delivery>>,
}

/// One hand-out: a team's for one problem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delivery {
    pub user_id: i32,
    pub problem_id: i32,
    pub state: DeliveryState,
}

/// Where a hand-out is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryState {
    /// A runner is carrying it to the seat.
    Out,
    /// At the seat.
    Handed,
}

impl DeliveryFeed {
    /// The feed of `colors` and `deliveries` (sorted here), answered to a
    /// reader that holds version `held`: the version alone when it is this
    /// one.
    pub fn answer(
        colors: BTreeMap<i32, String>,
        mut deliveries: Vec<Delivery>,
        held: Option<&str>,
    ) -> Self {
        deliveries.sort_by_key(|d| (d.user_id, d.problem_id));
        let version = version_of(&colors, &deliveries);
        if held == Some(version.as_str()) {
            return Self {
                version,
                colors: None,
                deliveries: None,
            };
        }
        Self {
            version,
            colors: Some(colors),
            deliveries: Some(deliveries),
        }
    }
}

/// FNV-1a over the feed's content, in hex: the same content gives the same
/// version on every replica and release.
fn version_of(colors: &BTreeMap<i32, String>, deliveries: &[Delivery]) -> String {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = OFFSET;
    let mut eat = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(PRIME);
        }
    };
    for (problem, color) in colors {
        eat(&problem.to_le_bytes());
        eat(color.as_bytes());
        eat(&[0]);
    }
    eat(&[1]);
    for d in deliveries {
        eat(&d.user_id.to_le_bytes());
        eat(&d.problem_id.to_le_bytes());
        eat(&[d.state as u8]);
    }
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delivery(user_id: i32, problem_id: i32, state: DeliveryState) -> Delivery {
        Delivery {
            user_id,
            problem_id,
            state,
        }
    }

    #[test]
    fn a_feed_reads_as_a_floor_map_expects_it() {
        let colors = BTreeMap::from([(7, "#ff0000".to_string())]);
        let feed = DeliveryFeed::answer(
            colors,
            vec![
                delivery(4, 7, DeliveryState::Handed),
                delivery(3, 7, DeliveryState::Out),
            ],
            None,
        );
        let json = serde_json::to_value(&feed).unwrap();
        assert_eq!(json["colors"]["7"], "#ff0000");
        assert_eq!(json["deliveries"][0]["user_id"], 3);
        assert_eq!(json["deliveries"][0]["state"], "out");
        assert_eq!(json["deliveries"][1]["state"], "handed");
        let back: DeliveryFeed = serde_json::from_value(json).unwrap();
        assert_eq!(back, feed);
    }

    #[test]
    fn a_reader_holding_this_version_gets_the_version_alone() {
        let list = || vec![delivery(3, 7, DeliveryState::Out)];
        let first = DeliveryFeed::answer(BTreeMap::new(), list(), None);
        let again = DeliveryFeed::answer(BTreeMap::new(), list(), Some(&first.version));
        assert_eq!(again.version, first.version);
        assert_eq!(again.deliveries, None);
        assert_eq!(
            serde_json::to_string(&again).unwrap(),
            format!("{{\"version\":\"{}\"}}", first.version)
        );
        // A balloon handed over, a colour set or a stale version: the whole
        // feed again.
        let handed = DeliveryFeed::answer(
            BTreeMap::new(),
            vec![delivery(3, 7, DeliveryState::Handed)],
            Some(&first.version),
        );
        assert_ne!(handed.version, first.version);
        assert!(handed.deliveries.is_some());
        let colored = DeliveryFeed::answer(
            BTreeMap::from([(7, "#00ff00".to_string())]),
            list(),
            Some(&first.version),
        );
        assert_ne!(colored.version, first.version);
        let stale = DeliveryFeed::answer(BTreeMap::new(), list(), Some("0"));
        assert!(stale.deliveries.is_some());
    }
}
