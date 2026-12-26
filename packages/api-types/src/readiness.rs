//! Readiness: what a problem or contest still lacks before it can be used
//! (`GET /problems/{id}/readiness`, `GET /contests/{id}/readiness`).

use serde::{Deserialize, Serialize};

use crate::plugin::IncompatibleConfig;
use crate::visibility::{ClosedBy, Provided};

/// One thing that keeps a problem or contest from being judged as set up, or
/// a contest from being entered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum ReadinessIssue {
    /// The problem has no test cases, so a submission has nothing to be
    /// judged against.
    NoTestCases,
    /// No plugin, enabled or not, provides `key`: a submission would stand as
    /// `NO_PROVIDER`.
    NoProvider { provides: Provided, key: String },
    /// A plugin that provides what judging needs is disabled or loaded on no
    /// live server: submissions are refused and queued work waits.
    PluginClosed { closed_by: ClosedBy },
    /// The checker of `format` compiles the problem's checker source, kept in
    /// `plugin_id`'s config namespace `namespace`, and that source has no
    /// file the checker compiles.
    NoCheckerSource {
        format: String,
        plugin_id: String,
        namespace: String,
    },
    /// A plugin that checks these configs is enabled but not loaded on the
    /// server that answered, so what it finds is unknown there.
    ConfigsUnchecked { plugin_id: String },
    /// The contest has no problems.
    NoProblems,
    /// The contest has no activation time, so it never opens to anyone but
    /// staff.
    NotActivated,
    /// The contest is private and has no participants, so nobody can enter
    /// it.
    NoParticipants,
}

/// What a problem still lacks (`issues`), and what the plugins find wrong
/// with its configs (`config_issues`, as `GET /problems/{id}/config/issues`
/// lists them). `ready` when both are empty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ProblemReadiness {
    pub problem_id: i32,
    pub title: String,
    /// Its label in the contest, in a contest's readiness.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub ready: bool,
    pub issues: Vec<ReadinessIssue>,
    pub config_issues: Vec<IncompatibleConfig>,
}

/// What a contest still lacks: its own issues, the configs of the contest
/// and its contest problems that have issues, and each problem's readiness
/// as it is judged in the contest, in contest order. `ready` when nothing is
/// listed anywhere.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ContestReadiness {
    pub contest_id: i32,
    pub ready: bool,
    pub issues: Vec<ReadinessIssue>,
    pub config_issues: Vec<IncompatibleConfig>,
    pub problems: Vec<ProblemReadiness>,
}
