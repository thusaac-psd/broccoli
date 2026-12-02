//! The `similarity` config namespace, at contest and plugin scope. Its
//! defaults and bounds live in the namespace's schema in `plugin.toml`; the
//! host fills the defaults in, so every field is present here.

use broccoli_server_sdk::{Host, error::SdkError};
use serde::Deserialize;

pub const NAMESPACE: &str = "similarity";

#[derive(Debug, Clone, Deserialize)]
pub struct SimilarityConfig {
    /// Check every problem automatically once the contest ends.
    pub auto_check: bool,
    /// Pairs at or above this similarity, in percent, are flagged for review.
    pub flag_threshold: u32,
    /// Pairs below this similarity, in percent, are not kept at all.
    pub min_similarity: u32,
    /// Code shared by more than this percent of submissions is boilerplate.
    pub common_code_percent: u32,
}

/// The contest's config, or the plugin-wide one while the contest stores
/// none.
pub fn load(host: &Host, contest_id: i32) -> Result<SimilarityConfig, SdkError> {
    let contest = host.config.get_contest(contest_id, NAMESPACE)?;
    if contest.is_default() {
        host.config.get_global(NAMESPACE)?.parse()
    } else {
        contest.parse()
    }
}

impl SimilarityConfig {
    pub fn flag_fraction(&self) -> f64 {
        f64::from(self.flag_threshold.min(100)) / 100.0
    }

    pub fn engine_options(&self) -> crate::engine::Options {
        crate::engine::Options {
            common_fraction: f64::from(self.common_code_percent.clamp(1, 100)) / 100.0,
            min_similarity: f64::from(self.min_similarity.min(100)) / 100.0,
            ..crate::engine::Options::default()
        }
    }
}
