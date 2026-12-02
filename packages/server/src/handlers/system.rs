use std::collections::HashMap;
use std::time::Duration;

use axum::{Json, extract::State};
use broccoli_server_sdk::permissions as perm;
use common::{StatusPhase, SubmissionStatus};
use opentelemetry::KeyValue;
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};
use tracing::{instrument, warn};

use common::liveness::{self, NodeRole};
use common::worker::HeartbeatPayload;

use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::query::AppQuery;
use crate::models::shared::{PageWindow, Pagination};
use crate::models::system::{
    IncompatibleWorker, QueueInfo, QueueState, QueuesResponse, ServerReadiness, SystemListQuery,
    SystemOverviewResponse, WorkerInfo, WorkersResponse,
};
use crate::state::AppState;

#[utoipa::path(
    get,
    path = "/workers",
    tag = "System",
    operation_id = "listSystemWorkers",
    summary = "List active workers",
    description = "Returns a page of the live workers, in id order: those whose liveness key in Redis has not expired (it lives 15 seconds without renewal). `search` keeps the workers whose id, host name, IP address, version or OS contains it, ignoring case. While the message queue is unreachable, `queue_state` is `unreachable` and `workers` is of the list last read, marked by `workers_stale`. Requires `system:view` permission.",
    params(SystemListQuery),
    responses(
        (status = 200, description = "List of workers", body = WorkersResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, query))]
pub async fn list_workers(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppQuery(query): AppQuery<SystemListQuery>,
) -> Result<Json<WorkersResponse>, AppError> {
    auth_user.require_permission(perm::SYSTEM_VIEW)?;

    let window = PageWindow::new(query.page, query.per_page)?;
    let fleet = worker_list(&state).await;
    let mut workers: Vec<WorkerInfo> = fleet
        .workers
        .into_iter()
        .filter(|worker| matches_search(query.search.as_deref(), &worker_text(worker)))
        .collect();
    workers.sort_by(|a, b| a.id.cmp(&b.id));
    let (workers, pagination) = page_of(workers, window);
    Ok(Json(WorkersResponse {
        queue_state: fleet.queue_state,
        workers,
        pagination,
        workers_stale: fleet.workers_stale,
        incompatible_workers: fleet.incompatible_workers,
    }))
}

/// The live workers as this server can tell them: read just now, or, while
/// the queue is unreachable, the list it last read, marked stale. The one
/// reader of every worker list and count the System page shows.
struct Fleet {
    queue_state: QueueState,
    workers: Vec<WorkerInfo>,
    workers_stale: bool,
    incompatible_workers: Vec<IncompatibleWorker>,
}

async fn worker_list(state: &AppState) -> Fleet {
    match try_read_workers(state).await {
        Ok((workers, incompatible_workers)) => {
            state.last_workers.remember(&workers);
            Fleet {
                queue_state: QueueState::Reachable,
                workers,
                workers_stale: false,
                incompatible_workers,
            }
        }
        Err(error) => {
            warn!(%error, "The message queue is unreachable; showing the last worker list");
            Fleet {
                queue_state: QueueState::Unreachable,
                workers: state.last_workers.get(),
                workers_stale: true,
                incompatible_workers: Vec::new(),
            }
        }
    }
}

/// The text a worker search looks in: its id, host name, IP addresses,
/// version and OS.
fn worker_text(worker: &WorkerInfo) -> Vec<&str> {
    let mut text = vec![worker.id.as_str(), worker.version.as_str()];
    text.extend(worker.hostname.as_deref());
    text.extend(worker.os.as_deref());
    text.extend(worker.ip_addresses.iter().map(String::as_str));
    text
}

/// Whether one of `text` contains `search` (trimmed, ignoring case); no
/// search keeps everything.
fn matches_search(search: Option<&str>, text: &[&str]) -> bool {
    let Some(search) = search.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    let search = search.to_lowercase();
    text.iter().any(|t| t.to_lowercase().contains(&search))
}

/// The page `window` of `items`, with its pagination.
fn page_of<T>(items: Vec<T>, window: PageWindow) -> (Vec<T>, Pagination) {
    let pagination = window.pagination(items.len() as u64);
    let page = items
        .into_iter()
        .skip(usize::try_from(window.offset()).unwrap_or(usize::MAX))
        .take(usize::try_from(window.limit()).unwrap_or(usize::MAX))
        .collect();
    (page, pagination)
}

#[utoipa::path(
    get,
    path = "/queues",
    tag = "System",
    operation_id = "listSystemQueues",
    summary = "List MQ queue depths",
    description = "Returns a page of the message queue streams' depths (shared operation tasks, each live worker's pinned tasks, this server's replies, dead letters), split into unread and pending entries. `search` keeps the streams whose name contains it, ignoring case. Empty while the queue is unreachable. Requires `system:view` permission.",
    params(SystemListQuery),
    responses(
        (status = 200, description = "Queue depths", body = QueuesResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, query))]
pub async fn list_queues(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppQuery(query): AppQuery<SystemListQuery>,
) -> Result<Json<QueuesResponse>, AppError> {
    auth_user.require_permission(perm::SYSTEM_VIEW)?;

    let window = PageWindow::new(query.page, query.per_page)?;
    let queues = read_queues(&state)
        .await
        .into_iter()
        .filter(|queue| matches_search(query.search.as_deref(), &[queue.name.as_str()]))
        .collect();
    let (queues, pagination) = page_of(queues, window);
    Ok(Json(QueuesResponse { queues, pagination }))
}

#[utoipa::path(
    get,
    path = "/overview",
    tag = "System",
    operation_id = "getSystemOverview",
    summary = "Aggregated system health",
    description = "Returns the worker counts (live, taking work, tasks in flight; `GET /admin/system/workers` lists the workers), whether the fleet takes work (`intake`), submissions in flight, queued and parked (waiting until every plugin they need, of any kind `Provided` names, has an enabled provider), the unresolved DLQ count, and each server's readiness (`servers`: whether it passes `GET /readyz`, and the plugins it lacks while another server serves them) in a single response. While the message queue is unreachable, `queue_state` is `unreachable` and the worker counts are of the list last read, marked by `workers_stale`. Requires `system:view` permission.",
    responses(
        (status = 200, description = "System overview", body = SystemOverviewResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user))]
pub async fn system_overview(
    auth_user: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<SystemOverviewResponse>, AppError> {
    auth_user.require_permission(perm::SYSTEM_VIEW)?;

    let Fleet {
        queue_state,
        workers,
        workers_stale,
        incompatible_workers,
    } = worker_list(&state).await;

    let backlog = read_backlog(&state.db).await?;
    let (servers, servers_mixed) = read_server_readiness(&state).await?;

    Ok(Json(SystemOverviewResponse {
        queue_state,
        workers_live: workers.len() as u64,
        workers_accepting: workers.iter().filter(|w| w.accepting_work).count() as u64,
        in_flight: workers.iter().map(|w| u64::from(w.in_flight)).sum(),
        workers_stale,
        incompatible_workers,
        intake: state.worker_slots.intake(),
        submissions_in_progress: count(backlog.in_progress),
        submissions_queued: count(backlog.queued),
        submissions_parked: count(backlog.parked),
        dlq_unresolved_count: count(backlog.dlq_unresolved),
        servers,
        servers_mixed,
    }))
}

/// Each live server, by the one fleet decision `/readyz` and admission read
/// (`crate::fleet_decision`), with the plugins it lacks while another serves
/// them, and whether the servers serve different plugins (a misconfigured
/// fleet).
async fn read_server_readiness(
    state: &AppState,
) -> Result<(Vec<ServerReadiness>, bool), sea_orm::DbErr> {
    use crate::fleet_decision::{Decision, Replica};
    let replicas = crate::plugin_fleet::live_loaded(&state.db).await?.replicas;
    let decision = Decision::of(
        &state.plugin_lifecycle.enabled_generations(),
        &replicas
            .iter()
            .map(|r| Replica {
                server_id: &r.server_id,
                report: &r.report,
            })
            .collect::<Vec<_>>(),
    );
    let servers = decision
        .replicas
        .iter()
        .map(|replica| ServerReadiness {
            server_id: replica.server_id.clone(),
            ready: replica.ready,
            missing: replica.missing.iter().cloned().collect(),
        })
        .collect();
    Ok((servers, decision.mixed()))
}

/// A `COUNT(*)`, never negative.
fn count(n: i64) -> u64 {
    u64::try_from(n).unwrap_or(0)
}

/// The submission and dead-letter counts of the overview.
#[derive(Debug, sea_orm::FromQueryResult)]
struct Backlog {
    in_progress: i64,
    queued: i64,
    parked: i64,
    dlq_unresolved: i64,
}

/// The overview's counts in one statement: submissions in flight, queued
/// (and of those, parked: a plugin they need has no enabled provider,
/// `providers::runnable`), and unresolved dead letters.
/// Aggregate operator telemetry behind `system:view` (pinned by
/// `contestant_cannot_view_system_overview`): counts only, never a row the
/// visibility kernel governs.
async fn read_backlog(db: &common::db::DatabaseConnection) -> Result<Backlog, sea_orm::DbErr> {
    use sea_orm::FromQueryResult;
    let txn = db.begin().await?;
    let jit = crate::providers::jit_off(&txn).await?;
    let row = txn
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "WITH waiting AS (SELECT s.contest_type, s.language, s.problem_id, \
                                         s.status IN {queued} AS queued, COUNT(*) AS n \
                                  FROM submission s \
                                  WHERE s.status IN {queued} OR s.status IN {in_flight} \
                                  GROUP BY 1, 2, 3, 4), \
                      typed AS (SELECT queued, {open} AS open, n FROM waiting) \
                 SELECT COALESCE(SUM(n) FILTER (WHERE NOT queued), 0)::bigint AS in_progress, \
                        COALESCE(SUM(n) FILTER (WHERE queued AND open), 0)::bigint AS queued, \
                        COALESCE(SUM(n) FILTER (WHERE queued AND NOT open), 0)::bigint AS parked, \
                        (SELECT COUNT(*) FROM dead_letter_message WHERE NOT resolved)::bigint \
                            AS dlq_unresolved \
                 FROM typed",
                queued = StatusPhase::Queued.sql_list(),
                in_flight = StatusPhase::InFlight.sql_list(),
                open = crate::providers::runnable(
                    &crate::providers::NeedsOf {
                        contest_type: "waiting.contest_type",
                        language: "waiting.language",
                        problem_id: "waiting.problem_id",
                        problems: "SELECT problem_id FROM waiting",
                    },
                    &jit
                ),
            ),
        ))
        .await?
        .ok_or_else(|| sea_orm::DbErr::RecordNotFound("the overview counts".into()))?;
    txn.commit().await?;
    Backlog::from_query_result(&row, "")
}

/// The ids of the live workers that take work, the only workers a task can
/// be pinned to (see `common::worker::Intake`). Used by admin endpoints that
/// validate `target_worker_id` values before they are persisted on
/// submissions.
pub(crate) async fn accepting_worker_ids(state: &AppState) -> std::collections::HashSet<String> {
    read_workers(state)
        .await
        .into_iter()
        .filter(|w| w.accepting_work)
        .map(|w| w.id)
        .collect()
}

pub fn spawn_queue_depth_sampler(state: AppState, interval: Duration) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut previous_queue_depths = HashMap::new();
        let mut previous_submission_in_flight = HashMap::new();
        let mut previous_submission_judge_queue_depth = 0;

        loop {
            ticker.tick().await;
            common::deadline::bounded(
                "metrics.queue_depth_sampler",
                common::deadline::BACKGROUND_STEP,
                async {
                    record_queue_depths(&state, &mut previous_queue_depths).await;
                    record_submission_lifecycle_metrics(
                        &state,
                        &mut previous_submission_in_flight,
                        &mut previous_submission_judge_queue_depth,
                    )
                    .await;
                },
            )
            .await;
        }
    });
}

/// Shared operation backlog at which the depth sampler raises an error: work
/// is arriving faster than the workers take it, and under `noeviction` a full
/// Redis refuses every write. Watch `broccoli_mq_queue_depth{queue_role="operation"}`.
const SHARED_BACKLOG_ALARM: u64 = 50_000;

async fn record_queue_depths(state: &AppState, previous: &mut HashMap<QueueDepthKey, u64>) {
    let queues = read_queues(state).await;
    for queue in &queues {
        if queue_role(state, &queue.name) != mq::StreamRole::Shared.as_str() {
            continue;
        }
        let before = previous
            .get(&QueueDepthKey {
                role: mq::StreamRole::Shared.as_str().into(),
                name: queue.name.clone(),
            })
            .copied()
            .unwrap_or(0);
        if queue.depth >= SHARED_BACKLOG_ALARM && before < SHARED_BACKLOG_ALARM {
            tracing::error!(
                stream = %queue.name,
                depth = queue.depth,
                threshold = SHARED_BACKLOG_ALARM,
                "The shared operation backlog crossed its alarm threshold; add workers or find what stopped them"
            );
        }
    }
    let samples = queues
        .iter()
        .map(|queue| {
            QueueDepthSample::new(queue_role(state, &queue.name), &queue.name, queue.depth)
        })
        .collect();

    for delta in queue_depth_deltas(previous, samples) {
        let attrs = [
            KeyValue::new("queue.role", delta.key.role.clone()),
            KeyValue::new("queue.name", delta.key.name.clone()),
        ];
        state.metrics.mq_queue_depth.add(delta.delta, &attrs);
    }
}

async fn record_submission_lifecycle_metrics(
    state: &AppState,
    previous_in_flight: &mut HashMap<SubmissionInFlightKey, u64>,
    previous_judge_queue_depth: &mut u64,
) {
    match read_submission_in_flight_samples(state).await {
        Ok(samples) => {
            for delta in submission_in_flight_deltas(previous_in_flight, samples) {
                let attrs = [
                    KeyValue::new("row.kind", delta.key.row_kind.clone()),
                    KeyValue::new("state", delta.key.state.clone()),
                ];
                state.metrics.submission_in_flight.add(delta.delta, &attrs);
            }
        }
        Err(e) => warn!(error = ?e, "Submission in-flight metric sampling failed"),
    }

    match crate::dispatcher::queue_depth::count_queued_rows(&state.db).await {
        Ok(depth) => {
            let delta = submission_judge_queue_depth_delta(previous_judge_queue_depth, depth);
            if delta != 0 {
                state
                    .metrics
                    .submission_judge_queue_depth
                    .add(delta, &[KeyValue::new("source", "postgres_status_queued")]);
            }
        }
        Err(e) => warn!(error = ?e, "Submission judge queue depth metric sampling failed"),
    }

    match read_pending_submission_ages(state).await {
        Ok(samples) => {
            for sample in samples {
                let attrs = [
                    KeyValue::new("row.kind", sample.row_kind),
                    KeyValue::new("state", "Pending"),
                ];
                state
                    .metrics
                    .submission_age_in_pending_seconds
                    .record(sample.age_seconds, &attrs);
            }
        }
        Err(e) => warn!(error = ?e, "Submission pending-age metric sampling failed"),
    }
}

fn queue_role(state: &AppState, queue_name: &str) -> &'static str {
    state
        .mq
        .topology()
        .role_of(queue_name)
        .map_or("unknown", mq::StreamRole::as_str)
}

fn queue_depth_deltas(
    previous: &mut HashMap<QueueDepthKey, u64>,
    samples: Vec<QueueDepthSample>,
) -> Vec<QueueDepthDelta> {
    let mut current = HashMap::new();
    for sample in samples {
        current.insert(sample.key, sample.depth);
    }

    let mut deltas = Vec::new();
    for (key, depth) in &current {
        let prior = previous.get(key).copied().unwrap_or(0);
        let delta = *depth as i64 - prior as i64;
        if delta != 0 {
            deltas.push(QueueDepthDelta {
                key: key.clone(),
                delta,
            });
        }
    }

    for (key, depth) in previous.iter() {
        if !current.contains_key(key) && *depth != 0 {
            deltas.push(QueueDepthDelta {
                key: key.clone(),
                delta: -(*depth as i64),
            });
        }
    }

    deltas.sort_by(|a, b| a.key.cmp(&b.key));
    *previous = current;
    deltas
}

async fn read_submission_in_flight_samples(
    state: &AppState,
) -> Result<Vec<SubmissionInFlightSample>, AppError> {
    let mut samples = Vec::new();
    for (row_kind, table) in [
        ("submission", "submission"),
        ("code_run", "code_run"),
        ("submission_judgement", "submission_judgement"),
    ] {
        samples.extend(read_status_count_samples(state, row_kind, table).await?);
    }
    Ok(samples)
}

async fn read_status_count_samples(
    state: &AppState,
    row_kind: &'static str,
    table: &'static str,
) -> Result<Vec<SubmissionInFlightSample>, AppError> {
    let sql = format!(
        r#"
        SELECT status::text AS state, COUNT(*)::bigint AS count
          FROM {table}
         WHERE status NOT IN {terminal}
         GROUP BY status
        "#,
        terminal = common::StatusPhase::Terminal.sql_list()
    );
    let rows = state
        .db
        .query_all_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await?;

    let mut samples = Vec::with_capacity(rows.len());
    for row in rows {
        let state = row
            .try_get::<String>("", "state")
            .map_err(|e| AppError::Internal(e.to_string()))?;
        let count = row
            .try_get::<i64>("", "count")
            .map_err(|e| AppError::Internal(e.to_string()))?;
        if count > 0 {
            samples.push(SubmissionInFlightSample::new(row_kind, state, count as u64));
        }
    }
    Ok(samples)
}

struct PendingAgeSample {
    row_kind: &'static str,
    age_seconds: f64,
}

/// How long each `Pending` dispatch unit has waited since its lease was last
/// stamped (or since it was created), measured on the database clock that
/// stamps the lease. A submission is counted through its judgement.
async fn read_pending_submission_ages(state: &AppState) -> Result<Vec<PendingAgeSample>, AppError> {
    let mut samples = Vec::new();
    for (row_kind, table) in [
        ("submission_judgement", "submission_judgement"),
        ("code_run", "code_run"),
    ] {
        let rows = state
            .db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                format!(
                    "SELECT GREATEST(EXTRACT(EPOCH FROM \
                         NOW() - COALESCE(lease_heartbeat_at, created_at)), 0)::float8 AS age \
                     FROM {table} WHERE status = $1"
                ),
                [SubmissionStatus::Pending.as_str().into()],
            ))
            .await?;
        for row in rows {
            let age_seconds = row
                .try_get::<f64>("", "age")
                .map_err(|e| AppError::Internal(e.to_string()))?;
            samples.push(PendingAgeSample {
                row_kind,
                age_seconds,
            });
        }
    }
    Ok(samples)
}

fn submission_judge_queue_depth_delta(previous: &mut u64, current: u64) -> i64 {
    let delta = current as i64 - *previous as i64;
    *previous = current;
    delta
}

fn submission_in_flight_deltas(
    previous: &mut HashMap<SubmissionInFlightKey, u64>,
    samples: Vec<SubmissionInFlightSample>,
) -> Vec<SubmissionInFlightDelta> {
    let mut current = HashMap::new();
    for sample in samples {
        current.insert(sample.key, sample.count);
    }

    let mut deltas = Vec::new();
    for (key, count) in &current {
        let prior = previous.get(key).copied().unwrap_or(0);
        let delta = *count as i64 - prior as i64;
        if delta != 0 {
            deltas.push(SubmissionInFlightDelta {
                key: key.clone(),
                delta,
            });
        }
    }

    for (key, count) in previous.iter() {
        if !current.contains_key(key) && *count != 0 {
            deltas.push(SubmissionInFlightDelta {
                key: key.clone(),
                delta: -(*count as i64),
            });
        }
    }

    deltas.sort_by(|a, b| a.key.cmp(&b.key));
    *previous = current;
    deltas
}

#[derive(Debug, Clone, Eq, PartialEq, Hash, Ord, PartialOrd)]
struct QueueDepthKey {
    role: String,
    name: String,
}

#[derive(Debug, Clone)]
struct QueueDepthSample {
    key: QueueDepthKey,
    depth: u64,
}

impl QueueDepthSample {
    fn new(role: impl Into<String>, name: impl Into<String>, depth: u64) -> Self {
        Self {
            key: QueueDepthKey {
                role: role.into(),
                name: name.into(),
            },
            depth,
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq)]
struct QueueDepthDelta {
    key: QueueDepthKey,
    delta: i64,
}

impl QueueDepthDelta {
    #[cfg(test)]
    fn new(role: impl Into<String>, name: impl Into<String>, delta: i64) -> Self {
        Self {
            key: QueueDepthKey {
                role: role.into(),
                name: name.into(),
            },
            delta,
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Hash, Ord, PartialOrd)]
struct SubmissionInFlightKey {
    row_kind: String,
    state: String,
}

#[derive(Debug, Clone)]
struct SubmissionInFlightSample {
    key: SubmissionInFlightKey,
    count: u64,
}

impl SubmissionInFlightSample {
    fn new(row_kind: impl Into<String>, state: impl Into<String>, count: u64) -> Self {
        Self {
            key: SubmissionInFlightKey {
                row_kind: row_kind.into(),
                state: state.into(),
            },
            count,
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq)]
struct SubmissionInFlightDelta {
    key: SubmissionInFlightKey,
    delta: i64,
}

impl SubmissionInFlightDelta {
    #[cfg(test)]
    fn new(row_kind: impl Into<String>, state: impl Into<String>, delta: i64) -> Self {
        Self {
            key: SubmissionInFlightKey {
                row_kind: row_kind.into(),
                state: state.into(),
            },
            delta,
        }
    }
}

/// The live workers (see [`common::liveness`]) with the payload each last
/// wrote, sorted by id. Empty when Redis is unavailable.
/// The worker list the overview last read, shown marked stale while the
/// queue is unreachable.
#[derive(Clone, Default)]
pub struct LastWorkers(std::sync::Arc<std::sync::Mutex<Vec<WorkerInfo>>>);

impl LastWorkers {
    fn remember(&self, workers: &[WorkerInfo]) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = workers.to_vec();
    }

    fn get(&self) -> Vec<WorkerInfo> {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

/// The live workers; empty when Redis cannot be read (logged).
pub(crate) async fn read_workers(state: &AppState) -> Vec<WorkerInfo> {
    try_read_workers(state)
        .await
        .map(|(workers, _)| workers)
        .unwrap_or_else(|e| {
            warn!(error = %e, "Reading worker liveness keys failed");
            Vec::new()
        })
}

/// The live workers, or why Redis could not be read. Without a Redis client
/// (development without a queue) there are none.
async fn try_read_workers(
    state: &AppState,
) -> Result<(Vec<WorkerInfo>, Vec<IncompatibleWorker>), String> {
    let Some(client) = state.redis_client.as_ref() else {
        return Ok((Vec::new(), Vec::new()));
    };
    let (current, incompatible) =
        read_worker_payloads(client, &state.config.mq.operation_queue_name)
            .await
            .map_err(|e| e.to_string())?;
    Ok((
        current
            .into_iter()
            .map(|(node, p)| WorkerInfo {
                accepting_work: p.accepts_work(),
                id: node.id,
                started_at: p.started_at,
                last_seen: p.last_seen,
                seconds_since_last_seen: node.age.as_secs(),
                in_flight: p.in_flight,
                max_concurrency: p.max_concurrency,
                fairness_mode: p.fairness_mode,
                sandbox_backend: p.sandbox_backend,
                version: p.version,
                hostname: p.hostname,
                ip_addresses: p.ip_addresses,
                os: p.os,
                arch: p.arch,
                cpu_count: p.cpu_count,
                pid: p.pid,
                missing_platform_tools: p.intake.missing_platform_tools().to_vec(),
            })
            .collect(),
        incompatible,
    ))
}

/// The live workers in `namespace` with their parsed heartbeat payloads, and
/// the number of live servers, in the same round trips as
/// [`read_worker_payloads`]. Empty and 0 when Redis is unavailable.
pub(crate) async fn read_worker_payloads_and_server_count(
    client: &redis::Client,
    namespace: &str,
) -> (Vec<(liveness::LiveNode, HeartbeatPayload)>, usize) {
    let read = match client.get_multiplexed_async_connection().await {
        Ok(mut conn) => liveness::live_workers_and_server_count(&mut conn, namespace).await,
        Err(e) => Err(e),
    };
    match read {
        Ok((nodes, servers)) => (parse_worker_payloads(nodes).0, servers),
        Err(e) => {
            warn!(error = %e, "Reading liveness keys failed");
            (Vec::new(), 0)
        }
    }
}

/// The live workers' heartbeats: those this build reads, and those of
/// another version, each of which is logged as an error at most once per
/// [`INCOMPATIBLE_LOG_EVERY`] by worker, since such a worker takes no work.
fn parse_worker_payloads(
    nodes: Vec<liveness::LiveNode>,
) -> (
    Vec<(liveness::LiveNode, HeartbeatPayload)>,
    Vec<IncompatibleWorker>,
) {
    let mut current = Vec::new();
    let mut incompatible = Vec::new();
    for node in nodes {
        match serde_json::from_str::<HeartbeatPayload>(&node.payload) {
            Ok(payload) => current.push((node, payload)),
            Err(e) => {
                let version = serde_json::from_str::<serde_json::Value>(&node.payload)
                    .ok()
                    .and_then(|v| v.get("version")?.as_str().map(str::to_string));
                if incompatible_log_due(&node.id) {
                    tracing::error!(
                        worker_id = %node.id,
                        worker_version = version.as_deref().unwrap_or("unknown"),
                        server_version = env!("CARGO_PKG_VERSION"),
                        error = %e,
                        "A live worker's heartbeat is of another version and the worker takes \
                         no work; upgrade servers and workers together"
                    );
                }
                incompatible.push(IncompatibleWorker {
                    id: node.id,
                    version,
                    seconds_since_last_seen: node.age.as_secs(),
                    reason: e.to_string(),
                });
            }
        }
    }
    (current, incompatible)
}

#[cfg(test)]
mod incompatible_tests {
    use super::*;

    fn node(id: &str, payload: serde_json::Value) -> liveness::LiveNode {
        liveness::LiveNode {
            id: id.into(),
            payload: payload.to_string(),
            age: Duration::from_secs(2),
        }
    }

    /// A worker of another version stays visible as incompatible, with the
    /// version its heartbeat names, instead of vanishing from the fleet.
    #[test]
    fn a_heartbeat_of_another_version_is_reported_not_dropped() {
        let current = serde_json::to_value(HeartbeatPayload {
            id: "new".into(),
            started_at: chrono::DateTime::UNIX_EPOCH,
            last_seen: chrono::DateTime::UNIX_EPOCH,
            in_flight: 0,
            max_concurrency: Some(1),
            fairness_mode: "unknown".into(),
            sandbox_backend: "mock".into(),
            version: "test".into(),
            hostname: None,
            ip_addresses: Vec::new(),
            os: None,
            arch: None,
            cpu_count: None,
            pid: None,
            intake: common::worker::Intake::Accepting,
            database_connections: 0,
        })
        .unwrap();
        let mut older = current.clone();
        older
            .as_object_mut()
            .unwrap()
            .remove("database_connections");
        older["version"] = "0.0.9".into();
        let (read, incompatible) =
            parse_worker_payloads(vec![node("new", current), node("old", older)]);
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].0.id, "new");
        assert_eq!(incompatible.len(), 1);
        assert_eq!(incompatible[0].id, "old");
        assert_eq!(incompatible[0].version.as_deref(), Some("0.0.9"));
        assert!(incompatible[0].reason.contains("database_connections"));
    }

    #[test]
    fn an_incompatible_worker_is_logged_once_a_minute() {
        assert!(incompatible_log_due("logged-once"));
        assert!(!incompatible_log_due("logged-once"));
        assert!(incompatible_log_due("another"));
    }
}

/// How often one incompatible worker is logged again.
const INCOMPATIBLE_LOG_EVERY: Duration = Duration::from_secs(60);

/// Whether worker `id`'s incompatible heartbeat is due another log line.
fn incompatible_log_due(id: &str) -> bool {
    static LOGGED: std::sync::LazyLock<std::sync::Mutex<HashMap<String, std::time::Instant>>> =
        std::sync::LazyLock::new(Default::default);
    let now = std::time::Instant::now();
    let mut logged = LOGGED.lock().unwrap_or_else(|p| p.into_inner());
    logged.retain(|_, at| now.duration_since(*at) < INCOMPATIBLE_LOG_EVERY);
    if logged.contains_key(id) {
        return false;
    }
    logged.insert(id.to_string(), now);
    true
}

/// The live workers in `namespace` with their parsed heartbeat payloads,
/// sorted by id.
async fn read_worker_payloads(
    client: &redis::Client,
    namespace: &str,
) -> redis::RedisResult<(
    Vec<(liveness::LiveNode, HeartbeatPayload)>,
    Vec<IncompatibleWorker>,
)> {
    let mut conn = client.get_multiplexed_async_connection().await?;
    let nodes = liveness::live_nodes(&mut conn, namespace, NodeRole::Worker).await?;
    Ok(parse_worker_payloads(nodes))
}

/// Depth of every stream of the queue: the shared and dead-letter streams,
/// each worker's private stream (live, or dead and not yet drained) and this
/// server's reply stream.
pub(crate) async fn read_queues(state: &AppState) -> Vec<QueueInfo> {
    try_read_queues(state).await.unwrap_or_else(|e| {
        warn!(error = %e, "MQ depth lookup failed");
        Vec::new()
    })
}

/// [`read_queues`], or why the queue could not be read.
async fn try_read_queues(state: &AppState) -> Result<Vec<QueueInfo>, String> {
    let mq = &state.mq;
    let topology = mq.topology();
    let mut keys = vec![
        topology.shared(),
        topology.dead_letter(),
        topology.reply(&state.config.server.id),
    ];
    // Live workers' private streams, and dead workers' until they are drained.
    keys.extend(
        read_workers(state)
            .await
            .iter()
            .map(|worker| topology.private(&worker.id)),
    );
    match mq.pinned_workers().await {
        Ok(ids) => keys.extend(ids.iter().map(|id| topology.private(id))),
        Err(e) => warn!(error = %e, "Reading the pinned workers failed"),
    }
    keys.sort();
    keys.dedup();
    let depths = mq.depths(&keys).await.map_err(|e| e.to_string())?;
    Ok(depths
        .into_iter()
        .map(|d| QueueInfo {
            name: d.key,
            depth: d.unread + d.pending,
            breakdown: HashMap::from([
                ("unread".to_string(), d.unread),
                ("pending".to_string(), d.pending),
            ]),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_depth_delta_tracks_absolute_samples() {
        let mut previous = HashMap::new();

        let deltas = queue_depth_deltas(
            &mut previous,
            vec![
                QueueDepthSample::new("operation", "operation_tasks", 4),
                QueueDepthSample::new("dlq", "operation_dlq", 1),
            ],
        );
        assert_eq!(
            deltas,
            vec![
                QueueDepthDelta::new("dlq", "operation_dlq", 1),
                QueueDepthDelta::new("operation", "operation_tasks", 4),
            ]
        );

        let deltas = queue_depth_deltas(
            &mut previous,
            vec![QueueDepthSample::new("operation", "operation_tasks", 2)],
        );
        assert_eq!(
            deltas,
            vec![
                QueueDepthDelta::new("dlq", "operation_dlq", -1),
                QueueDepthDelta::new("operation", "operation_tasks", -2),
            ]
        );
    }

    #[test]
    fn submission_in_flight_delta_tracks_state_samples() {
        let mut previous = HashMap::new();

        let deltas = submission_in_flight_deltas(
            &mut previous,
            vec![
                SubmissionInFlightSample::new("submission", "Queued", 4),
                SubmissionInFlightSample::new("submission", "Pending", 2),
            ],
        );
        assert_eq!(
            deltas,
            vec![
                SubmissionInFlightDelta::new("submission", "Pending", 2),
                SubmissionInFlightDelta::new("submission", "Queued", 4),
            ]
        );

        let deltas = submission_in_flight_deltas(
            &mut previous,
            vec![SubmissionInFlightSample::new("submission", "Pending", 1)],
        );
        assert_eq!(
            deltas,
            vec![
                SubmissionInFlightDelta::new("submission", "Pending", -1),
                SubmissionInFlightDelta::new("submission", "Queued", -4),
            ]
        );
    }

    #[test]
    fn submission_judge_queue_depth_delta_tracks_absolute_count() {
        let mut previous = 0;

        assert_eq!(submission_judge_queue_depth_delta(&mut previous, 7), 7);
        assert_eq!(submission_judge_queue_depth_delta(&mut previous, 3), -4);
        assert_eq!(submission_judge_queue_depth_delta(&mut previous, 3), 0);
    }

    #[test]
    fn submission_lifecycle_sampler_metrics_export_contract_labels() {
        let _guard = crate::metrics_test_lock();
        let (metrics, registry) =
            common::observability::init_metrics("broccoli-submission-lifecycle-test");

        metrics.submission_in_flight.add(
            2,
            &[
                KeyValue::new("row.kind", "submission"),
                KeyValue::new("state", "Pending"),
            ],
        );
        metrics
            .submission_judge_queue_depth
            .add(3, &[KeyValue::new("source", "postgres_status_queued")]);
        metrics.submission_age_in_pending_seconds.record(
            4.0,
            &[
                KeyValue::new("row.kind", "submission"),
                KeyValue::new("state", "Pending"),
            ],
        );

        let families = registry.gather();
        let in_flight = families
            .iter()
            .find(|family| family.name() == "broccoli_submission_in_flight")
            .expect("submission in-flight metric should be exported");
        assert!(in_flight.get_metric().iter().any(|metric| {
            metric
                .get_label()
                .iter()
                .any(|label| label.name() == "row_kind" && label.value() == "submission")
        }));
        assert!(in_flight.get_metric().iter().any(|metric| {
            metric
                .get_label()
                .iter()
                .any(|label| label.name() == "state" && label.value() == "Pending")
        }));

        let queue_depth = families
            .iter()
            .find(|family| family.name() == "broccoli_submission_judge_queue_depth")
            .expect("submission judge queue depth metric should be exported");
        assert!(queue_depth.get_metric().iter().any(|metric| {
            metric
                .get_label()
                .iter()
                .any(|label| label.name() == "source" && label.value() == "postgres_status_queued")
        }));

        let pending_age = families
            .iter()
            .find(|family| family.name() == "broccoli_submission_age_in_pending_seconds")
            .expect("submission pending-age metric should be exported");
        assert!(pending_age.get_metric().iter().any(|metric| {
            metric
                .get_label()
                .iter()
                .any(|label| label.name() == "state" && label.value() == "Pending")
        }));
    }
}
