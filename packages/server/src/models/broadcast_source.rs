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
    /// For a source that sends the stream itself, such as the control page
    /// of an encoder: whether it is sending now. Leave it out otherwise, or
    /// when it cannot tell. Once a contest has streamed in its broadcast
    /// window, 30 seconds with no source streaming alerts Operations.
    #[serde(default)]
    pub streaming: Option<bool>,
    /// Have Operations watch this source as it watches an overlay: 30
    /// seconds silent, or degraded, alerts once the contest is near. An
    /// overlay is always watched.
    #[serde(default)]
    pub watched: bool,
    /// Whether it runs but does part of its work only, by its own measure,
    /// such as a media relay missing many of its feeds. Listed `degraded`
    /// at once; a watched source degraded for 30 seconds alerts.
    #[serde(default)]
    pub degraded: bool,
}

/// What a broadcast source reports going wrong on its own page, with its
/// broadcast key. Send a condition once when it starts, and again only once
/// it has cleared and come back.
#[derive(Deserialize, utoipa::ToSchema)]
pub struct BroadcastIssueRequest {
    /// The source's name, as its heartbeat gives it.
    #[schema(example = "program@obs-main")]
    pub source: String,
    /// What went wrong, in the page's own word: 1 to 32 of `a-z`, `0-9`,
    /// `_` and `-`. A repeat of a condition counts on its entry.
    #[schema(example = "crash")]
    pub condition: String,
    /// One line on what happened; kept to 300 characters.
    #[schema(example = "TypeError: Cannot read properties of undefined")]
    pub summary: String,
    /// More of it, such as a stack; kept to 4000 characters.
    #[serde(default)]
    pub detail: Option<String>,
    /// The release it loaded; at most 64 characters.
    #[serde(default)]
    pub release: String,
}

/// A condition a source reported, as Operations lists it.
#[derive(Serialize, utoipa::ToSchema)]
pub struct BroadcastIssueResponse {
    #[schema(example = "crash")]
    pub condition: String,
    pub summary: String,
    pub detail: Option<String>,
    pub release: String,
    /// How many times it was reported.
    pub count: i32,
    pub first_at: DateTime<Utc>,
    pub last_at: DateTime<Utc>,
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
    /// It reports, but says it does part of its work only.
    Degraded,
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
    /// What it reported going wrong, the latest first.
    pub issues: Vec<BroadcastIssueResponse>,
}

/// How one source stands, as a broadcast key reads it: no address, no key.
#[derive(Serialize, utoipa::ToSchema)]
pub struct BroadcastSourceHealthEntry {
    #[schema(example = "program@obs-main")]
    pub source: String,
    #[schema(example = "overlay")]
    pub kind: String,
    pub health: BroadcastSourceHealth,
    pub release: String,
    pub last_seen_at: DateTime<Utc>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BroadcastHealthResponse {
    /// Every source that has reported, by name.
    pub sources: Vec<BroadcastSourceHealthEntry>,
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
    pub degraded: u64,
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
    /// first, then degraded, then behind, then live, each by contest and name.
    pub sources: Vec<WatchedSource>,
    pub pagination: crate::models::shared::Pagination,
}
