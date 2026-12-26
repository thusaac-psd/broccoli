use std::collections::HashMap;
use std::time::Duration;

use axum::{Json, extract::State};
use broccoli_server_sdk::permissions as perm;
use common::{StatusPhase, SubmissionStatus};
use opentelemetry::KeyValue;
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};
use tracing::{info, instrument, warn};

use common::liveness::{self, NodeRole};
use common::worker::HeartbeatPayload;

use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::extractors::query::AppQuery;
use crate::models::shared::{PageWindow, Pagination};
use crate::models::system::{
    ClientIssueEntry, ClientIssueKindCount, ClientIssueKindTally, ClientIssuesResponse,
    ClientIssuesSummary, FleetCounts, FleetEntry, FleetResponse, FleetState, IncompatibleWorker,
    JudgingHold, JudgingPulse, LastSubmission, ListClientIssuesParams, ListFleetParams,
    ListQueueParams, ListSystemErrorsParams, LogNodeRole, NodeLogsParams, NodeLogsResponse,
    OfflineWorker, OpsUser, PlaceHoldRequest, QueueEntry, QueueInfo, QueuePhase, QueueResponse,
    QueueState, QueueUnitKind, QueuesResponse, ServerReadiness, StaffAlertsResponse,
    SystemErrorCount, SystemErrorEntry, SystemErrorsResponse, SystemListQuery,
    SystemOverviewResponse, TrendMinute, WorkerInfo, WorkersResponse,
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

/// The workers seen in the last 12 hours that are not live now. While the
/// queue is unreachable nobody can tell which workers are live: none.
async fn offline_workers(
    state: &AppState,
    queue_state: QueueState,
    workers: &[WorkerInfo],
    incompatible: &[IncompatibleWorker],
) -> Result<Vec<OfflineWorker>, AppError> {
    if queue_state == QueueState::Unreachable {
        return Ok(Vec::new());
    }
    let live: Vec<String> = workers
        .iter()
        .map(|w| w.id.clone())
        .chain(incompatible.iter().map(|w| w.id.clone()))
        .collect();
    Ok(crate::services::worker_sightings::offline(&state.db, &live)
        .await?
        .into_iter()
        .map(offline_worker)
        .collect())
}

#[utoipa::path(
    get,
    path = "/fleet",
    tag = "System",
    operation_id = "listFleet",
    summary = "Every judging machine, live or gone silent",
    description = "One row per machine: the live workers and those seen in the last 12 hours that stopped sending heartbeats, offline first, then those taking no work, then busy, then idle, each by name. `q` matches the id, hostname or an address. Paged, 50 per page by default; `counts` counts every machine by state, whatever the search. Requires `system:view` permission.",
    params(ListFleetParams),
    responses(
        (status = 200, description = "The fleet", body = FleetResponse),
        (status = 400, description = "Invalid page (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, params), fields(user_id = auth_user.user_id))]
pub async fn list_fleet(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppQuery(params): AppQuery<ListFleetParams>,
) -> Result<Json<FleetResponse>, AppError> {
    auth_user.require_permission(perm::SYSTEM_VIEW)?;
    let window = drill_down_window(params.page, params.per_page)?;
    let workers = worker_list(&state).await;
    let offline = offline_workers(
        &state,
        workers.queue_state,
        &workers.workers,
        &workers.incompatible_workers,
    )
    .await?;
    let mut entries: Vec<FleetEntry> = offline
        .into_iter()
        .map(|w| FleetEntry {
            id: w.id,
            state: FleetState::Offline,
            hostname: w.hostname,
            ip_addresses: w.ip_addresses,
            seconds_since_last_seen: w.seconds_since_last_seen,
            live: None,
        })
        .chain(workers.workers.into_iter().map(|w| FleetEntry {
            id: w.id.clone(),
            state: if workers.workers_stale {
                FleetState::Stale
            } else if !w.accepting_work {
                FleetState::Refusing
            } else if w.in_flight > 0 {
                FleetState::Busy
            } else {
                FleetState::Idle
            },
            hostname: w.hostname.clone(),
            ip_addresses: w.ip_addresses.clone(),
            seconds_since_last_seen: w.seconds_since_last_seen,
            live: Some(w),
        }))
        .collect();
    let mut counts = FleetCounts::default();
    for e in &entries {
        *match e.state {
            FleetState::Offline => &mut counts.offline,
            FleetState::Refusing => &mut counts.refusing,
            FleetState::Stale => &mut counts.stale,
            FleetState::Busy => &mut counts.busy,
            FleetState::Idle => &mut counts.idle,
        } += 1;
    }
    let query = params
        .q
        .as_deref()
        .map(|q| q.trim().to_lowercase())
        .filter(|q| !q.is_empty());
    if let Some(q) = &query {
        entries.retain(|e| {
            e.id.to_lowercase().contains(q)
                || e.hostname
                    .as_deref()
                    .is_some_and(|h| h.to_lowercase().contains(q))
                || e.ip_addresses.iter().any(|ip| ip.contains(q.as_str()))
        });
    }
    entries.sort_by(fleet_order);
    let total = entries.len() as u64;
    let entries = entries
        .into_iter()
        .skip(usize::try_from(window.offset()).unwrap_or(usize::MAX))
        .take(usize::try_from(window.limit()).unwrap_or(usize::MAX))
        .collect();
    Ok(Json(FleetResponse {
        entries,
        pagination: window.pagination(total),
        counts,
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
    let mut overview = read_overview(&state).await?;
    overview.alerts =
        crate::services::ops_alerts::for_viewer(overview.alerts, |p| auth_user.has_permission(p));
    Ok(Json(overview))
}

#[utoipa::path(
    get,
    path = "/alerts",
    tag = "System",
    operation_id = "listStaffAlerts",
    summary = "What needs the caller now",
    description = "Returns the alerts the caller's permissions cover, critical first: the operations alerts with `system:view` (as `GET /admin/system/overview` has them) and the questions waiting on a judge in the active contests with `contest:manage`; and, with `submission:rejudge`, the judging holds in force. Requires `system:view` or `contest:manage` permission.",
    responses(
        (status = 200, description = "The caller's alerts", body = StaffAlertsResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user))]
pub async fn list_staff_alerts(
    auth_user: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<StaffAlertsResponse>, AppError> {
    auth_user.require_any_permission(&[perm::SYSTEM_VIEW, perm::CONTEST_MANAGE])?;
    let alerts = if auth_user.has_permission(perm::SYSTEM_VIEW) {
        read_overview(&state).await?.alerts
    } else {
        // The operations figures are not this viewer's: read only what
        // their alerts need.
        let questions = crate::services::waiting_questions::read(
            &state.db,
            state.clock.now(),
            Some(auth_user.user_id),
        )
        .await?;
        crate::services::ops_alerts::assess(&crate::services::ops_alerts::Inputs {
            questions,
            ..Default::default()
        })
    };
    let holds = if auth_user.has_permission(perm::SUBMISSION_REJUDGE) {
        crate::services::judging_holds::list(&state.db).await?
    } else {
        Vec::new()
    };
    Ok(Json(StaffAlertsResponse {
        holds: holds.into_iter().map(judging_hold).collect(),
        alerts: crate::services::ops_alerts::for_viewer(alerts, |p| auth_user.has_permission(p)),
    }))
}

/// The overview with every alert in it, whoever may see each: what the
/// overview route shows a viewer (filtered by `ops_alerts::for_viewer`) and
/// what the alert channels send (`services::alert_channels`).
pub(crate) async fn read_overview(state: &AppState) -> Result<SystemOverviewResponse, AppError> {
    let Fleet {
        queue_state,
        workers,
        workers_stale,
        incompatible_workers,
    } = worker_list(state).await;

    let backlog = read_backlog(&state.db).await?;
    let (servers, servers_mixed) = read_server_readiness(state).await?;
    let pulse = crate::services::ops_pulse::read(&state.db).await?;
    let holds = crate::services::judging_holds::list(&state.db).await?;
    let offline_workers =
        offline_workers(state, queue_state, &workers, &incompatible_workers).await?;
    let intake = state.worker_slots.intake();
    let client_issues = crate::services::client_issues::recent(&state.db).await?;
    let questions =
        crate::services::waiting_questions::read(&state.db, state.clock.now(), None).await?;
    let on_air = crate::services::broadcast_watch::read(&state.db, state.clock.now()).await?;

    let alerts = crate::services::ops_alerts::assess(&crate::services::ops_alerts::Inputs {
        queue_unreachable: queue_state == QueueState::Unreachable,
        intake: Some(intake),
        offline_workers: offline_workers.len() as u64,
        newest_offline_at: offline_workers.iter().map(|w| w.last_seen).max(),
        incompatible_workers: incompatible_workers.len() as u64,
        latency_p95_secs: pulse.p95_secs,
        oldest_waiting_secs: backlog.oldest_waiting_secs,
        system_errors: count(pulse.system_error_total()),
        trend: &pulse.trend,
        queued: count(backlog.queued),
        parked: count(backlog.parked),
        dead_letters: count(backlog.dlq_unresolved),
        newest_dead_letter_at: backlog.dlq_newest_at,
        servers_not_ready: servers.iter().filter(|s| !s.ready).count() as u64,
        servers_mixed,
        held: !holds.is_empty(),
        unreachable_users: count(client_issues.unreachable_now),
        unreachable_before: count(client_issues.unreachable_before),
        open_reports: count(client_issues.open_reports),
        newest_report_at: client_issues.newest_report_at,
        questions,
        on_air,
    });

    Ok(SystemOverviewResponse {
        queue_state,
        workers_live: workers.len() as u64,
        workers_accepting: workers.iter().filter(|w| w.accepting_work).count() as u64,
        in_flight: workers.iter().map(|w| u64::from(w.in_flight)).sum(),
        workers_stale,
        incompatible_workers,
        intake,
        submissions_in_progress: count(backlog.in_progress),
        submissions_queued: count(backlog.queued),
        submissions_parked: count(backlog.parked),
        dlq_unresolved_count: count(backlog.dlq_unresolved),
        servers,
        servers_mixed,
        submissions_held: count(backlog.held),
        judging: judging_pulse(pulse, backlog.oldest_waiting_secs),
        holds: holds.into_iter().map(judging_hold).collect(),
        offline_workers: offline_workers.len() as u64,
        client_issues: client_issues_summary(client_issues),
        alerts,
    })
}

fn judging_pulse(
    pulse: crate::services::ops_pulse::Pulse,
    oldest_waiting_secs: Option<f64>,
) -> JudgingPulse {
    use crate::services::ops_pulse::{ERROR_WINDOW_MINUTES, WINDOW_MINUTES};
    JudgingPulse {
        window_minutes: WINDOW_MINUTES as u32,
        error_window_minutes: ERROR_WINDOW_MINUTES as u32,
        judged: count(pulse.judged),
        submitted: count(pulse.submitted),
        latency_p50_secs: pulse.p50_secs,
        latency_p95_secs: pulse.p95_secs,
        latency_max_secs: pulse.max_secs,
        oldest_waiting_secs,
        system_errors: pulse
            .system_errors
            .into_iter()
            .map(|e| SystemErrorCount {
                code: e.code,
                count: count(e.count),
            })
            .collect(),
        trend: pulse
            .trend
            .into_iter()
            .map(|m| TrendMinute {
                minute: m.minute,
                submitted: count(m.submitted),
                judged: count(m.judged),
                latency_p95_secs: m.p95_secs,
                system_errors: count(m.system_errors),
            })
            .collect(),
    }
}

pub(crate) fn judging_hold(hold: crate::services::judging_holds::Hold) -> JudgingHold {
    JudgingHold {
        id: hold.id,
        problem_id: hold.problem_id,
        problem_title: hold.problem_title,
        reason: hold.reason,
        held_by: hold.held_by,
        held_at: hold.held_at,
        waiting: count(hold.waiting),
    }
}

fn client_issues_summary(recent: crate::services::client_issues::Recent) -> ClientIssuesSummary {
    use crate::services::client_issues::{ClientIssueKind, RECENT_MINUTES};
    ClientIssuesSummary {
        window_minutes: RECENT_MINUTES as u32,
        kinds: recent
            .kinds
            .into_iter()
            .filter_map(|k| match ClientIssueKind::parse(&k.kind) {
                Some(kind) => Some(ClientIssueKindCount {
                    kind,
                    users: count(k.users),
                    occurrences: count(k.occurrences),
                }),
                None => {
                    warn!(kind = %k.kind, "A client issue of an unknown kind is stored");
                    None
                }
            })
            .collect(),
        users: count(recent.users),
        open_reports: count(recent.open_reports),
    }
}

fn offline_worker(w: crate::services::worker_sightings::Offline) -> OfflineWorker {
    let ip_addresses = match serde_json::from_value(w.ip_addresses) {
        Ok(ips) => ips,
        Err(error) => {
            warn!(%error, worker_id = %w.worker_id, "A worker sighting's addresses do not parse");
            Vec::new()
        }
    };
    OfflineWorker {
        id: w.worker_id,
        hostname: w.hostname,
        ip_addresses,
        last_seen: w.last_seen_at,
        seconds_since_last_seen: count(w.seconds_since_last_seen),
    }
}

#[utoipa::path(
    post,
    path = "/holds",
    tag = "System",
    operation_id = "placeJudgingHold",
    summary = "Hold judging",
    description = "Holds judging of one problem (`problem_id`), or of every problem and code runs (no `problem_id`), for every server at once. Submissions are still accepted and wait `Queued`; what is already being judged finishes. A scope already held keeps its hold and takes the new reason. Release with `DELETE /admin/system/holds/{id}`. Requires `submission:rejudge` permission.",
    request_body = PlaceHoldRequest,
    responses(
        (status = 200, description = "The hold now in place", body = JudgingHold),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "No such problem (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload), fields(user_id = auth_user.user_id, problem_id = ?payload.problem_id))]
pub async fn place_judging_hold(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppJson(payload): AppJson<PlaceHoldRequest>,
) -> Result<Json<JudgingHold>, AppError> {
    auth_user.require_permission(perm::SUBMISSION_REJUDGE)?;
    let reason = payload.reason.trim();
    if reason.is_empty() || reason.chars().count() > HOLD_REASON_MAX_CHARS {
        return Err(AppError::Validation(format!(
            "reason must be 1 to {HOLD_REASON_MAX_CHARS} characters"
        )));
    }
    use crate::services::judging_holds::{Placed, place};
    match place(&state.db, payload.problem_id, reason, auth_user.user_id).await? {
        Placed::Held(hold) => {
            info!(hold_id = hold.id, problem_id = ?hold.problem_id, reason, "Judging held");
            Ok(Json(judging_hold(hold)))
        }
        Placed::NoSuchProblem => Err(AppError::NotFound("Problem not found".into())),
    }
}

/// The longest reason a judging hold takes.
pub const HOLD_REASON_MAX_CHARS: usize = 500;

#[utoipa::path(
    delete,
    path = "/holds/{id}",
    tag = "System",
    operation_id = "releaseJudgingHold",
    summary = "Release a judging hold",
    description = "Releases a judging hold. Every server claims the work it held at once, in arrival order. Requires `submission:rejudge` permission.",
    params(("id" = i32, Path, description = "Hold id")),
    responses(
        (status = 204, description = "Released"),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "No such hold (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(user_id = auth_user.user_id))]
pub async fn release_judging_hold(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
) -> Result<axum::http::StatusCode, AppError> {
    auth_user.require_permission(perm::SUBMISSION_REJUDGE)?;
    if !crate::services::judging_holds::release(&state.db, id).await? {
        return Err(AppError::NotFound(format!("judging hold {id} not found")));
    }
    info!(hold_id = id, "Judging hold released");
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete,
    path = "/workers/{id}/sighting",
    tag = "System",
    operation_id = "forgetOfflineWorker",
    summary = "Forget an offline worker",
    description = "Removes a worker that is no longer live from the offline list, for a machine taken out of the fleet. A worker that heartbeats again shows again. Requires `system:admin` permission.",
    params(("id" = String, Path, description = "Worker id")),
    responses(
        (status = 204, description = "Forgotten"),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "No such offline worker (NOT_FOUND)", body = ErrorBody),
        (status = 409, description = "The worker is live (CONFLICT)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(user_id = auth_user.user_id))]
pub async fn forget_offline_worker(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<String>,
) -> Result<axum::http::StatusCode, AppError> {
    auth_user.require_permission(perm::SYSTEM_ADMIN)?;
    if let Ok((live, incompatible)) = try_read_workers(&state).await
        && (live.iter().any(|w| w.id == id) || incompatible.iter().any(|w| w.id == id))
    {
        return Err(AppError::Conflict(format!("worker {id} is live")));
    }
    if !crate::services::worker_sightings::forget(&state.db, &id).await? {
        return Err(AppError::NotFound(format!("offline worker {id} not found")));
    }
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// The page of a drill-down list: 50 rows by default, at most 100.
fn drill_down_window(
    page: Option<u64>,
    per_page: Option<u64>,
) -> Result<crate::models::shared::PageWindow, AppError> {
    crate::models::shared::PageWindow::with_bounds(page, per_page, 50, 100)
}

/// A drill-down window in minutes: 60 by default, at most a day.
fn since_minutes(requested: Option<u32>) -> i64 {
    i64::from(requested.unwrap_or(60).clamp(1, 24 * 60))
}

#[utoipa::path(
    get,
    path = "/system-errors",
    tag = "System",
    operation_id = "listSystemErrors",
    summary = "Recent system errors, with who they hit",
    description = "Each judgement that ended as a system error in the window, the latest first: the contestant, the contest and problem, the error code and message, and whether it stands (the contestant sees it) or the retry may still take it back. Paged, 50 per page by default; `codes` counts every code in the window and search, whatever `code` picks. Requires `submission:view_all` permission.",
    params(ListSystemErrorsParams),
    responses(
        (status = 200, description = "System errors", body = SystemErrorsResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, params), fields(user_id = auth_user.user_id))]
pub async fn list_system_errors(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppQuery(params): AppQuery<ListSystemErrorsParams>,
) -> Result<Json<SystemErrorsResponse>, AppError> {
    // Staff see every contestant's submissions as the host stores them
    // (`permissions::STAFF`): these rows are submissions.
    auth_user.require_permission(perm::SUBMISSION_VIEW_ALL)?;
    let window = drill_down_window(params.page, params.per_page)?;
    let filter = crate::services::ops_pulse::SystemErrorFilter {
        search: params.q,
        code: params.code,
        contest_id: params.contest_id,
        problem_id: params.problem_id,
        since_minutes: since_minutes(params.since_minutes),
    };
    // The code counts and the page read one snapshot, so they agree.
    let snapshot = crate::services::read_snapshot::begin(&state.db).await?;
    let codes = crate::services::ops_pulse::system_error_codes(&snapshot, &filter).await?;
    let total: i64 = codes
        .iter()
        .filter(|(code, _)| filter.code.as_deref().is_none_or(|c| c == code))
        .map(|(_, n)| n)
        .sum();
    let rows = crate::services::ops_pulse::list_system_errors(
        &snapshot,
        &filter,
        window.limit(),
        window.offset(),
    )
    .await?;
    snapshot.commit().await?;
    Ok(Json(SystemErrorsResponse {
        pagination: window.pagination(u64::try_from(total).unwrap_or(0)),
        codes: codes
            .into_iter()
            .map(|(code, count)| SystemErrorCount {
                code,
                count: u64::try_from(count).unwrap_or(0),
            })
            .collect(),
        errors: rows
            .into_iter()
            .map(|r| SystemErrorEntry {
                judgement_id: r.judgement_id,
                submission_id: r.submission_id,
                version: r.version,
                at: r.finalized_at,
                error_code: r.error_code,
                error_message: r.error_message,
                stands: r.stands,
                user: OpsUser {
                    id: r.user_id,
                    username: r.username,
                    display_name: r.display_name,
                },
                problem_id: r.problem_id,
                problem_title: r.problem_title,
                contest_id: r.contest_id,
                contest_title: r.contest_title,
                problem_label: r.problem_label,
            })
            .collect(),
    }))
}

#[utoipa::path(
    get,
    path = "/queue",
    tag = "System",
    operation_id = "listJudgingQueue",
    summary = "The judgements and code runs waiting or being judged",
    description = "One page of the judging queue: with `phase=waiting` (the default) each judgement and code run waiting to be claimed, the longest waiting first, with whether a judging hold covers it (`held`) or a plugin it needs is disabled or loaded on no live server (`parked`); with `phase=running` each one a server has claimed, the longest running first, with that server. `q` matches a submission or code run id, or the contestant's username or display name or the problem's title; `problem_id` keeps one problem's. Paged, 50 per page by default; `waiting` and `running` count both phases under the search. Read on demand, never by the judging path. Requires `submission:view_all` permission.",
    params(ListQueueParams),
    responses(
        (status = 200, description = "The judging queue", body = QueueResponse),
        (status = 400, description = "Invalid page (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, params), fields(user_id = auth_user.user_id))]
pub async fn list_judging_queue(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppQuery(params): AppQuery<ListQueueParams>,
) -> Result<Json<QueueResponse>, AppError> {
    // The entries are submissions and their contestants: staff's to see
    // (`permissions::STAFF`), as on the system errors list.
    auth_user.require_permission(perm::SUBMISSION_VIEW_ALL)?;
    let window = drill_down_window(params.page, params.per_page)?;
    use crate::services::ops_queue::{Filter, Phase};
    let phase = params.phase.unwrap_or_default();
    let filter = Filter {
        phase: match phase {
            QueuePhase::Waiting => Phase::Waiting,
            QueuePhase::Running => Phase::Running,
        },
        search: params.q,
        problem_id: params.problem_id,
    };
    let page =
        crate::services::ops_queue::list(&state.db, &filter, window.limit(), window.offset())
            .await?;
    let entries = page
        .rows
        .into_iter()
        .map(|(r, waiting)| {
            let kind = match r.kind.as_str() {
                "judgement" => QueueUnitKind::Judgement,
                "code_run" => QueueUnitKind::CodeRun,
                other => return Err(AppError::Internal(format!("queue unit kind {other:?}"))),
            };
            let status = serde_json::from_value(serde_json::Value::String(r.status))
                .map_err(|e| AppError::Internal(format!("queue unit {} status: {e}", r.id)))?;
            Ok(QueueEntry {
                kind,
                id: r.id,
                submission_id: r.submission_id,
                version: r.version,
                status,
                user: OpsUser {
                    id: r.user_id,
                    username: r.username,
                    display_name: r.display_name,
                },
                problem_id: r.problem_id,
                problem_title: r.problem_title,
                contest_id: r.contest_id,
                contest_title: r.contest_title,
                problem_label: r.problem_label,
                language: r.language,
                queued_at: r.queued_at,
                waiting_secs: r.waiting_secs,
                running_secs: r.leased_at.and(r.running_secs),
                owner_server_id: r.owner_server_id,
                target_worker_id: r.target_worker_id,
                dispatch_retries: r.dispatch_retries,
                held: waiting.held,
                parked: waiting.parked,
            })
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    Ok(Json(QueueResponse {
        phase,
        entries,
        pagination: window.pagination(page.total),
        waiting: page.waiting,
        running: page.running,
    }))
}

/// Lines a log read shows unless it asks for another number.
const LOG_DEFAULT_LIMIT: u32 = 300;

#[utoipa::path(
    get,
    path = "/logs",
    tag = "System",
    operation_id = "readNodeLogs",
    summary = "A server's or worker's recent log",
    description = "The latest lines a server or worker logged, as its plain-text log writes them, read from the node's own memory: each node keeps its last 2000 lines (at most 1 MiB) and nothing more, so this shows what just happened, not history. The server asked answers for itself; any other node is asked through Redis and has 3 seconds to answer, else `answered` is false (a node that is down answers at once that way). `level`, `q` and `after` filter the lines; `limit` keeps the latest that match (300 by default, at most 2000). A node is asked only when this is called. Requires `system:admin` permission.",
    params(NodeLogsParams),
    responses(
        (status = 200, description = "The node's recent log", body = NodeLogsResponse),
        (status = 400, description = "Invalid node (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 503, description = "The message queue is unreachable (QUEUE_UNAVAILABLE)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, params), fields(user_id = auth_user.user_id))]
pub async fn read_node_logs(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppQuery(params): AppQuery<NodeLogsParams>,
) -> Result<Json<NodeLogsResponse>, AppError> {
    use common::node_logs::{LogPage, LogQuery, MAX_LIMIT, ask, ring};
    // A log can carry anything the node logged: an administrator's to read.
    auth_user.require_permission(perm::SYSTEM_ADMIN)?;
    let node = params.node.trim().to_string();
    if node.is_empty() || node.len() > 256 {
        return Err(AppError::Validation(
            "node must name a server or worker".into(),
        ));
    }
    let query = LogQuery {
        request_id: uuid::Uuid::new_v4().to_string(),
        after: params.after,
        level: params.level,
        search: params.q,
        limit: params
            .limit
            .unwrap_or(LOG_DEFAULT_LIMIT)
            .clamp(1, MAX_LIMIT),
    };
    let role = match params.role {
        LogNodeRole::Server => NodeRole::Server,
        LogNodeRole::Worker => NodeRole::Worker,
    };
    let answer = |answered: bool, page: LogPage| NodeLogsResponse {
        role: params.role,
        node: node.clone(),
        answered,
        lines: page.lines,
        latest_seq: page.latest_seq,
        oldest_seq: page.oldest_seq,
        truncated: page.truncated,
    };
    if role == NodeRole::Server && node == state.config.server.id {
        return Ok(Json(answer(true, ring().read(&query))));
    }
    let Some(client) = state.redis_client.as_deref() else {
        return Ok(Json(answer(false, LogPage::default())));
    };
    let mut conn = client.get_multiplexed_async_connection().await?;
    let page = ask(&mut conn, role, &node, &query).await.map_err(|e| {
        match e.downcast::<redis::RedisError>() {
            Ok(e) => AppError::from(e),
            Err(e) => AppError::Internal(format!("{role:?} {node}'s log answer: {e}")),
        }
    })?;
    Ok(Json(match page {
        Some(page) => answer(true, page),
        None => answer(false, LogPage::default()),
    }))
}

#[utoipa::path(
    get,
    path = "/client-issues",
    tag = "System",
    operation_id = "listClientIssues",
    summary = "What users' browsers ran into",
    description = "Issues signed-in browsers reported in the window (page crashes, failed requests, lost connections, outdated copies of the app) and technical problems users reported themselves, the latest first, each with the user, the contest, what the browser knew, and the user's latest submission (only for `submission:view_all`). Repeats of one issue are folded into one entry that counts them. Paged, 50 per page by default; `kinds` counts users and issues per kind in the window and search, whatever `kind` picks. Requires `system:view` permission.",
    params(ListClientIssuesParams),
    responses(
        (status = 200, description = "Client issues", body = ClientIssuesResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, params), fields(user_id = auth_user.user_id))]
pub async fn list_client_issues(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppQuery(params): AppQuery<ListClientIssuesParams>,
) -> Result<Json<ClientIssuesResponse>, AppError> {
    auth_user.require_permission(perm::SYSTEM_VIEW)?;
    // A user's submissions are `submission:view_all`'s to show, not
    // `system:view`'s.
    let can_view_submissions = auth_user.has_permission(perm::SUBMISSION_VIEW_ALL);
    let window = drill_down_window(params.page, params.per_page)?;
    let filter = crate::services::client_issues::Filter {
        search: params.q,
        kind: params.kind,
        user_id: params.user_id,
        open_only: params.open_only.unwrap_or(false),
        since_minutes: since_minutes(params.since_minutes),
    };
    // The kind counts and the page read one snapshot, so they agree.
    let snapshot = crate::services::read_snapshot::begin(&state.db).await?;
    let counts = crate::services::client_issues::kind_counts(&snapshot, &filter).await?;
    let kinds = counts
        .into_iter()
        .map(|c| {
            let kind = crate::services::client_issues::ClientIssueKind::parse(&c.kind)
                .ok_or_else(|| AppError::Internal(format!("client issue kind {:?}", c.kind)))?;
            Ok(ClientIssueKindTally {
                kind,
                users: u64::try_from(c.users).unwrap_or(0),
                issues: u64::try_from(c.issues).unwrap_or(0),
            })
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    let total: u64 = kinds
        .iter()
        .filter(|k| filter.kind.is_none_or(|kind| kind == k.kind))
        .map(|k| k.issues)
        .sum();
    let rows =
        crate::services::client_issues::list(&snapshot, &filter, window.limit(), window.offset())
            .await?;
    snapshot.commit().await?;
    let issues = rows
        .into_iter()
        .map(|r| {
            let kind = crate::services::client_issues::ClientIssueKind::parse(&r.kind)
                .ok_or_else(|| AppError::Internal(format!("client issue kind {:?}", r.kind)))?;
            let detail = serde_json::from_value(r.detail)
                .map_err(|e| AppError::Internal(format!("client issue {} detail: {e}", r.id)))?;
            let last_submission = match (
                r.last_submission_id,
                r.last_submission_status,
                r.last_submission_at,
            ) {
                (Some(id), Some(status), Some(at)) if can_view_submissions => {
                    let status = serde_json::from_value(serde_json::Value::String(status))
                        .map_err(|e| AppError::Internal(format!("submission {id} status: {e}")))?;
                    Some(LastSubmission { id, status, at })
                }
                _ => None,
            };
            Ok(ClientIssueEntry {
                id: r.id,
                kind,
                summary: r.summary,
                detail,
                occurrences: u32::try_from(r.occurrences).unwrap_or(0),
                client_addr: r.client_addr,
                first_at: r.first_at,
                last_at: r.last_at,
                resolved_at: r.resolved_at,
                resolved_by: r.resolved_by,
                user: OpsUser {
                    id: r.user_id,
                    username: r.username,
                    display_name: r.display_name,
                },
                contest_id: r.contest_id,
                contest_title: r.contest_title,
                has_screenshot: r.has_screenshot,
                last_submission,
            })
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    Ok(Json(ClientIssuesResponse {
        issues,
        pagination: window.pagination(total),
        kinds,
    }))
}

#[utoipa::path(
    get,
    path = "/client-issues/{id}/screenshot",
    tag = "System",
    operation_id = "getClientIssueScreenshot",
    summary = "The picture of the page a user attached to a report",
    description = "The image a user attached to a technical problem they reported, as they saw the page, served with the type read from its bytes (JPEG, PNG or WebP). Requires `system:view` permission.",
    params(("id" = i64, Path, description = "Issue id")),
    responses(
        (status = 200, description = "The image", content_type = "image/*"),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "No such issue, or it has no screenshot (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(user_id = auth_user.user_id))]
pub async fn get_client_issue_screenshot(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i64>,
) -> Result<axum::response::Response, AppError> {
    use axum::http::{HeaderValue, header};
    use axum::response::IntoResponse;
    auth_user.require_permission(perm::SYSTEM_VIEW)?;
    let Some((content_type, data)) =
        crate::services::client_issues::screenshot(&state.db, id).await?
    else {
        return Err(AppError::NotFound(format!(
            "client issue {id} has no screenshot"
        )));
    };
    let content_type = HeaderValue::from_str(&content_type)
        .map_err(|e| AppError::Internal(format!("client issue {id} screenshot type: {e}")))?;
    Ok((
        [
            (header::CONTENT_TYPE, content_type),
            // A user's screen: kept out of shared caches, and never read as
            // anything but the image it is.
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, no-store"),
            ),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
            (
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static("default-src 'none'; sandbox"),
            ),
        ],
        data,
    )
        .into_response())
}

#[utoipa::path(
    post,
    path = "/client-issues/{id}/resolve",
    tag = "System",
    operation_id = "resolveClientIssue",
    summary = "Mark a client issue resolved",
    description = "Marks an issue, typically a user's report, as handled; it leaves the open count. Requires `submission:rejudge` permission, as judging staff act on the contest-day view.",
    params(("id" = i64, Path, description = "Issue id")),
    responses(
        (status = 204, description = "Resolved"),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "No such issue (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user), fields(user_id = auth_user.user_id))]
pub async fn resolve_client_issue(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(id): AppPath<i64>,
) -> Result<axum::http::StatusCode, AppError> {
    auth_user.require_permission(perm::SUBMISSION_REJUDGE)?;
    if !crate::services::client_issues::resolve(&state.db, id, auth_user.user_id).await? {
        return Err(AppError::NotFound(format!("client issue {id} not found")));
    }
    state
        .live
        .site_changed(crate::services::live_events::topics::OPS_ISSUES);
    Ok(axum::http::StatusCode::NO_CONTENT)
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
    held: i64,
    dlq_unresolved: i64,
    dlq_newest_at: Option<chrono::DateTime<chrono::Utc>>,
    oldest_waiting_secs: Option<f64>,
}

/// The overview's counts in one statement: submissions in flight, queued
/// (and of those, parked: a plugin they need has no enabled provider,
/// `providers::runnable`; and held: an administrator holds their judging,
/// `services::judging_holds`), unresolved dead letters, and how long the
/// oldest submission waiting for its first verdict, neither held nor parked,
/// has waited.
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
                      typed AS (SELECT queued, {open} AS open, {held} AS held, n FROM waiting), \
                      first_waits AS (SELECT s.contest_type, s.language, s.problem_id, \
                                             MIN(j.queued_at) AS since \
                                      FROM submission_judgement j \
                                      JOIN submission s ON s.id = j.submission_id \
                                      WHERE j.{queued_predicate} AND j.version = 1 \
                                      GROUP BY 1, 2, 3) \
                 SELECT COALESCE(SUM(n) FILTER (WHERE NOT queued), 0)::bigint AS in_progress, \
                        COALESCE(SUM(n) FILTER (WHERE queued AND open AND NOT held), 0)::bigint \
                            AS queued, \
                        COALESCE(SUM(n) FILTER (WHERE queued AND NOT open), 0)::bigint AS parked, \
                        COALESCE(SUM(n) FILTER (WHERE queued AND open AND held), 0)::bigint \
                            AS held, \
                        (SELECT COUNT(*) FROM dead_letter_message WHERE NOT resolved)::bigint \
                            AS dlq_unresolved, \
                        (SELECT MAX(last_failed_at) FROM dead_letter_message \
                         WHERE NOT resolved) AS dlq_newest_at, \
                        (SELECT (CASE WHEN MIN(since) IS NOT NULL \
                                      THEN GREATEST(EXTRACT(EPOCH FROM NOW() - MIN(since)), 0) END)::float8 \
                         FROM first_waits \
                         WHERE {first_open} AND NOT {first_held}) AS oldest_waiting_secs \
                 FROM typed",
                queued = StatusPhase::Queued.sql_list(),
                in_flight = StatusPhase::InFlight.sql_list(),
                held = crate::services::judging_holds::held_judgement("waiting"),
                first_held = crate::services::judging_holds::held_judgement("first_waits"),
                first_open = crate::providers::runnable(
                    &crate::providers::NeedsOf {
                        contest_type: "first_waits.contest_type",
                        language: "first_waits.language",
                        problem_id: "first_waits.problem_id",
                        problems: "SELECT problem_id FROM first_waits",
                    },
                    &jit
                ),
                queued_predicate = crate::dispatcher::QUEUED_PREDICATE,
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
                    record_worker_sightings(&state).await;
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

/// Records the workers live now, of this version or another, as seen
/// (`services::worker_sightings`), so one that stops heartbeating shows as
/// offline. Nothing is recorded while the queue is unreachable: which workers
/// are live is unknown. Also prunes old client issues
/// (`services::client_issues::prune`).
async fn record_worker_sightings(state: &AppState) {
    if let Err(error) = crate::services::client_issues::prune(&state.db).await {
        warn!(%error, "Pruning client issues failed");
    }
    let Ok((workers, incompatible)) = try_read_workers(state).await else {
        return;
    };
    let mut seen: Vec<_> = workers
        .into_iter()
        .map(|w| crate::services::worker_sightings::Seen {
            worker_id: w.id,
            hostname: w.hostname,
            ip_addresses: w.ip_addresses,
        })
        .chain(
            incompatible
                .into_iter()
                .map(|w| crate::services::worker_sightings::Seen {
                    worker_id: w.id,
                    hostname: None,
                    ip_addresses: Vec::new(),
                }),
        )
        .collect();
    // One upsert in a stable order, so servers recording together never
    // deadlock on each other's rows.
    seen.sort_by(|a, b| a.worker_id.cmp(&b.worker_id));
    seen.dedup_by(|a, b| a.worker_id == b.worker_id);
    if let Err(error) = crate::services::worker_sightings::record(&state.db, &seen).await {
        warn!(%error, "Recording worker sightings failed");
    }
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
/// [`read_worker_payloads`]. `None` when the read fails: the fleet is then
/// unknown, which is not the same as empty.
pub(crate) async fn read_worker_payloads_and_server_count(
    client: &redis::Client,
    namespace: &str,
) -> Option<(Vec<(liveness::LiveNode, HeartbeatPayload)>, usize)> {
    let read = match client.get_multiplexed_async_connection().await {
        Ok(mut conn) => liveness::live_workers_and_server_count(&mut conn, namespace).await,
        Err(e) => Err(e),
    };
    match read {
        Ok((nodes, servers)) => Some((parse_worker_payloads(nodes).0, servers)),
        Err(e) => {
            warn!(error = %e, "Reading liveness keys failed");
            None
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

/// The fleet list's order: the machines that need walking to first, then
/// every working one by name, then id. Busy and idle share a place, since a
/// worker flips between them with every submission and a page that polls
/// would otherwise reshuffle its rows.
fn fleet_order(a: &FleetEntry, b: &FleetEntry) -> std::cmp::Ordering {
    let place = |state: FleetState| match state {
        FleetState::Busy | FleetState::Idle => FleetState::Busy,
        other => other,
    };
    let name = |e: &FleetEntry| e.hostname.clone().unwrap_or_else(|| e.id.clone());
    place(a.state)
        .cmp(&place(b.state))
        .then_with(|| name(a).cmp(&name(b)))
        .then_with(|| a.id.cmp(&b.id))
}

#[cfg(test)]
mod fleet_order_tests {
    use super::*;

    fn entry(id: &str, state: FleetState) -> FleetEntry {
        FleetEntry {
            id: id.into(),
            state,
            hostname: None,
            ip_addresses: vec![],
            seconds_since_last_seen: 0,
            live: None,
        }
    }

    #[test]
    fn a_worker_flipping_between_busy_and_idle_keeps_its_place() {
        let order = |states: [FleetState; 3]| {
            let mut entries: Vec<FleetEntry> = ["lab-a", "lab-b", "lab-c"]
                .into_iter()
                .zip(states)
                .map(|(id, state)| entry(id, state))
                .collect();
            entries.sort_by(fleet_order);
            entries.into_iter().map(|e| e.id).collect::<Vec<_>>()
        };
        let before = order([FleetState::Idle, FleetState::Busy, FleetState::Idle]);
        let after = order([FleetState::Busy, FleetState::Idle, FleetState::Busy]);
        assert_eq!(before, ["lab-a", "lab-b", "lab-c"]);
        assert_eq!(after, before);
    }

    #[test]
    fn machines_that_need_attention_come_first() {
        let mut entries = vec![
            entry("lab-a", FleetState::Idle),
            entry("lab-z", FleetState::Offline),
            entry("lab-m", FleetState::Refusing),
        ];
        entries.sort_by(fleet_order);
        let ids: Vec<_> = entries.into_iter().map(|e| e.id).collect();
        assert_eq!(ids, ["lab-z", "lab-m", "lab-a"]);
    }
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
