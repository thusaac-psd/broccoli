//! Results read from the database before anyone has asked who may see them.
//!
//! A contest plugin reads every team's results and shows a viewer only some
//! of them: a frozen board holds the last hour back, a feedback level shows
//! nobody's score. Load such a result as [`Sealed`]. It has no way out but
//! [`Sealed::open`], which asks the viewer's [`ResultsGate`], so code that
//! forgets the freeze does not compile instead of leaking.
//!
//! ```
//! use broccoli_server_sdk::sealed::{ResultsGate, Sealed};
//!
//! /// A board that shows the results of runs made before the freeze.
//! struct Frozen {
//!     from_ms: i64,
//! }
//!
//! impl ResultsGate<i64> for Frozen {
//!     fn shows(&self, made_at_ms: &i64) -> bool {
//!         *made_at_ms < self.from_ms
//!     }
//! }
//!
//! let score = Sealed::new(100);
//! let gate = Frozen { from_ms: 60_000 };
//! assert_eq!(score.open(&gate, &59_999), Some(&100));
//! assert_eq!(score.open(&gate, &60_000), None);
//! ```
//!
//! A sealed result does not serialize, so it cannot reach a response body:
//!
//! ```compile_fail
//! let score = broccoli_server_sdk::sealed::Sealed::new(100);
//! serde_json::to_string(&score).unwrap();
//! ```

use std::fmt;

use serde::{Deserialize, Deserializer};

/// Which results one viewer is shown. `About` is what the rule decides by,
/// such as when a run was made.
pub trait ResultsGate<About> {
    /// Whether this viewer is shown the result `about` describes.
    fn shows(&self, about: &About) -> bool;
}

/// A result no viewer has been cleared for yet. It deserializes as the value
/// it holds, so a query's row can load its results already sealed, and it
/// neither serializes nor prints what it holds.
#[derive(Clone)]
pub struct Sealed<T>(T);

impl<T> Sealed<T> {
    pub fn new(result: T) -> Self {
        Self(result)
    }

    /// The result, if `gate` shows it to its viewer. `about` is what the gate
    /// decides by.
    pub fn open<About>(&self, gate: &impl ResultsGate<About>, about: &About) -> Option<&T> {
        gate.shows(about).then_some(&self.0)
    }
}

impl<T> fmt::Debug for Sealed<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Sealed(..)")
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Sealed<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Nothing;

    impl ResultsGate<()> for Nothing {
        fn shows(&self, _about: &()) -> bool {
            false
        }
    }

    /// A row loads its result sealed, and neither a gate that shows nothing
    /// nor a log line gives it away.
    #[test]
    fn a_sealed_result_loads_from_a_row_and_stays_shut() {
        #[derive(Debug, Deserialize)]
        struct Row {
            id: i32,
            verdict: Sealed<String>,
        }
        let row: Row =
            serde_json::from_value(serde_json::json!({ "id": 7, "verdict": "Accepted" })).unwrap();
        assert_eq!(row.id, 7);
        assert_eq!(row.verdict.open(&Nothing, &()), None);
        assert_eq!(format!("{row:?}"), "Row { id: 7, verdict: Sealed(..) }");
    }
}
