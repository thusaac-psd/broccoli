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
    /// Flag each problem's pairs from the similarity its own field of
    /// programs rarely reaches by chance.
    pub flag_per_problem: bool,
    /// Pairs at or above this similarity, in percent, are flagged for review
    /// where a problem has no threshold of its own.
    pub flag_threshold: u32,
    /// Minimum match shown in the reference review queue, in percent.
    pub reference_flag_threshold: u32,
    /// One submission in this many, those whose coding habits look most like
    /// the AI references', is flagged for a read.
    pub habit_flag_one_in: u32,
    /// Words hidden in the problem statements for a model to repeat, apart
    /// by spaces or commas.
    pub statement_markers: String,
    /// Pairs below this similarity, in percent, are not kept at all.
    pub min_similarity: u32,
    /// Code shared by more than this percent of contestants is boilerplate.
    pub common_code_percent: u32,
    /// Programs shorter than about this many lines are short: one obvious
    /// solution, so alike without being copied. 0 makes none short.
    pub short_lines: u32,
    /// Pairs with a short program are kept only at or above this similarity,
    /// in percent; 0 leaves short programs out of the check.
    pub short_flag_threshold: u32,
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

/// A near-identical pair is flagged however alike a problem's programs are.
pub const OWN_MAX: f64 = 0.9;

/// How a contest flags pairs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flagging {
    pub per_problem: bool,
    /// The threshold of a problem that has none of its own, 0..=1.
    pub fixed: f64,
}

impl Flagging {
    /// The SQL for the similarity a run's pairs are flagged from, 0..=1,
    /// given the alias of its `dolos_run` row. A run's own threshold is
    /// never below the similarity it kept pairs from, and never above
    /// [`OWN_MAX`].
    pub fn sql(&self, run: &str) -> String {
        let fixed = format!("{:.4}::float8", self.fixed);
        if self.per_problem {
            format!(
                "CASE WHEN {run}.chance_at IS NULL THEN {fixed} \
                 ELSE LEAST(GREATEST({run}.chance_at, COALESCE({run}.min_similarity, 0)), \
                 {OWN_MAX:.2}) END"
            )
        } else {
            fixed
        }
    }
}

impl SimilarityConfig {
    /// The statement markers, each once.
    pub fn markers(&self) -> Vec<String> {
        let mut markers: Vec<String> = self
            .statement_markers
            .split(|c: char| c.is_whitespace() || c == ',' || c == '，')
            .filter(|word| !word.is_empty())
            .map(str::to_string)
            .collect();
        markers.sort();
        markers.dedup();
        markers
    }

    pub fn flag_fraction(&self) -> f64 {
        f64::from(self.flag_threshold.min(100)) / 100.0
    }

    pub fn flagging(&self) -> Flagging {
        Flagging {
            per_problem: self.flag_per_problem,
            fixed: self.flag_fraction(),
        }
    }

    pub fn engine_options(&self) -> crate::engine::Options {
        crate::engine::Options {
            common_fraction: f64::from(self.common_code_percent.clamp(1, 100)) / 100.0,
            min_similarity: f64::from(self.min_similarity.min(100)) / 100.0,
            min_distinct: min_distinct_for_lines(self.short_lines),
            short_min_similarity: (self.short_flag_threshold > 0)
                .then(|| f64::from(self.short_flag_threshold.min(100)) / 100.0),
            ..crate::engine::Options::default()
        }
    }
}

/// The distinct fingerprints a program of about `lines` non-blank lines
/// has: [`crate::engine::analyze::MIN_DISTINCT_FINGERPRINTS`] for 17, the
/// ratio measured on contest solutions.
pub fn min_distinct_for_lines(lines: u32) -> usize {
    let per_17 = crate::engine::analyze::MIN_DISTINCT_FINGERPRINTS as u64;
    (u64::from(lines) * per_17).div_ceil(17) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statement_markers_are_split_at_spaces_and_commas() {
        let config: SimilarityConfig = serde_json::from_value(serde_json::json!({
            "auto_check": true, "flag_per_problem": true, "flag_threshold": 65,
            "reference_flag_threshold": 30, "habit_flag_one_in": 200,
            "statement_markers": " zephyrTally, 暗记词，quillSum\nzephyrTally ",
            "min_similarity": 30, "common_code_percent": 40, "short_lines": 17,
            "short_flag_threshold": 90,
        }))
        .unwrap();
        assert_eq!(config.markers(), ["quillSum", "zephyrTally", "暗记词"]);
    }

    #[test]
    fn the_default_cutoff_is_the_engines() {
        assert_eq!(
            min_distinct_for_lines(17),
            crate::engine::analyze::MIN_DISTINCT_FINGERPRINTS
        );
        assert_eq!(min_distinct_for_lines(0), 0);
        assert_eq!(min_distinct_for_lines(10), 15);
    }

    #[test]
    fn a_run_without_its_own_threshold_is_flagged_at_the_fixed_one() {
        let fixed = Flagging {
            per_problem: false,
            fixed: 0.65,
        };
        assert_eq!(fixed.sql("r"), "0.6500::float8");
        let own = Flagging {
            per_problem: true,
            fixed: 0.65,
        };
        assert!(
            own.sql("r")
                .starts_with("CASE WHEN r.chance_at IS NULL THEN 0.6500::float8")
        );
    }
}
