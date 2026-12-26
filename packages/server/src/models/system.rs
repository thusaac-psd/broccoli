use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct WorkerInfo {
    #[schema(example = "worker-1")]
    pub id: String,
    pub started_at: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
    /// Seconds since the worker last renewed its liveness key, measured on the
    /// Redis clock. 0 means just now.
    #[schema(example = 3)]
    pub seconds_since_last_seen: u64,
    #[schema(example = 0)]
    pub in_flight: u32,
    pub max_concurrency: Option<u32>,
    /// The worker's fairness mode (e.g. `pinned`, `cooperative`, `unknown`),
    /// reported in its heartbeat. See the worker `fairness` module.
    #[schema(example = "pinned")]
    pub fairness_mode: String,
    #[schema(example = "isolate")]
    pub sandbox_backend: String,
    #[schema(example = "0.1.0")]
    pub version: String,
    /// OS hostname of the machine running this worker. Useful for identifying
    /// physical machines in a lab.
    #[schema(example = "lab-pc-07")]
    pub hostname: Option<String>,
    /// Non-loopback IPv4/IPv6 addresses bound to this worker's interfaces.
    #[serde(default)]
    pub ip_addresses: Vec<String>,
    /// Operating system family (e.g. `linux`, `macos`).
    #[schema(example = "linux")]
    pub os: Option<String>,
    /// CPU architecture (e.g. `x86_64`, `aarch64`).
    #[schema(example = "x86_64")]
    pub arch: Option<String>,
    /// Number of logical CPUs visible to the worker process.
    #[schema(example = 8)]
    pub cpu_count: Option<u32>,
    /// Worker process ID on its host machine.
    #[schema(example = 4242)]
    pub pid: Option<u32>,
    /// Platform tools the worker lacks as of its last heartbeat. Empty on a
    /// healthy worker.
    #[schema(example = json!([]))]
    pub missing_platform_tools: Vec<String>,
    /// Whether the worker takes judging work. A worker that lacks a platform
    /// tool (`missing_platform_tools`) takes none until the tool is in place;
    /// while no live worker takes work, submissions wait `Queued`.
    #[schema(example = true)]
    pub accepting_work: bool,
}

/// A live worker whose heartbeat this server cannot read: a worker of another
/// version. It takes no work from this server's fleet decisions; servers and
/// workers upgrade together.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct IncompatibleWorker {
    #[schema(example = "worker-1")]
    pub id: String,
    /// The version the heartbeat names, when it names one.
    #[schema(example = "0.1.0")]
    pub version: Option<String>,
    /// Seconds since the worker last renewed its liveness key.
    #[schema(example = 3)]
    pub seconds_since_last_seen: u64,
    /// Why the heartbeat could not be read.
    pub reason: String,
}

/// A page of a System list (`page` from 1, `per_page` default 20, at most
/// 100), and the text a row must contain to be listed.
#[derive(Debug, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SystemListQuery {
    pub page: Option<u64>,
    pub per_page: Option<u64>,
    /// Kept: rows whose id or name (a worker's host name, IP addresses,
    /// version and OS too) contains it, ignoring case.
    pub search: Option<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct WorkersResponse {
    /// Whether the worker list below was read just now.
    pub queue_state: QueueState,
    /// A page of the live workers matching the search, in id order. While
    /// the queue is unreachable: of the list this server last read, and
    /// `workers_stale` is true.
    pub workers: Vec<WorkerInfo>,
    pub pagination: crate::models::shared::Pagination,
    /// `workers` is the last list read before the queue became unreachable.
    pub workers_stale: bool,
    /// Live workers of another version, whose heartbeats this server cannot
    /// read; empty while the queue is unreachable.
    pub incompatible_workers: Vec<IncompatibleWorker>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct QueueInfo {
    #[schema(example = "operation_tasks")]
    pub name: String,
    /// Entries in the stream: unread plus pending.
    #[schema(example = 0)]
    pub depth: u64,
    /// `unread` (no consumer has taken them) and `pending` (taken, not yet
    /// acknowledged), e.g. `{"unread": 0, "pending": 0}`.
    pub breakdown: std::collections::HashMap<String, u64>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct QueuesResponse {
    /// A page of the queues matching the search.
    pub queues: Vec<QueueInfo>,
    pub pagination: crate::models::shared::Pagination,
}

/// Whether this server reached the message queue (Redis) for a response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum QueueState {
    Reachable,
    Unreachable,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SystemOverviewResponse {
    /// Whether the worker counts below were read just now.
    pub queue_state: QueueState,
    /// Live workers (`GET /admin/system/workers` lists them). While the
    /// queue is unreachable: of the list this server last read, and
    /// `workers_stale` is true.
    #[schema(example = 4)]
    pub workers_live: u64,
    /// Live workers that take work: a worker lacking a platform tool is live
    /// but no capacity.
    #[schema(example = 4)]
    pub workers_accepting: u64,
    /// Tasks the live workers are running.
    #[schema(example = 0)]
    pub in_flight: u64,
    /// The worker counts are of the last list read before the queue became
    /// unreachable.
    pub workers_stale: bool,
    /// Live workers of another version, whose heartbeats this server cannot
    /// read; empty while the queue is unreachable.
    pub incompatible_workers: Vec<IncompatibleWorker>,
    /// Whether the fleet takes work, as this server's claim gate sees it.
    pub intake: FleetIntake,
    /// Submissions being judged: claimed and not finished (Pending,
    /// Compiling, Running).
    #[schema(example = 0)]
    pub submissions_in_progress: u64,
    /// Submissions waiting `Queued` for a server to claim them. None is
    /// claimed unless `intake` is `accepting`.
    #[schema(example = 0)]
    pub submissions_queued: u64,
    /// Submissions waiting `Queued` that a plugin they need keeps parked: a
    /// kind of key they need (any `Provided` names) has no enabled provider,
    /// so no server claims them until one is enabled again.
    #[schema(example = 0)]
    pub submissions_parked: u64,
    /// DLQ messages with `resolved = false`.
    #[schema(example = 0)]
    pub dlq_unresolved_count: u64,
    /// Each live server, by id: whether it is ready (`GET /readyz`) and the
    /// plugins it lacks while another serves them, as each last reported.
    pub servers: Vec<ServerReadiness>,
    /// Whether the servers serve different enabled plugins in their
    /// published versions, once each has applied the newest publish: a
    /// misconfigured fleet, since a browser pinned to one server loses what
    /// it lacks.
    pub servers_mixed: bool,
    /// Submissions waiting that a judging hold keeps from being judged; not
    /// in `submissions_queued`.
    #[schema(example = 0)]
    pub submissions_held: u64,
    pub judging: JudgingPulse,
    pub holds: Vec<JudgingHold>,
    /// Workers seen in the last 12 hours that stopped sending heartbeats;
    /// `GET /admin/system/fleet` lists them.
    #[schema(example = 0)]
    pub offline_workers: u64,
    pub client_issues: ClientIssuesSummary,
    /// Critical alerts first.
    pub alerts: Vec<OpsAlert>,
}

/// One server's readiness, with the reason `GET /readyz` leaves out.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ServerReadiness {
    pub server_id: String,
    /// Whether it passes `GET /readyz`: it lacks no enabled plugin another
    /// server serves, or, in a fleet where every server lacks one, it is
    /// the one kept ready (the most plugins served, then the least id).
    pub ready: bool,
    /// The enabled plugins it does not serve in their published version
    /// while another server does, sorted, leaving out those whose newest
    /// publish it is still applying. Not empty while it is not ready; it can
    /// be non-empty on the server a mixed fleet keeps ready.
    pub missing: Vec<String>,
}

/// Whether the live workers take work, as the claim gate decides it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FleetIntake {
    /// At least one live worker takes work.
    Accepting,
    /// Live workers exist and none takes work (each lacks a platform tool):
    /// nothing is claimed, and submissions wait `Queued`.
    NoneAccepting,
    /// No live worker is known: nothing is claimed, and submissions wait
    /// `Queued` for a worker to arrive.
    NoWorkers,
}

/// How judging feels to contestants right now (`services::ops_pulse`).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct JudgingPulse {
    /// The window `judged`, `submitted` and the latencies cover.
    #[schema(example = 5)]
    pub window_minutes: u32,
    /// The window `system_errors` covers.
    #[schema(example = 15)]
    pub error_window_minutes: u32,
    /// Submissions that got their first verdict in the window.
    pub judged: u64,
    /// Submissions created in the window.
    pub submitted: u64,
    /// Seconds from submission to first verdict, over the window.
    pub latency_p50_secs: Option<f64>,
    pub latency_p95_secs: Option<f64>,
    pub latency_max_secs: Option<f64>,
    /// How long the oldest submission still waiting for its first verdict,
    /// and not held, has waited.
    pub oldest_waiting_secs: Option<f64>,
    /// System errors judging recorded in the error window, by code, the most
    /// frequent first.
    pub system_errors: Vec<SystemErrorCount>,
    /// The last hour, one entry per minute, oldest first; the last is the
    /// current, partial minute.
    pub trend: Vec<TrendMinute>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SystemErrorCount {
    #[schema(example = "CHECKER_FAILED")]
    pub code: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct TrendMinute {
    pub minute: DateTime<Utc>,
    pub submitted: u64,
    pub judged: u64,
    pub latency_p95_secs: Option<f64>,
    pub system_errors: u64,
}

/// Judging an administrator holds (`services::judging_holds`).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct JudgingHold {
    pub id: i32,
    /// `null` when every problem is held.
    pub problem_id: Option<i32>,
    pub problem_title: Option<String>,
    pub reason: String,
    /// Display name of who placed it, while that account exists.
    pub held_by: Option<String>,
    pub held_at: DateTime<Utc>,
    /// Submissions waiting that this hold keeps from being judged.
    pub waiting: u64,
}

/// `POST /admin/system/holds`.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct PlaceHoldRequest {
    /// The problem to hold; omit or `null` to hold every problem, and code
    /// runs.
    pub problem_id: Option<i32>,
    /// Why, shown to every administrator while the hold lasts.
    #[schema(example = "Problem C's test 14 is wrong; fixing it")]
    pub reason: String,
}

/// A worker seen recently that sends no heartbeat now
/// (`services::worker_sightings`).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct OfflineWorker {
    #[schema(example = "lab-pc-17")]
    pub id: String,
    pub hostname: Option<String>,
    pub ip_addresses: Vec<String>,
    pub last_seen: DateTime<Utc>,
    pub seconds_since_last_seen: u64,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum AlertSeverity {
    Critical,
    Warning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlertKind {
    /// This server cannot reach the message queue.
    QueueUnreachable,
    /// No worker is live.
    NoWorkers,
    /// Workers are live but none takes work.
    NoneAccepting,
    /// `count` workers seen recently send no heartbeat.
    WorkersOffline,
    /// `count` live workers run another version.
    IncompatibleWorkers,
    /// The 95th percentile wait for a verdict is `seconds`.
    VerdictsSlow,
    /// The oldest submission waiting has waited `seconds`.
    OldestWaiting,
    /// The backlog grew by `count` over the last few minutes.
    FallingBehind,
    /// `count` system errors in the error window.
    SystemErrors,
    /// `count` submissions wait for a disabled plugin.
    SubmissionsParked,
    /// `count` dead letters are unresolved.
    DeadLetters,
    /// `count` servers are not ready.
    ServersNotReady,
    /// The servers serve different plugins.
    ServersMixed,
    /// `count` users' browsers could not reach the server, or got server
    /// errors, in the last few minutes.
    ContestantsDisconnected,
    /// `count` technical problems users reported are unresolved.
    TechnicalReports,
    /// `count` questions wait on a judge in the active contests, the longest
    /// for `seconds`.
    QuestionsWaiting,
    /// `count` broadcast sources that go on air, or that asked to be
    /// watched, have stopped reporting.
    BroadcastSilent,
    /// `count` watched broadcast sources have reported themselves degraded
    /// for a while.
    BroadcastDegraded,
    /// `count` broadcast sources that go on air show data well behind the
    /// feed.
    BroadcastBehind,
    /// `count` contests whose stream went off with no source sending it.
    BroadcastNotStreaming,
}

/// Who an alert is for: what a staff member's permissions answer for, and
/// what an alert channel takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlertTopic {
    /// The platform: judging, workers, servers, what contestants' browsers
    /// ran into and reported. For operators.
    System,
    /// Contestants' questions. For judges.
    Questions,
}

impl AlertTopic {
    /// The permission that lets a staff member see the topic's alerts.
    pub fn permission(self) -> &'static str {
        use broccoli_server_sdk::permissions as perm;
        match self {
            Self::System => perm::SYSTEM_VIEW,
            Self::Questions => perm::CONTEST_MANAGE,
        }
    }
}

impl AlertKind {
    /// The topic of this kind: the one rule of who is told, in the app and
    /// on every channel.
    pub fn topic(self) -> AlertTopic {
        match self {
            Self::QuestionsWaiting => AlertTopic::Questions,
            Self::QueueUnreachable
            | Self::NoWorkers
            | Self::NoneAccepting
            | Self::WorkersOffline
            | Self::IncompatibleWorkers
            | Self::VerdictsSlow
            | Self::OldestWaiting
            | Self::FallingBehind
            | Self::SystemErrors
            | Self::SubmissionsParked
            | Self::DeadLetters
            | Self::ServersNotReady
            | Self::ServersMixed
            | Self::ContestantsDisconnected
            | Self::TechnicalReports
            | Self::BroadcastSilent
            | Self::BroadcastDegraded
            | Self::BroadcastBehind
            | Self::BroadcastNotStreaming => AlertTopic::System,
        }
    }
}

/// Something that needs an administrator now, decided by the server from
/// the overview's figures (`services::ops_alerts`), so every administrator
/// sees the same alerts.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct OpsAlert {
    pub kind: AlertKind,
    /// Who it is for (`AlertKind::topic`).
    pub topic: AlertTopic,
    pub severity: AlertSeverity,
    pub count: Option<u64>,
    pub seconds: Option<f64>,
    /// For an alert about things people sent (reports, questions): when the
    /// latest of them arrived. A later one is news even while the alert
    /// stands.
    pub newest_at: Option<DateTime<Utc>>,
    /// The contest the alert is about, when it is about one.
    pub contest_id: Option<i32>,
}

/// `GET /alerts`: what needs the caller now.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct StaffAlertsResponse {
    /// The alerts the caller's permissions cover, critical first.
    pub alerts: Vec<OpsAlert>,
    /// The judging holds in force, for a caller who may release them; empty
    /// for anyone else.
    pub holds: Vec<JudgingHold>,
}

/// What signed-in browsers ran into recently, for the overview
/// (`services::client_issues`).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ClientIssuesSummary {
    /// The window `kinds` covers.
    #[schema(example = 10)]
    pub window_minutes: u32,
    /// Per kind (reports aside), the users affected, the most first.
    pub kinds: Vec<ClientIssueKindCount>,
    /// Users who ran into any of them, each counted once.
    pub users: u64,
    /// Technical problems users reported that no operator resolved yet.
    pub open_reports: u64,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ClientIssueKindCount {
    pub kind: crate::services::client_issues::ClientIssueKind,
    pub users: u64,
    pub occurrences: u64,
}

/// One kind's share of a client-issue listing: the users it reached and the
/// issues listed under it (repeats of one issue count once).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ClientIssueKindTally {
    pub kind: crate::services::client_issues::ClientIssueKind,
    pub users: u64,
    pub issues: u64,
}

/// `GET /admin/system/system-errors`.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListSystemErrorsParams {
    /// Username or display name, matched anywhere in either.
    pub q: Option<String>,
    /// Error code; `UNKNOWN` for errors that recorded none.
    pub code: Option<String>,
    pub contest_id: Option<i32>,
    pub problem_id: Option<i32>,
    /// Errors in the last this many minutes; 60 by default, at most 1440.
    pub since_minutes: Option<u32>,
    pub page: Option<u64>,
    /// 50 by default, at most 100.
    pub per_page: Option<u64>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SystemErrorEntry {
    pub judgement_id: i32,
    pub submission_id: i32,
    /// 1 for the submission's own judgement, more for a rejudge.
    pub version: i32,
    pub at: DateTime<Utc>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    /// The contestant sees the error; otherwise the retry may still take it
    /// back.
    pub stands: bool,
    pub user: OpsUser,
    pub problem_id: i32,
    pub problem_title: String,
    pub contest_id: Option<i32>,
    pub contest_title: Option<String>,
    pub problem_label: Option<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct OpsUser {
    pub id: i32,
    pub username: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SystemErrorsResponse {
    /// This page, the latest first.
    pub errors: Vec<SystemErrorEntry>,
    pub pagination: crate::models::shared::Pagination,
    /// Errors per code over the whole window and search, whatever `code`
    /// picks, the most first.
    pub codes: Vec<SystemErrorCount>,
}

/// `GET /admin/system/client-issues`.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListClientIssuesParams {
    /// Username or display name, matched anywhere in either.
    pub q: Option<String>,
    pub kind: Option<crate::services::client_issues::ClientIssueKind>,
    pub user_id: Option<i32>,
    /// Only issues no operator resolved.
    pub open_only: Option<bool>,
    /// Issues seen in the last this many minutes; 60 by default, at most
    /// 1440.
    pub since_minutes: Option<u32>,
    pub page: Option<u64>,
    /// 50 by default, at most 100.
    pub per_page: Option<u64>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ClientIssueEntry {
    pub id: i64,
    pub kind: crate::services::client_issues::ClientIssueKind,
    pub summary: String,
    pub detail: ClientIssueDetail,
    /// How many times it happened, folded into this entry.
    pub occurrences: u32,
    pub client_addr: Option<String>,
    pub first_at: DateTime<Utc>,
    pub last_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub resolved_by: Option<String>,
    pub user: OpsUser,
    pub contest_id: Option<i32>,
    pub contest_title: Option<String>,
    /// Whether the user attached a picture of the page, served by
    /// `GET /admin/system/client-issues/{id}/screenshot`.
    pub has_screenshot: bool,
    pub last_submission: Option<LastSubmission>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct LastSubmission {
    pub id: i32,
    pub status: common::SubmissionStatus,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ClientIssuesResponse {
    /// This page, the latest first.
    pub issues: Vec<ClientIssueEntry>,
    pub pagination: crate::models::shared::Pagination,
    /// Users and issues per kind over the whole window and search, whatever
    /// `kind` picks.
    pub kinds: Vec<ClientIssueKindTally>,
}

/// `GET /admin/system/fleet`.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListFleetParams {
    /// Worker id, hostname or address, matched anywhere.
    pub q: Option<String>,
    pub page: Option<u64>,
    /// 50 by default, at most 100.
    pub per_page: Option<u64>,
}

/// What a machine of the fleet is doing, in the order an operator reads
/// them: what needs walking to first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FleetState {
    /// Seen in the last 12 hours, silent now.
    Offline,
    /// Live, but lacks a platform tool and takes no work.
    Refusing,
    /// Last known before the message queue became unreachable.
    Stale,
    /// Judging now.
    Busy,
    Idle,
}

/// One machine of the fleet.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct FleetEntry {
    pub id: String,
    pub state: FleetState,
    pub hostname: Option<String>,
    pub ip_addresses: Vec<String>,
    pub seconds_since_last_seen: u64,
    /// Its heartbeat, while it is live.
    pub live: Option<WorkerInfo>,
}

#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
pub struct FleetCounts {
    pub offline: u64,
    pub refusing: u64,
    pub stale: u64,
    pub busy: u64,
    pub idle: u64,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct FleetResponse {
    /// This page: offline machines first, then those taking no work, then
    /// stale ones, then every busy or idle one, each by name.
    pub entries: Vec<FleetEntry>,
    pub pagination: crate::models::shared::Pagination,
    /// Every machine by state, whatever the search.
    pub counts: FleetCounts,
}

/// What the browser knew when it ran into an issue. Every field is the
/// browser's own word, shown to operators as reported.
#[derive(Debug, Clone, Default, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ClientIssueDetail {
    /// The page, as a path.
    #[schema(example = "/contests/3/problems/12")]
    pub page: Option<String>,
    /// The app build the browser runs.
    pub app_version: Option<String>,
    /// The failing request (`request_failed`).
    #[schema(example = "POST /contests/:id/submissions")]
    pub request: Option<String>,
    /// The status the server answered with; absent when it never answered.
    pub status: Option<u16>,
    /// How long the browser could not reach the server (`connection_lost`).
    pub offline_secs: Option<u32>,
    /// The error's stack (`crash`).
    pub stack: Option<String>,
    /// The browser's user agent, as the server received it.
    pub user_agent: Option<String>,
    /// What the user did and what the browser ran into before a report,
    /// oldest first: the pages they opened, what they clicked, the requests
    /// that failed. Never what they typed.
    #[serde(default)]
    pub steps: Vec<ClientStep>,
}

/// One step of what led up to a report.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ClientStep {
    pub kind: ClientStepKind,
    /// The page's path (`navigate`), the clicked control's name (`click`),
    /// the field's name (`field`), the request (`request_failed`), the
    /// error's message (`crash`); the browser's own word.
    #[schema(example = "Submit")]
    pub label: String,
    /// The status the server answered a failed request with; absent when it
    /// never answered.
    pub status: Option<u16>,
    /// How many times it happened in a row, when more than once.
    pub times: Option<u32>,
    /// Seconds before the report.
    pub secs_ago: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClientStepKind {
    /// The user opened a page.
    Navigate,
    /// The user clicked a button, link, tab or other control.
    Click,
    /// The user clicked into a text field; what they typed is never kept.
    Field,
    /// The user clicked into the code editor; its code is never kept.
    Editor,
    /// A request failed: the server refused it, failed it or never answered.
    RequestFailed,
    /// The page crashed.
    Crash,
    /// The browser could not reach the server for a while.
    ConnectionLost,
    /// The browser ran an older copy of the app than the server serves.
    Outdated,
}

/// `POST /telemetry/issues`.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct ReportClientIssueRequest {
    pub kind: crate::services::client_issues::ClientIssueKind,
    /// The contest the page belongs to, if any.
    pub contest_id: Option<i32>,
    /// One line: the error's message, the failing request, or the user's own
    /// words for a report.
    pub summary: String,
    #[serde(default)]
    pub detail: ClientIssueDetail,
    /// A picture of the page as the user saw it, base64: a JPEG, PNG or WebP
    /// image of at most 1 MiB. Only a report carries one.
    pub screenshot: Option<String>,
}

/// A chat group bot the staff alerts are pushed to.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct AlertChannelResponse {
    pub id: i32,
    #[schema(example = "运维群")]
    pub name: String,
    /// The webhook with its key hidden.
    #[schema(example = "https://qyapi.weixin.qq.com/…3f9a")]
    pub webhook: String,
    /// Whether it takes the operations alerts (`AlertTopic::System`).
    pub system_alerts: bool,
    /// Whether it takes the questions waiting on a judge
    /// (`AlertTopic::Questions`).
    pub question_alerts: bool,
    /// The language its messages are written in.
    #[schema(example = "zh-CN")]
    pub locale: String,
    pub created_at: DateTime<Utc>,
}

/// `POST /admin/alert-channels`.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct CreateAlertChannelRequest {
    #[schema(example = "运维群")]
    pub name: String,
    /// The group bot's webhook, as WeCom shows it when the bot is added.
    #[schema(example = "https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=…")]
    pub webhook_url: String,
    pub system_alerts: bool,
    pub question_alerts: bool,
    /// A locale the server serves.
    #[schema(example = "zh-CN")]
    pub locale: String,
}

/// `PATCH /admin/alert-channels/{id}`: what to change; the webhook stays.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct UpdateAlertChannelRequest {
    pub name: Option<String>,
    pub system_alerts: Option<bool>,
    pub question_alerts: Option<bool>,
    pub locale: Option<String>,
}

/// Which part of the judging queue `GET /admin/system/queue` lists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum QueuePhase {
    /// Waiting to be claimed, the longest waiting first.
    #[default]
    Waiting,
    /// Claimed by a server and being judged, the longest running first.
    Running,
}

/// `GET /admin/system/queue`.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQueueParams {
    /// `waiting` by default.
    pub phase: Option<QueuePhase>,
    /// A submission or code run id, or text matched anywhere in the
    /// contestant's username or display name or the problem's title.
    pub q: Option<String>,
    /// Only the entries of this problem.
    pub problem_id: Option<i32>,
    pub page: Option<u64>,
    /// 50 by default, at most 100.
    pub per_page: Option<u64>,
}

/// What a queue entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum QueueUnitKind {
    /// A judging of a submission: its first, or a rejudge.
    Judgement,
    /// A contestant's "Run" on custom input.
    CodeRun,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct QueueEntry {
    pub kind: QueueUnitKind,
    /// The judgement's or the code run's id.
    pub id: i32,
    /// The judged submission; absent for a code run.
    pub submission_id: Option<i32>,
    /// 1 for the submission's own judgement, more for a rejudge; absent for a
    /// code run.
    pub version: Option<i32>,
    pub status: common::SubmissionStatus,
    pub user: OpsUser,
    pub problem_id: i32,
    pub problem_title: String,
    pub contest_id: Option<i32>,
    pub contest_title: Option<String>,
    pub problem_label: Option<String>,
    pub language: String,
    /// When it last became queued (submitted, rejudged or requeued).
    pub queued_at: DateTime<Utc>,
    /// Seconds since `queued_at`, on the database clock; negative while it
    /// is scheduled to be claimed later.
    pub waiting_secs: f64,
    /// Seconds since a server claimed it; absent while it waits.
    pub running_secs: Option<f64>,
    /// The server running it; absent while it waits.
    pub owner_server_id: Option<String>,
    /// The worker an administrator pinned the rejudge to.
    pub target_worker_id: Option<String>,
    /// Times it went back to the queue after its server was lost or it got
    /// stuck.
    pub dispatch_retries: i32,
    /// A judging hold covers it, so no server claims it until the hold is
    /// released.
    pub held: bool,
    /// A plugin it needs is disabled or loaded on no live server, so it waits
    /// until one is.
    pub parked: bool,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct QueueResponse {
    /// The phase listed.
    pub phase: QueuePhase,
    /// This page of the phase asked for.
    pub entries: Vec<QueueEntry>,
    pub pagination: crate::models::shared::Pagination,
    /// Waiting entries the search selects, whatever the phase.
    pub waiting: u64,
    /// Running entries the search selects, whatever the phase.
    pub running: u64,
}

/// Which kind of node `GET /admin/system/logs` reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LogNodeRole {
    Server,
    Worker,
}

/// `GET /admin/system/logs`.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct NodeLogsParams {
    pub role: LogNodeRole,
    /// The server's or the worker's id.
    pub node: String,
    /// The least severe level shown; every level the node logs when absent.
    pub level: Option<common::node_logs::LogLevel>,
    /// Text a line contains, ignoring case.
    pub q: Option<String>,
    /// Only lines after this sequence number.
    pub after: Option<u64>,
    /// The latest this many matching lines; 300 by default, at most 2000.
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct NodeLogsResponse {
    pub role: LogNodeRole,
    pub node: String,
    /// Whether the node answered. A node that is down, or of a release
    /// without this, does not.
    pub answered: bool,
    /// The matching lines, oldest first.
    pub lines: Vec<common::node_logs::LogLine>,
    /// The sequence number of the node's latest line, matching or not.
    pub latest_seq: u64,
    /// The sequence number of the oldest line the node still holds.
    pub oldest_seq: u64,
    /// More lines matched than `limit` let through.
    pub truncated: bool,
}
