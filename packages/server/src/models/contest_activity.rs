//! Request and response shapes of the contest activity review
//! (`handlers::contest::activity`).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::models::shared::Pagination;
use crate::services::account_activity::{
    ActivityDevice, ActivityUser, Flag, SharedAddress, TimelineEntry,
};

/// How many participants carry each kind of lead.
#[derive(Serialize, Default, utoipa::ToSchema)]
pub struct FlagCounts {
    pub concurrent_addresses: u64,
    pub shared_address: u64,
    pub failed_sign_ins: u64,
    pub session_revoked: u64,
}

/// The size of a contest's activity review, for its tabs and filters.
#[derive(Serialize, utoipa::ToSchema)]
pub struct ContestActivitySummary {
    pub contest_id: i32,
    /// The contest widened by an hour on each side.
    pub window_from: DateTime<Utc>,
    pub window_to: DateTime<Utc>,
    pub participant_count: i64,
    /// Participants with at least one lead.
    pub flagged_count: u64,
    pub flag_counts: FlagCounts,
    /// Addresses a small group of participants shared.
    pub shared_address_count: u64,
    /// Addresses more than `small_group_max` participants shared.
    pub shared_network_count: u64,
    pub small_group_max: usize,
}

/// A participant the review has leads on.
#[derive(Serialize, utoipa::ToSchema)]
pub struct FlaggedParticipant {
    pub user_id: i32,
    /// Every lead, what most needs a look first.
    pub flags: Vec<Flag>,
}

/// The kind of lead a list narrows to.
#[derive(Deserialize, Clone, Copy, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FlagKindFilter {
    ConcurrentAddresses,
    SharedAddress,
    FailedSignIns,
    SessionRevoked,
}

impl FlagKindFilter {
    pub fn matches(self, flag: &Flag) -> bool {
        matches!(
            (self, flag),
            (Self::ConcurrentAddresses, Flag::ConcurrentAddresses { .. })
                | (Self::SharedAddress, Flag::SharedAddress { .. })
                | (Self::FailedSignIns, Flag::FailedSignIns { .. })
                | (Self::SessionRevoked, Flag::SessionRevoked { .. })
        )
    }
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct FlaggedQuery {
    /// Only participants with a lead of this kind.
    #[param(inline)]
    pub kind: Option<FlagKindFilter>,
    pub page: Option<u64>,
    pub per_page: Option<u64>,
}

/// One page of the participants with leads, most serious first.
#[derive(Serialize, utoipa::ToSchema)]
pub struct FlaggedPage {
    pub data: Vec<FlaggedParticipant>,
    pub pagination: Pagination,
    /// Every account the page names, by id.
    pub people: Vec<ActivityUser>,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SharedAddressQuery {
    /// `true` for the shared networks, `false` (default) for small groups.
    pub networks: Option<bool>,
    pub page: Option<u64>,
    pub per_page: Option<u64>,
}

/// One page of shared addresses, the most participants first.
#[derive(Serialize, utoipa::ToSchema)]
pub struct SharedAddressPage {
    pub data: Vec<SharedAddress>,
    pub pagination: Pagination,
    /// Every account the page names, by id.
    pub people: Vec<ActivityUser>,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AddressPeopleQuery {
    /// The address.
    pub address: String,
    pub page: Option<u64>,
    pub per_page: Option<u64>,
}

/// One page of the participants seen at an address, by username.
#[derive(Serialize, utoipa::ToSchema)]
pub struct AddressPeoplePage {
    pub data: Vec<ActivityUser>,
    pub pagination: Pagination,
}

/// Which account events a contestant's timeline and devices include.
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

/// One contestant around one contest: who they are, the review's leads on
/// them and their devices. Their timeline is paged separately.
#[derive(Serialize, utoipa::ToSchema)]
pub struct ContestantActivity {
    pub contest_id: i32,
    pub user: ActivityUser,
    pub window_from: DateTime<Utc>,
    pub window_to: DateTime<Utc>,
    pub flags: Vec<Flag>,
    /// Every other account the leads name.
    pub people: Vec<ActivityUser>,
    pub devices: Vec<ActivityDevice>,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct TimelineQuery {
    /// The contestant.
    pub user: i32,
    /// A second contestant, merged into the same timeline.
    pub with: Option<i32>,
    /// `contest` (default) or `all`, for account events.
    #[param(inline)]
    pub scope: Option<ActivityScope>,
    /// Include sign-ins and other account events (default true).
    pub access: Option<bool>,
    /// Include submissions (default true).
    pub submissions: Option<bool>,
    /// Include questions (default true).
    pub questions: Option<bool>,
    /// Only what happened at this address.
    pub address: Option<String>,
    pub page: Option<u64>,
    pub per_page: Option<u64>,
    /// Return the page holding the first entry at or after this time instead
    /// of `page`.
    pub around: Option<DateTime<Utc>>,
}

/// One page of a timeline, oldest first.
#[derive(Serialize, utoipa::ToSchema)]
pub struct TimelinePageResponse {
    pub data: Vec<TimelineEntry>,
    pub pagination: Pagination,
    /// The time of the entry just before this page.
    pub previous_at: Option<DateTime<Utc>>,
    /// With `around`: the index in `data` of the first entry at or after it.
    pub focus_index: Option<usize>,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct OverlapQuery {
    pub first: i32,
    pub second: i32,
    #[param(inline)]
    pub scope: Option<ActivityScope>,
}
