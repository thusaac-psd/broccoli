use broccoli_server_sdk::sealed::ResultsGate;
use broccoli_server_sdk::types::{ContestStage, ResultsHold, TestCaseRow};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ScoringMode {
    MaxSubmission,
    SumBestSubtask,
    BestTokenedOrLast,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum FeedbackLevel {
    Full,
    SubtaskScores,
    TotalOnly,
    None,
}

impl FeedbackLevel {
    /// The level a viewer reads scores at outside a submission's own view
    /// (its subtask scores, the scoreboard): staff see every score, and so
    /// does everyone once the contest has ended (`phase` is the contest's
    /// stage); before that the configured level holds.
    pub fn for_scores(self, staff: bool, phase: ContestStage) -> ShownLevel {
        if staff || phase == ContestStage::After {
            ShownLevel(Self::Full)
        } else {
            ShownLevel(self)
        }
    }

    /// The level a viewer reads one submission's scores at, wherever they
    /// show (its subtask scores, its problem's last-submission status): a
    /// token the viewer spent on it unlocks full feedback on that one
    /// submission, otherwise [`Self::for_scores`] holds.
    pub fn for_submission_scores(
        self,
        staff: bool,
        phase: ContestStage,
        tokened: bool,
    ) -> ShownLevel {
        if tokened {
            ShownLevel(Self::Full)
        } else {
            self.for_scores(staff, phase)
        }
    }
}

/// The level one viewer reads results at now, the only thing that opens a
/// sealed one. It comes from [`FeedbackLevel::for_scores`] or
/// [`FeedbackLevel::for_submission_scores`], so a contest's configured level
/// alone, which staff, a token and the contest's end all change, shows nobody
/// anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShownLevel(FeedbackLevel);

impl ShownLevel {
    /// No result shows.
    pub const NOTHING: Self = Self(FeedbackLevel::None);

    pub fn level(self) -> FeedbackLevel {
        self.0
    }
}

/// How fine a score is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScoreDetail {
    /// A total: a submission's score, or a board row's.
    Total,
    /// The scores below it: each subtask's, and each problem's on the
    /// scoreboard.
    Parts,
}

impl ResultsGate<ScoreDetail> for ShownLevel {
    fn shows(&self, detail: &ScoreDetail) -> bool {
        match detail {
            ScoreDetail::Total => self.0 != FeedbackLevel::None,
            ScoreDetail::Parts => {
                matches!(self.0, FeedbackLevel::Full | FeedbackLevel::SubtaskScores)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ScoreboardVisibility {
    AdminsOnly,
    AllContestViewers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ScoreboardTiebreaker {
    EqualRank,
    SumScoreTime,
    MaxScoreTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TokenMode {
    None,
    FixedBudget,
    Regenerating,
}

/// How a subtask scores from its members' score ratios. Each method owns
/// both its score (`score`) and when one member settles the subtask so its
/// remaining members need no judging (`settled_by`), so the two never
/// disagree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SubtaskScoringMethod {
    /// CMS GroupMin: the max score times the lowest member's ratio.
    GroupMin,
    /// The max score only when every member scores in full, else 0.
    AllOrNothing,
    /// The max score times the members' ratios averaged by their weights.
    Sum,
    /// The max score times the product of the members' ratios.
    GroupMul,
}

impl SubtaskScoringMethod {
    /// Every method, in the order the manifest offers them.
    pub const ALL: [Self; 4] = [
        Self::GroupMin,
        Self::AllOrNothing,
        Self::Sum,
        Self::GroupMul,
    ];

    /// The score of a subtask worth `max_score` whose members scored
    /// `members`, each as (ratio, weight). A subtask with no member scores 0.
    pub fn score(self, max_score: f64, members: &[(f64, f64)]) -> f64 {
        if members.is_empty() {
            return 0.0;
        }
        let ratios = members.iter().map(|(ratio, _)| *ratio);
        match self {
            Self::GroupMin => max_score * ratios.fold(f64::INFINITY, f64::min),
            Self::AllOrNothing => {
                if members.iter().all(|(ratio, _)| *ratio >= 1.0) {
                    max_score
                } else {
                    0.0
                }
            }
            Self::Sum => {
                let (total_weight, weighted_sum) = members
                    .iter()
                    .filter(|(_, weight)| *weight > 0.0)
                    .fold((0.0, 0.0), |(total, sum), (ratio, weight)| {
                        (total + weight, sum + ratio * weight)
                    });
                if total_weight > 0.0 {
                    max_score * (weighted_sum / total_weight)
                } else {
                    0.0
                }
            }
            Self::GroupMul => max_score * ratios.product::<f64>(),
        }
    }

    /// Whether one member scoring `ratio` settles the subtask at 0 whatever
    /// its other members score, so they need no judging for it: a zero for
    /// `group_min` and `group_mul` (a partial ratio can still be lowered, a
    /// zero cannot be raised), anything below full for `all_or_nothing`,
    /// never for `sum`.
    pub fn settled_by(self, ratio: f64) -> bool {
        match self {
            Self::GroupMin | Self::GroupMul => ratio <= 0.0,
            Self::AllOrNothing => ratio < 1.0,
            Self::Sum => false,
        }
    }

    /// Whether any member can settle the subtask early: a member scoring
    /// nothing is the one every method that settles at all settles on.
    pub fn can_settle_early(self) -> bool {
        self.settled_by(0.0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenConfig {
    pub mode: TokenMode,
    pub initial: u32,
    pub max: u32,
    pub regen_interval_min: u32,
}

/// The `contest` config namespace. Its defaults and bounds live in the
/// namespace's schema in `plugin.toml`; the host fills them in, so every
/// field is present here.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContestConfig {
    pub scoring_mode: ScoringMode,
    pub feedback_level: FeedbackLevel,
    pub scoreboard_visibility: ScoreboardVisibility,
    pub scoreboard_tiebreaker: ScoreboardTiebreaker,
    pub tokens: TokenConfig,
}

impl ContestConfig {
    /// How this contest holds its results back from the public, as the host's
    /// `results_hold` query asks. While it runs, a contestant reads other
    /// contestants' results only on a board every contest viewer reads, and
    /// there only per problem at a level that shows subtask scores
    /// (`full_scoreboard_visible_for_phase`,
    /// [`FeedbackLevel::for_scores`]); after the end everyone reads the full
    /// board. So the rule holds until the end unless both show everything,
    /// and never otherwise.
    pub fn results_hold(&self) -> ResultsHold {
        if self.scoreboard_visibility == ScoreboardVisibility::AllContestViewers
            && self
                .feedback_level
                .for_scores(false, ContestStage::During)
                .shows(&ScoreDetail::Parts)
        {
            ResultsHold::Never
        } else {
            ResultsHold::UntilEnd
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtaskDef {
    pub name: String,
    pub scoring_method: SubtaskScoringMethod,
    pub max_score: f64,
    /// Test case labels identifying which test cases belong to this subtask.
    pub test_cases: Vec<String>,
    /// The names of the subtasks this one comes after: it scores 0 in a
    /// submission unless each of them passes every one of its tests in that
    /// submission ([`crate::subtasks::score_all_subtasks`]).
    #[serde(default)]
    pub depends_on: Vec<String>,
}

/// Resolve a test case's display label. Returns the explicit label if set,
/// otherwise falls back to the string representation of the ID.
pub fn resolve_tc_label(tc: &TestCaseRow) -> String {
    tc.label
        .as_deref()
        .filter(|l| !l.is_empty())
        .map(|l| l.to_string())
        .unwrap_or_else(|| tc.id.to_string())
}

/// The `task` config namespace, schema-filled like [`ContestConfig`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskConfig {
    pub subtasks: Vec<SubtaskDef>,
}

/// Round a score to 2 decimal places (centipunto precision).
pub fn round_score(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
impl ContestConfig {
    /// The config of a contest that stores none: the schema's defaults.
    pub(crate) fn schema_defaults() -> Self {
        broccoli_server_sdk::Host::mock()
            .config
            .get_contest(0, "contest")
            .and_then(|c| c.parse())
            .expect("the schema defaults are a complete contest config")
    }
}

#[cfg(test)]
impl TaskConfig {
    /// The config of a task that stores none: the schema's defaults.
    pub(crate) fn schema_defaults() -> Self {
        broccoli_server_sdk::Host::mock()
            .config
            .get_contest_problem(0, 0, "task")
            .and_then(|c| c.parse())
            .expect("the schema defaults are a complete task config")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use broccoli_server_sdk::Host;
    use serde_json::json;

    /// The rule holds exactly while a contestant cannot read every other
    /// contestant's per-problem results on the board, for every audience and
    /// level, while the contest runs and after its end.
    #[test]
    fn the_hold_rule_holds_while_a_contestant_cannot_read_the_full_board() {
        use broccoli_server_sdk::types::ContestClock;
        const MIN: i64 = 60_000;
        let clock = ContestClock::new(0, 300 * MIN, Vec::new());
        let mut config = ContestConfig::schema_defaults();
        for visibility in [
            ScoreboardVisibility::AllContestViewers,
            ScoreboardVisibility::AdminsOnly,
        ] {
            for level in [
                FeedbackLevel::Full,
                FeedbackLevel::SubtaskScores,
                FeedbackLevel::TotalOnly,
                FeedbackLevel::None,
            ] {
                config.scoreboard_visibility = visibility;
                config.feedback_level = level;
                let rule = config.results_hold();
                for (phase, now) in [
                    (ContestStage::During, 100 * MIN),
                    (ContestStage::After, 310 * MIN),
                ] {
                    let readable = crate::scoreboard::full_scoreboard_visible_for_phase(
                        phase, false, visibility,
                    ) && level.for_scores(false, phase).shows(&ScoreDetail::Parts);
                    assert_eq!(
                        rule.holds_at(&clock, now),
                        !readable,
                        "{visibility:?} {level:?} {phase:?}: {rule:?}"
                    );
                }
            }
        }
    }

    /// The manifest offers exactly the methods scoring knows, by the names
    /// they are stored under, and `ALL` lists every variant (the match fails
    /// to compile when one is added).
    #[test]
    fn the_manifest_offers_every_scoring_method_and_only_those() {
        for method in SubtaskScoringMethod::ALL {
            match method {
                SubtaskScoringMethod::GroupMin
                | SubtaskScoringMethod::AllOrNothing
                | SubtaskScoringMethod::Sum
                | SubtaskScoringMethod::GroupMul => {}
            }
        }
        let manifest = include_str!("../plugin.toml");
        let section = manifest
            .split("[config.task.properties.subtasks.items.properties.scoring_method]")
            .nth(1)
            .expect("the scoring method field");
        let line = section
            .lines()
            .find_map(|line| line.strip_prefix("enum = "))
            .expect("its enum");
        let offered: Vec<SubtaskScoringMethod> =
            serde_json::from_str(line).expect("the enum names stored methods");
        assert_eq!(offered, SubtaskScoringMethod::ALL);
    }

    #[test]
    fn a_partial_contest_config_reads_with_the_schema_defaults() {
        let host = Host::mock();
        host.config.seed(
            "contest",
            "3",
            "contest",
            json!({"scoring_mode": "sum_best_subtask", "tokens": {"mode": "fixed_budget"}}),
        );
        let config: ContestConfig = host
            .config
            .get_contest(3, "contest")
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(config.scoring_mode, ScoringMode::SumBestSubtask);
        assert_eq!(config.feedback_level, FeedbackLevel::Full);
        assert_eq!(
            config.scoreboard_visibility,
            ScoreboardVisibility::AdminsOnly
        );
        assert_eq!(
            config.scoreboard_tiebreaker,
            ScoreboardTiebreaker::EqualRank
        );
        assert_eq!(config.tokens.mode, TokenMode::FixedBudget);
        assert_eq!(
            (
                config.tokens.initial,
                config.tokens.max,
                config.tokens.regen_interval_min
            ),
            (2, 5, 30)
        );
    }

    /// A contest that stores no config runs by the IOI rules: each
    /// subtask's best result across submissions (IOI since 2017; CMS
    /// `max_subtask`), equal scores sharing a rank (IOI regulations), and the
    /// board hidden from contestants until the end.
    #[test]
    fn a_contest_that_stores_no_config_runs_by_the_ioi_rules() {
        let config = ContestConfig::schema_defaults();
        assert_eq!(config.scoring_mode, ScoringMode::SumBestSubtask);
        assert_eq!(
            config.scoreboard_tiebreaker,
            ScoreboardTiebreaker::EqualRank
        );
        assert_eq!(
            config.scoreboard_visibility,
            ScoreboardVisibility::AdminsOnly
        );
        assert_eq!(config.feedback_level, FeedbackLevel::Full);
        assert_eq!(config.tokens.mode, TokenMode::None);
    }

    #[test]
    fn an_unknown_scoring_mode_is_an_error() {
        let host = Host::mock();
        host.config
            .seed("contest", "3", "contest", json!({"scoring_mode": "bogus"}));
        let result = host
            .config
            .get_contest(3, "contest")
            .unwrap()
            .parse::<ContestConfig>();
        assert!(result.is_err(), "{result:?}");
    }

    #[test]
    fn a_subtask_reads_with_the_schema_defaults() {
        let host = Host::mock();
        host.config.seed(
            "contest_problem",
            "3:7",
            "task",
            json!({"subtasks": [{"test_cases": ["sample_01", "test_02"]}]}),
        );
        let task: TaskConfig = host
            .config
            .get_contest_problem(3, 7, "task")
            .unwrap()
            .parse()
            .unwrap();
        let def = &task.subtasks[0];
        assert_eq!(def.test_cases, ["sample_01", "test_02"]);
        assert_eq!(def.name, "Subtask");
        assert_eq!(def.scoring_method, SubtaskScoringMethod::GroupMin);
        assert_eq!(def.max_score, 100.0);
        let empty: TaskConfig = host
            .config
            .get_contest_problem(3, 8, "task")
            .unwrap()
            .parse()
            .unwrap();
        assert!(empty.subtasks.is_empty());
    }

    #[test]
    fn a_problem_s_subtasks_hold_in_a_contest_that_sets_none_of_its_own() {
        let host = Host::mock();
        host.config.seed(
            "problem",
            "7",
            "task",
            json!({"subtasks": [{"name": "From problem", "test_cases": ["a"]}]}),
        );
        let task: TaskConfig = host
            .config
            .get_effective("task", 7, Some(3))
            .unwrap()
            .parse_config()
            .unwrap();
        assert_eq!(task.subtasks[0].name, "From problem");

        host.config.seed(
            "contest_problem",
            "3:7",
            "task",
            json!({"subtasks": [{"name": "From contest", "test_cases": ["a"]}]}),
        );
        let task: TaskConfig = host
            .config
            .get_effective("task", 7, Some(3))
            .unwrap()
            .parse_config()
            .unwrap();
        assert_eq!(task.subtasks[0].name, "From contest");
    }
}
