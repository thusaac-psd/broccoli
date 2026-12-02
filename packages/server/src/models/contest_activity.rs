//! Request and response shapes of the contest activity review
//! (`handlers::contest::activity`).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::services::account_activity::{
    ActivityEvent, ActivityQuestion, ActivitySubmission, ActivityUser, Flag, SharedAddress,
};

/// A participant the review has leads on.
#[derive(Serialize, utoipa::ToSchema)]
pub struct FlaggedParticipant {
    pub user_id: i32,
    /// What most needs a look first.
    pub flags: Vec<Flag>,
}

/// A contest's activity review: who needs a look and why, and the addresses
/// participants shared, over the contest widened by an hour on each side.
#[derive(Serialize, utoipa::ToSchema)]
pub struct ContestActivityReview {
    pub contest_id: i32,
    pub window_from: DateTime<Utc>,
    pub window_to: DateTime<Utc>,
    pub participant_count: i64,
    /// Participants with at least one flag, those with the most serious
    /// flags first.
    pub flagged: Vec<FlaggedParticipant>,
    pub shared_addresses: Vec<SharedAddress>,
    /// Every account the review names, by id.
    pub people: Vec<ActivityUser>,
    /// The most accounts sharing an address that still count as a small
    /// group and are flagged.
    pub small_group_max: usize,
}

/// Which account events a contestant's timeline includes.
#[derive(Deserialize, Default, Clone, Copy, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActivityScope {
    /// The contest widened by an hour on each side.
    #[default]
    Contest,
    /// Every event still kept for the account.
    All,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ContestantActivityQuery {
    /// `contest` (default) or `all`.
    #[param(inline)]
    pub scope: Option<ActivityScope>,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ActivitySearchQuery {
    /// Part of a participant's username or display name.
    pub q: String,
}

/// What one contestant did around one contest.
#[derive(Serialize, utoipa::ToSchema)]
pub struct ContestantActivity {
    pub contest_id: i32,
    pub user: ActivityUser,
    pub window_from: DateTime<Utc>,
    pub window_to: DateTime<Utc>,
    /// The account events of the requested scope, oldest first.
    pub events: Vec<ActivityEvent>,
    /// The contestant's submissions to the contest, oldest first.
    pub submissions: Vec<ActivitySubmission>,
    /// The questions the contestant asked in the contest, oldest first.
    pub questions: Vec<ActivityQuestion>,
    /// A list reached its limit and its oldest entries are left out.
    pub truncated: bool,
    /// The contest review's flags on this contestant.
    pub flags: Vec<Flag>,
    /// Every other account the flags name.
    pub people: Vec<ActivityUser>,
}
