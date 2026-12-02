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
