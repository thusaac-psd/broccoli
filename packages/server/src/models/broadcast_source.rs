use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// What a broadcast source reports, every few seconds, with its broadcast key.
#[derive(Deserialize, utoipa::ToSchema)]
pub struct BroadcastHeartbeatRequest {
    /// The page's own name for itself, unique in the contest and the same
    /// across reloads, so a reloaded overlay keeps its row: 1 to 64 of
    /// letters, digits, `.`, `_`, `:`, `@` and `-`.
    #[schema(example = "program@obs-main")]
    pub source: String,
    /// What it is: 1 to 20 of `a-z`, `0-9`, `_` and `-`.
    #[schema(example = "overlay")]
    pub kind: String,
    /// What it shows now, in its own words; at most 200 characters.
    #[serde(default)]
    #[schema(example = "board")]
    pub showing: String,
    /// The show state version it follows, so the console can tell a source
    /// that has not caught up with the last Take.
    #[serde(default)]
    pub show_version: Option<i64>,
    /// How old the newest contest data it shows is, in milliseconds.
    #[serde(default)]
    pub data_age_ms: Option<i64>,
    /// The release it loaded; at most 64 characters.
    #[serde(default)]
    pub release: String,
}

/// How a source stands by its reports alone. A source that reports on time
/// with fresh data but follows an older show version than the show's is
/// still `live` here: the console compares `show_version` with the show's
/// own version, which the host does not hold.
#[derive(Serialize, utoipa::ToSchema, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BroadcastSourceHealth {
    /// It reported within the last 10 seconds, with data at most 2 seconds old.
    Live,
    /// It reports, but its data is more than 2 seconds old.
    Behind,
    /// It has not reported for 10 seconds: it shows its last frame.
    Silent,
}

/// One source as it last reported.
#[derive(Serialize, utoipa::ToSchema)]
pub struct BroadcastSourceResponse {
    #[schema(example = "program@obs-main")]
    pub source: String,
    #[schema(example = "overlay")]
    pub kind: String,
    pub health: BroadcastSourceHealth,
    /// The label of the key it reports with.
    #[schema(example = "OBS, production desk")]
    pub key_label: String,
    /// The last characters of that key, to tell keys of one label apart.
    #[schema(example = "x9Qa")]
    pub key_hint: String,
    pub showing: String,
    pub show_version: Option<i64>,
    pub data_age_ms: Option<i32>,
    pub release: String,
    /// The address it reports from, when the server could tell it.
    pub address: Option<String>,
    pub first_seen_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BroadcastSourceListResponse {
    /// Every source that has reported, by name.
    pub sources: Vec<BroadcastSourceResponse>,
}

/// `GET /admin/system/broadcast-sources`: which page of the sources, and of
/// which contest.
#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct WatchedSourcesQuery {
    /// Only this contest's sources.
    pub contest_id: Option<i32>,
    pub page: Option<u64>,
    pub per_page: Option<u64>,
}

/// One contest with sources, and how many stand each way.
#[derive(Serialize, utoipa::ToSchema)]
pub struct WatchedContest {
    pub id: i32,
    pub title: String,
    pub silent: u64,
    pub behind: u64,
    pub live: u64,
}

/// A source, with the contest it reports for.
#[derive(Serialize, utoipa::ToSchema)]
pub struct WatchedSource {
    pub contest_id: i32,
    #[serde(flatten)]
    pub source: BroadcastSourceResponse,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct WatchedSourcesResponse {
    /// Every contest not yet ended that has sources, the most in trouble
    /// first.
    pub contests: Vec<WatchedContest>,
    /// A page of their sources (of `contest_id` only, when given): silent
    /// first, then behind, then live, each by contest and name.
    pub sources: Vec<WatchedSource>,
    pub pagination: crate::models::shared::Pagination,
}
