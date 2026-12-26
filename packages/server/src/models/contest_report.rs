//! Response shapes of the post-contest report (`handlers::contest::report`).

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::utils::contest::ContestPhase;

/// How many of a problem's submissions ended one way.
#[derive(Serialize, Debug, Clone, PartialEq, Eq, utoipa::ToSchema)]
pub struct ReportOutcomeCount {
    /// The submission's verdict when it was judged (`Accepted`,
    /// `WrongAnswer`, a plugin's own verdict, ...), `CompilationError` or
    /// `SystemError` when it ended without one, or `Pending` while it is
    /// still queued or being judged.
    pub outcome: String,
    pub count: i64,
}

/// One problem of the contest, in contest order.
#[derive(Serialize, Debug, Clone, PartialEq, utoipa::ToSchema)]
pub struct ReportProblem {
    pub problem_id: i32,
    pub label: String,
    pub title: String,
    pub submissions: i64,
    /// Participants who submitted to it at least once.
    pub attempted_users: i64,
    /// Participants with an accepted submission.
    pub solved_users: i64,
    /// The earliest accepted submission, in milliseconds of its
    /// contestant's own contest time (pauses taken out).
    pub first_solve_ms: Option<i64>,
    /// Its submissions by outcome, most first.
    pub outcomes: Vec<ReportOutcomeCount>,
}

/// Submissions sent in one slice of contest time.
#[derive(Serialize, Debug, Clone, PartialEq, Eq, utoipa::ToSchema)]
pub struct ReportBucket {
    /// The slice's start, in milliseconds of contest time.
    pub start_ms: i64,
    pub submissions: i64,
    pub accepted: i64,
    /// Those still queued or being judged.
    pub pending: i64,
}

/// Submissions over the contest, in equal slices of contest time.
#[derive(Serialize, Debug, Clone, PartialEq, Eq, utoipa::ToSchema)]
pub struct ReportTimeline {
    pub bucket_ms: i64,
    /// Every slice from the start to the scheduled end (and past it, while
    /// a contestant's extra time ran), empty ones included.
    pub buckets: Vec<ReportBucket>,
}

/// What a contest's participants submitted and how it was judged: the
/// numbers staff keep after the contest's servers are gone.
#[derive(Serialize, Debug, utoipa::ToSchema)]
pub struct ContestReport {
    pub contest_id: i32,
    pub title: String,
    pub phase: ContestPhase,
    pub start_time: DateTime<Utc>,
    /// When it ended, or will: its scheduled end moved by its pauses.
    pub end_time: DateTime<Utc>,
    /// The contest's scheduled length, in milliseconds of contest time.
    pub length_ms: i64,
    /// When the report was read, on the database clock.
    pub generated_at: DateTime<Utc>,
    /// Registered participants, the disqualified ones left out.
    pub participants: i64,
    /// Disqualified participants, whom no other number here counts.
    pub disqualified: i64,
    /// Participants who submitted at least once.
    pub submitters: i64,
    pub problems: Vec<ReportProblem>,
    pub timeline: ReportTimeline,
}
