use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use anyhow::Context;
use common::retry::{RetryTracker, spawn_cleanup_task};
use common::worker::{Executor, READ_AHEAD, Task};
use futures::FutureExt;
use mq::{Delivery, EntryRef, GroupConsumer, Mq, Settled};
use tokio::sync::Mutex;
use tracing::{error, info, warn};

use common::cancel::RedisCancelChecker;
use common::liveness::NodeRole;
use common::node_identity::NodeClaim;

use crate::config::WorkerAppConfig;
use crate::consumer::{Settlement, WorkerConsumer, WorkerConsumerDeps};
use crate::fairness::{WorkerCapacity, effective_worker_capacity};
use crate::heartbeat::{HeartbeatConfig, HeartbeatHandle, InFlightCounter};
use crate::metrics::spawn_metrics_server;
use crate::models::operation::OperationTaskExecutor;
use crate::models::operation::executor::PlatformTools;
use crate::models::worker::Worker;
use crate::system_info::{SystemInfo, is_wsl};

/// How long a graceful shutdown waits for the last sandbox removals. One
/// `isolate --cleanup` takes milliseconds; the bound only caps a wedged one.
const SANDBOX_REMOVAL_BOUND: Duration = Duration::from_secs(10);

/// How long a graceful shutdown waits for the tasks still running.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(30);

pub struct WorkerRuntime {
    config: WorkerAppConfig,
    mq: Mq,
    consumer: WorkerConsumer,
    in_flight: InFlightCounter,
    heartbeat: HeartbeatHandle,
    capacity: WorkerCapacity,
    _cleanup_handle: tokio::task::JoinHandle<()>,
    _warm_handle: tokio::task::JoinHandle<()>,
    /// The operation executor, for removing its last sandboxes at shutdown.
    operation: Arc<OperationTaskExecutor>,
    tools: PlatformTools,
}

impl WorkerRuntime {
    pub async fn build(config: WorkerAppConfig) -> anyhow::Result<Self> {
        info!("Worker starting: {}", config.worker.id);

        crate::sandbox_preflight::validate_sandbox_config(
            &config.worker.sandbox_backend,
            config.worker.enable_cgroups,
            config.worker.allow_insecure_no_cgroups,
        )
        .map_err(|e| anyhow::anyhow!("sandbox startup refused: {e}"))?;

        let box_ids = OperationTaskExecutor::box_ids_from_config(&config)?;

        if crate::sandbox_preflight::uses_isolate(&config.worker.sandbox_backend)
            && config.worker.enable_cgroups
        {
            let controllers = std::fs::read_to_string("/sys/fs/cgroup/cgroup.controllers")
                .map_err(|e| {
                    anyhow::anyhow!(
                        "sandbox startup refused: cgroup v2 controllers are not visible: {e}"
                    )
                })?;
            crate::sandbox_preflight::controllers_present(&controllers)
                .map_err(|e| anyhow::anyhow!("sandbox startup refused: {e}"))?;

            // Live self-test: run a real over-limit allocation inside isolate and
            // confirm the `cg-oom-killed` signal reaches us. If it does not, the
            // batch evaluator would silently misclassify MemoryLimitExceeded as
            // RuntimeError (it derives MLE solely from `cg_oom_killed`), so we
            // refuse to consume jobs rather than mis-judge every over-limit run.
            // The probe needs nothing from the built `Worker` but a box id from
            // the host's allocator, so it runs here (fail fast, before executors
            // are constructed) against a dedicated manager built from config with
            // cgroups ENABLED: `cg-oom-killed` is only emitted under `--cg`.
            let probe_mgr = crate::models::operation::sandbox::isolate::IsolateSandboxManager::new(
                config.worker.isolate_bin.clone(),
                config.worker.enable_cgroups,
            );
            let outcome = crate::sandbox_preflight::probe_isolate_oom(&probe_mgr, &box_ids).await;
            crate::sandbox_preflight::gate_on_probe(outcome)
                .map_err(|e| anyhow::anyhow!("sandbox startup refused: {e}"))?;
        }

        let system_info = SystemInfo::detect();
        let capacity = effective_worker_capacity(
            config.worker.max_concurrency,
            config.worker.fairness_unsafe_allow,
            &system_info.os,
            is_wsl(),
        );
        if capacity.was_clamped {
            warn!(
                configured_max_concurrency = config.worker.max_concurrency,
                effective_max_concurrency = capacity.max_concurrency,
                os = %system_info.os,
                "Clamping worker max_concurrency to 1; set worker.fairness_unsafe_allow=true to override on this platform"
            );
        } else if capacity.max_concurrency > 1 {
            info!(
                configured_max_concurrency = config.worker.max_concurrency,
                effective_max_concurrency = capacity.max_concurrency,
                fairness_mode = capacity.fairness_mode.as_str(),
                "Worker max_concurrency > 1 enabled"
            );
        }

        let (metrics, prometheus_registry) =
            common::observability::init_metrics(&config.observability.otlp.service_name);
        // Reflect the real permit ceiling: run_consume_loop admits work through a
        // single Semaphore::new(max_concurrency.max(1)), so the gauge reports exactly
        // that many permits and saturation dashboards stay accurate.
        metrics.worker_permits_max.add(
            capacity.max_concurrency.max(1) as i64,
            &[opentelemetry::KeyValue::new(
                "worker_id",
                config.worker.id.clone(),
            )],
        );

        spawn_metrics_server(prometheus_registry, config.worker.metrics_addr.clone());

        let mq = Mq::connect(&config.mq.url, &config.mq.operation_queue_name)
            .await
            .context("Failed to initialize MQ")?;

        info!(
            operation_queue_name = %config.mq.operation_queue_name,
            max_retries = config.mq.dlq.max_retries,
            "MQ connected"
        );
        mq.task_consumer(&config.worker.id)
            .ensure_groups()
            .await
            .context("Creating this worker's consumer groups")?;

        // Claim the worker ID before acting under it: a second live process with
        // the same ID would share this worker's private stream, pending entries
        // and heartbeat, so it refuses to start instead.
        info!(
            hostname = ?system_info.hostname,
            ip_addresses = ?system_info.ip_addresses,
            os = %system_info.os,
            arch = %system_info.arch,
            cpu_count = system_info.cpu_count,
            pid = system_info.pid,
            "Detected system info for heartbeat"
        );
        // The worker stamps wall time that servers compare with theirs
        // (heartbeats, retry history, warm progress), so it keeps the same
        // database clock they do, read through Redis as the servers relay it:
        // a worker reaches no database. It waits for a server to relay it.
        let clock = {
            let client = redis::Client::open(config.mq.url.as_str()).context("Invalid MQ URL")?;
            let key = common::clock::relay_key(&config.mq.operation_queue_name);
            common::boot::wait_for("the platform clock relayed through Redis", &key, || {
                let (client, key) = (client.clone(), key.clone());
                async move {
                    common::clock::PlatformClock::relayed(client, key)
                        .await
                        .map_err(common::boot::Unreachable::Transient)
                }
            })
            .await
            .context("Failed to read the platform clock")?
        };
        let in_flight = InFlightCounter::new();
        let started_at = clock.now();
        let tools = PlatformTools::from_config(&config);
        let heartbeat_config = HeartbeatConfig {
            worker_id: config.worker.id.clone(),
            sandbox_backend: config.worker.sandbox_backend.clone(),
            max_concurrency: Some(capacity.max_concurrency as u32),
            fairness_mode: capacity.fairness_mode.as_str().into(),
            system_info,
            tools: tools.clone(),
            clock: clock.clone(),
            database_connections: config.database_pool_size(),
        };
        let claim = NodeClaim::claim_at_boot(
            redis::Client::open(config.mq.url.as_str()).context("Invalid MQ URL")?,
            &config.mq.operation_queue_name,
            NodeRole::Worker,
            &config.worker.id,
            heartbeat_config.payload(started_at, &in_flight),
        )
        .await?;
        // Renew from now on: executor setup below can outlast the claim's TTL.
        let heartbeat =
            crate::heartbeat::spawn(claim, heartbeat_config, started_at, in_flight.clone());

        let cancel_checker = Some(Arc::new(RedisCancelChecker::new(
            redis::Client::open(config.mq.url.as_str()).context("Invalid MQ URL")?,
        )));

        let operation = OperationTaskExecutor::from_app_config(&config, metrics.clone(), box_ids)
            .await
            .context("Failed to initialize the operation executor")?;

        // Pre-warm subscriber: listens for contest cache-warm jobs and fills the
        // local file cache ahead of the opening burst. Independent of judging,
        // but warms through the executor's own cacher.
        let warm_handle = crate::warm::spawn(&config, operation.file_cacher(), clock.clone());
        // This worker's recent log, read by the ops page through a server.
        common::node_logs::spawn_listener(
            redis::Client::open(config.mq.url.as_str()).context("Invalid MQ URL")?,
            common::liveness::NodeRole::Worker,
            config.worker.id.clone(),
        );

        let operation = Arc::new(operation);
        let executor: Arc<dyn Executor> = operation.clone();
        let worker = Arc::new(Worker::new([("operation".to_string(), executor)]));

        let dlq_config = config.mq.dlq.clone();
        let retry_tracker = Arc::new(Mutex::new(RetryTracker::new(dlq_config.max_retries)));

        let cleanup_handle = spawn_cleanup_task(
            retry_tracker.clone(),
            Duration::from_secs(dlq_config.retry_cleanup_interval_secs),
            Duration::from_secs(dlq_config.retry_max_age_secs),
        );

        let consumer = WorkerConsumer::new(WorkerConsumerDeps {
            worker,
            mq: mq.clone(),
            dlq_config,
            retry_tracker,
            cancel_checker,
            metrics,
            worker_id: config.worker.id.clone(),
            clock,
        });

        Ok(Self {
            config,
            mq,
            consumer,
            in_flight,
            heartbeat,
            capacity,
            _cleanup_handle: cleanup_handle,
            _warm_handle: warm_handle,
            operation,
            tools,
        })
    }

    pub async fn run(mut self) -> anyhow::Result<()> {
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_for_signal = shutdown.clone();
        tokio::spawn(async move {
            common::shutdown::signal().await;
            info!("Shutdown signal received; refusing new tasks and beginning drain");
            shutdown_for_signal.store(true, Ordering::SeqCst);
        });

        let tasks = self.mq.task_consumer(&self.config.worker.id);
        info!(streams = ?tasks.streams(), "Consuming operation tasks");
        let consumer = self.consumer.clone();
        run_consume_loop(
            self.mq.clone(),
            tasks,
            self.capacity.max_concurrency,
            self.tools.clone(),
            self.in_flight.clone(),
            shutdown.clone(),
            DRAIN_TIMEOUT,
            consumer,
        )
        .await;

        // Removals run after each result is published; let the last ones
        // finish so the worker leaves no boxes behind.
        self.operation
            .finish_sandbox_removals(SANDBOX_REMOVAL_BOUND)
            .await;
        self.heartbeat.shutdown().await;
        info!("Worker stopped");
        Ok(())
    }
}

/// The entries this worker holds, read but not yet settled. They are
/// refreshed every [`mq::REFRESH_INTERVAL`] so no other worker reclaims them.
/// An entry is [`Phase::Running`] (buffered or running) until the worker
/// sends its settle, then [`Phase::Settling`] until the settle returns.
#[derive(Clone, Default)]
struct Held(Arc<StdMutex<HashMap<EntryRef, Phase>>>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Running,
    Settling,
}

impl Held {
    fn insert(&self, entry: &EntryRef) {
        self.0.lock().unwrap().insert(entry.clone(), Phase::Running);
    }

    fn remove(&self, entry: &EntryRef) {
        self.0.lock().unwrap().remove(entry);
    }

    /// Whether `entry` is held and not being settled: still this worker's.
    fn is_running(&self, entry: &EntryRef) -> bool {
        self.0.lock().unwrap().get(entry) == Some(&Phase::Running)
    }

    /// The worker is about to settle `entry`: from here on the entry may
    /// leave the group by the worker's own hand.
    fn settling(&self, entry: &EntryRef) {
        if let Some(phase) = self.0.lock().unwrap().get_mut(entry) {
            *phase = Phase::Settling;
        }
    }

    fn snapshot(&self) -> Vec<EntryRef> {
        self.0.lock().unwrap().keys().cloned().collect()
    }

    /// Of `gone`, the entries a refresh found this worker no longer owns, the
    /// ones another consumer took: still running here. One the worker was
    /// settling, or has settled, left by its own settle. Those taken are no
    /// longer held.
    fn taken_over(&self, gone: Vec<EntryRef>) -> Vec<EntryRef> {
        let mut held = self.0.lock().unwrap();
        gone.into_iter()
            .filter(|entry| match held.get(entry) {
                Some(Phase::Running) => held.remove(entry).is_some(),
                Some(Phase::Settling) | None => false,
            })
            .collect()
    }

    /// Stop holding `entry` when the guard drops, however its task ends.
    fn release_on_drop(&self, entry: EntryRef) -> HeldGuard {
        HeldGuard {
            held: self.clone(),
            entry,
        }
    }
}

struct HeldGuard {
    held: Held,
    entry: EntryRef,
}

impl Drop for HeldGuard {
    fn drop(&mut self) {
        self.held.remove(&self.entry);
    }
}

/// How long a worker whose every slot is busy blocks in one read ahead.
/// Redis hands a new task to the reader blocked longest, so a busy worker
/// that re-blocks this briefly queues behind idle workers, which block for
/// [`mq::BLOCK`]: only a worker that went idle within this window can lose
/// a task to it. Blocking at all keeps the read ahead overlapping the
/// running task across a WAN round trip, which polling would not.
const READ_AHEAD_BLOCK: Duration = Duration::from_millis(200);

/// What the consume loop does with the tasks it reads.
pub trait TaskHandler: Clone + Send + Sync + 'static {
    /// A task was read and waits for a slot: start, without waiting for it,
    /// whatever it will need, so none of it is fetched once it runs.
    fn prepare(&self, _delivery: &Delivery<Task>) {}

    /// Run a task in `slot` and say how to settle it.
    fn run(
        &self,
        delivery: Delivery<Task>,
        slot: Slot,
    ) -> impl std::future::Future<Output = Settlement> + Send + 'static;
}

/// A closure runs each task and prepares nothing.
impl<F, Fut> TaskHandler for F
where
    F: Fn(Delivery<Task>, Slot) -> Fut + Clone + Send + Sync + 'static,
    Fut: std::future::Future<Output = Settlement> + Send + 'static,
{
    fn run(
        &self,
        delivery: Delivery<Task>,
        slot: Slot,
    ) -> impl std::future::Future<Output = Settlement> + Send + 'static {
        self(delivery, slot)
    }
}

/// One of the worker's `max_concurrency` places for a task's exclusive work,
/// its sandbox run. A handler releases it once that work ends, so the worker
/// reads its next task while this one's result is published and settled:
/// across a WAN those round trips overlap the next task instead of preceding
/// it. Dropped, it is released too.
pub struct Slot {
    _permit: Option<tokio::sync::OwnedSemaphorePermit>,
}

impl Slot {
    /// A slot outside any consume loop, bounding nothing.
    pub fn standalone() -> Self {
        Self { _permit: None }
    }

    /// The exclusive work is done: the worker may take its next task.
    pub fn release(self) {}
}

/// The worker's consume loop, extracted from [`WorkerRuntime::run`] so it can
/// be driven directly in tests and by the server's end-to-end harness.
///
/// While `tools` lacks a platform tool it reads nothing, not even its own
/// pinned tasks: a worker that cannot judge leaves the work queued for one
/// that can. It looks again every [`mq::REFRESH_INTERVAL`] and takes work
/// once the tools are in place.
///
/// It starts by taking back the entries it held before a restart, and does
/// so again after a failed read, whose reply may have delivered entries that
/// never arrived. It reads from the worker's private and shared streams: with
/// a free slot, one blocking read for as many tasks as it has free slots plus
/// [`READ_AHEAD`]; with every slot busy, one task ahead in reads that block
/// only briefly (`READ_AHEAD_BLOCK`) each, so idle workers' longer blocked
/// reads are served first. A task counts as an attempt once it starts
/// ([`GroupConsumer::mark_started`]), not when it is read. Every
/// [`mq::REFRESH_INTERVAL`] it reclaims tasks other workers abandoned and
/// drains the private streams of workers that take no work (dead, or lacking
/// a platform tool), so a task pinned to such a worker runs elsewhere.
/// Entries it reads beyond its free slots wait in a local buffer, until a
/// slot frees or another worker takes them over. A task is run by `handle`,
/// which says how to settle it. Every held entry, running or buffered, is
/// refreshed until it is settled.
///
/// Once `shutdown` is set it reads nothing more, gives buffered tasks back to
/// their stream, and waits up to `drain_timeout` for running ones.
#[allow(clippy::too_many_arguments)]
pub async fn run_consume_loop(
    mq: Mq,
    tasks: GroupConsumer<Task>,
    max_concurrency: usize,
    tools: PlatformTools,
    in_flight: InFlightCounter,
    shutdown: Arc<AtomicBool>,
    drain_timeout: Duration,
    handler: impl TaskHandler,
) {
    if let Err(e) = tasks.ensure_groups().await {
        warn!(error = %e, "Creating the consumer groups failed; the first read retries it");
    }
    let permits = Arc::new(tokio::sync::Semaphore::new(max_concurrency.max(1)));
    let held = Held::default();
    let refresher = tokio::spawn(refresh_held(tasks.clone(), held.clone()));
    let mut reader = tasks.reader();
    let mut buffer: VecDeque<Delivery<Task>> = VecDeque::new();
    let mut next_reclaim = Instant::now();
    let mut adopt = true;
    let mut refusing = false;

    // A free slot taken but not yet given a task.
    let mut slot: Option<tokio::sync::OwnedSemaphorePermit> = None;
    while !shutdown.load(Ordering::Relaxed) {
        if slot.is_none() {
            slot = Arc::clone(&permits).try_acquire_owned().ok();
        }
        let free = permits.available_permits() + usize::from(slot.is_some());
        // Keep READ_AHEAD tasks waiting beyond the free slots, so a slot that
        // frees finds its next task here: the read, and what `prepare`
        // starts, overlap the task running now instead of preceding the next.
        let want = free + READ_AHEAD;
        // A free slot with a task in hand runs it first: reading now would
        // put a round trip before it.
        let run_first = slot.is_some() && !buffer.is_empty();
        if buffer.len() < want && !run_first {
            let missing = tools.missing();
            if !missing.is_empty() {
                if !refusing {
                    error!(
                        missing_platform_tools = ?missing,
                        "This worker lacks platform tools and takes no judging work until \
                         BROCCOLI__WORKER__TOOLS__DIR names a directory holding them"
                    );
                    refusing = true;
                }
                if buffer.is_empty() {
                    slot = None;
                    tokio::select! {
                        _ = tokio::time::sleep(mq::REFRESH_INTERVAL) => {}
                        _ = wait_for_shutdown(&shutdown) => break,
                    }
                    continue;
                }
            } else {
                if std::mem::take(&mut refusing) {
                    info!("The platform tools are in place; taking judging work");
                }
                let room = want - buffer.len();
                let fetched = if adopt {
                    // Entries this worker owns but does not track: held before
                    // a restart, or read by a request whose reply was lost.
                    adopt = false;
                    tasks.adopt_own(room, &held.snapshot()).await
                } else if Instant::now() >= next_reclaim {
                    next_reclaim = Instant::now() + mq::REFRESH_INTERVAL;
                    if let Err(e) = mq.drain_unread_private_streams().await {
                        warn!(error = %e, "Draining the private streams nobody reads failed");
                    }
                    tasks.reclaim(room, &held.snapshot()).await
                } else if slot.is_none() {
                    // Every slot is busy: read ahead in brief blocks, behind
                    // idle workers' longer ones.
                    reader.read_for(room, READ_AHEAD_BLOCK).await
                } else {
                    reader.read(room).await
                };
                match fetched {
                    Ok(mut batch) => {
                        // A read across several streams counts per stream, so
                        // it can bring more than `room`: give the rest back.
                        let extra = batch.split_off(room.min(batch.len()));
                        for delivery in extra {
                            if let Err(e) = tasks.requeue(&delivery).await {
                                warn!(entry = %delivery.entry.id, error = %e, "Giving back a task read beyond room failed; it is redelivered once idle");
                            }
                        }
                        for delivery in batch {
                            held.insert(&delivery.entry);
                            handler.prepare(&delivery);
                            buffer.push_back(delivery);
                        }
                    }
                    Err(e) => {
                        warn!(error = %e, "Operation consume error; backing off");
                        adopt = true;
                        if buffer.is_empty() {
                            slot = None;
                            tokio::select! {
                                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                                _ = wait_for_shutdown(&shutdown) => break,
                            }
                            continue;
                        }
                    }
                }
            }
        }
        let permit = match slot.take() {
            Some(permit) => permit,
            // Every slot is busy and no task is read ahead yet: read again
            // at once (each read blocks briefly).
            None if buffer.is_empty() => continue,
            // Every slot is busy and the next task is in hand: run it the
            // moment a slot frees.
            None => tokio::select! {
                biased;
                _ = wait_for_shutdown(&shutdown) => break,
                permit = Arc::clone(&permits).acquire_owned() => match permit {
                    Ok(p) => p,
                    Err(_) => break,
                },
            },
        };
        // A task another worker took over while it waited here is no longer
        // this worker's to run.
        buffer.retain(|delivery| held.is_running(&delivery.entry));
        let Some(delivery) = buffer.pop_front() else {
            slot = Some(permit);
            continue;
        };

        let tasks = tasks.clone();
        let held = held.clone();
        let handler = handler.clone();
        // Taken synchronously, before the spawn, so a shutdown right after
        // this never sees the counter at 0 with this task about to start.
        let in_flight_guard = in_flight.guard();
        tokio::spawn(async move {
            let _in_flight = in_flight_guard;
            let entry = delivery.entry.clone();
            let _held = held.release_on_drop(entry.clone());
            // The task starts: a worker that claims it after this one is
            // lost counts a delivery. Sent beside the run, not before it.
            tokio::spawn({
                let (tasks, entry) = (tasks.clone(), entry.clone());
                async move {
                    if let Err(e) = tasks.mark_started(&entry).await {
                        warn!(entry = %entry.id, error = %e, "Marking a task started failed");
                    }
                }
            });
            // A panicking handler abandons the task: it is redelivered once
            // idle, and dead-lettered once it has failed MAX_DELIVERIES times.
            let settlement = std::panic::AssertUnwindSafe(handler.run(
                delivery,
                Slot {
                    _permit: Some(permit),
                },
            ))
            .catch_unwind()
            .await
            .unwrap_or_else(|_| {
                error!(entry = %entry.id, "Task handler panicked; abandoning the task");
                Settlement::Abandon
            });
            held.settling(&entry);
            settle(&tasks, &entry, settlement).await;
        });
    }
    drop(slot);

    info!("Shutdown signaled; no longer consuming. Draining in-flight tasks");
    for delivery in buffer.drain(..) {
        held.settling(&delivery.entry);
        match tasks.requeue(&delivery).await {
            Ok(Settled::Done | Settled::HandedOver) => {}
            Err(e) => {
                warn!(entry = %delivery.entry.id, error = %e, "Giving a task back failed; it is redelivered once idle")
            }
        }
        held.remove(&delivery.entry);
    }
    drain_in_flight(&in_flight, drain_timeout).await;
    refresher.abort();
}

/// Settle a finished task. A settle that fails (Redis unreachable) is retried
/// with backoff while the entry stays held, and so refreshed: letting it go
/// would have another worker run a task that already finished.
async fn settle(tasks: &GroupConsumer<Task>, entry: &EntryRef, settlement: Settlement) {
    let mut attempt: u8 = 0;
    loop {
        let settled = match &settlement {
            Settlement::Ack => tasks.ack(entry).await,
            Settlement::DeadLetter(envelope) => tasks.dead_letter(entry, envelope).await,
            Settlement::Abandon => {
                warn!(entry = %entry.id, "Task abandoned; it is redelivered once idle");
                return;
            }
        };
        match settled {
            Ok(Settled::Done) => return,
            Ok(Settled::HandedOver) => {
                warn!(
                    entry = %entry.id,
                    "Another worker took this task over while it ran; leaving it to that worker"
                );
                return;
            }
            Err(e) => {
                attempt = attempt.saturating_add(1);
                let delay = common::retry::calculate_backoff(attempt, 250, 5_000);
                warn!(entry = %entry.id, attempt, error = %e, "Settling a task failed; retrying");
                tokio::time::sleep(delay).await;
            }
        }
    }
}

/// Refresh every held entry each [`mq::REFRESH_INTERVAL`] until aborted.
async fn refresh_held(tasks: GroupConsumer<Task>, held: Held) {
    let mut ticker = tokio::time::interval(mq::REFRESH_INTERVAL);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticker.tick().await;
        if let Err(e) = refresh_once(&tasks, &held).await {
            warn!(error = %e, "Refreshing held tasks failed");
        }
    }
}

/// Refresh every held entry once and report the ones another worker took,
/// returning the entries the refresh found gone and, of those, the taken.
async fn refresh_once(
    tasks: &GroupConsumer<Task>,
    held: &Held,
) -> Result<(Vec<EntryRef>, Vec<EntryRef>), mq::MqError> {
    let entries = held.snapshot();
    if entries.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let gone = tasks.refresh(&entries).await?;
    let taken = held.taken_over(gone.clone());
    for entry in &taken {
        warn!(entry = %entry.id, "Another worker took over a task this worker still holds");
    }
    Ok((gone, taken))
}

async fn wait_for_shutdown(flag: &Arc<AtomicBool>) {
    while !flag.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn drain_in_flight(in_flight: &InFlightCounter, timeout: Duration) {
    if in_flight.current() == 0 {
        info!("No in-flight tasks; shutting down immediately");
        return;
    }
    info!(
        in_flight = in_flight.current(),
        timeout_secs = timeout.as_secs(),
        "Waiting for in-flight tasks to drain"
    );
    let drain = async {
        while in_flight.current() > 0 {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    };
    match tokio::time::timeout(timeout, drain).await {
        Ok(()) => info!("All in-flight tasks drained cleanly"),
        Err(_) => warn!(
            remaining = in_flight.current(),
            "Drain timeout exceeded; exiting with in-flight tasks still active"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// The released worker container is given time to drain, remove its
    /// last sandboxes and stop its heartbeat before Docker kills it.
    #[test]
    fn the_worker_container_waits_out_the_drain_before_it_is_killed() {
        let template = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../release/docker-compose.worker.yaml.template"
        ))
        .unwrap();
        let grace = template
            .lines()
            .find_map(|l| l.trim().strip_prefix("stop_grace_period:"))
            .expect("the worker service sets stop_grace_period");
        let grace = grace
            .trim()
            .strip_suffix('s')
            .and_then(|s| s.parse::<u64>().ok())
            .map(Duration::from_secs)
            .expect("stop_grace_period is a whole number of seconds");
        let margin = Duration::from_secs(10);
        assert!(
            grace >= DRAIN_TIMEOUT + SANDBOX_REMOVAL_BOUND + margin,
            "stop_grace_period {grace:?} cuts the drain short"
        );
    }
    use testcontainers::runners::AsyncRunner;
    use testcontainers_modules::redis::Redis;

    fn task(id: &str) -> Task {
        Task {
            id: id.to_string(),
            task_type: "operation".to_string(),
            executor_name: "operation".to_string(),
            payload: serde_json::json!({}),
            reply_to: "server-1".to_string(),
            operation_batch_id: None,
            trace_context: None,
            judgement: None,
        }
    }

    /// Platform tools that are all in place.
    fn equipped() -> PlatformTools {
        static DIR: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
        let dir = DIR.get_or_init(|| {
            let dir = tempfile::tempdir().unwrap();
            for tool in broccoli_types::types::PLATFORM_TOOLS {
                std::fs::write(dir.path().join(tool), "").unwrap();
            }
            dir
        });
        PlatformTools::new(Some(dir.path().into()))
    }

    async fn redis_mq() -> (Mq, testcontainers::ContainerAsync<Redis>) {
        let container = common::test_util::redis_image()
            .start()
            .await
            .expect("start redis");
        let port = container
            .get_host_port_ipv4(6379)
            .await
            .expect("redis port");
        let mq = Mq::connect(&format!("redis://127.0.0.1:{port}"), "ops")
            .await
            .expect("connect mq");
        (mq, container)
    }

    /// With shutdown already signaled the loop takes nothing, so queued tasks
    /// stay unread for other workers.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn shutdown_before_start_leaves_queued_tasks_unread() {
        let (mq, _container) = redis_mq().await;
        for i in 0..3 {
            mq.publish_task(&task(&format!("t{i}")), None)
                .await
                .expect("publish");
        }

        run_consume_loop(
            mq.clone(),
            mq.task_consumer("w"),
            4,
            equipped(),
            InFlightCounter::new(),
            Arc::new(AtomicBool::new(true)),
            Duration::from_secs(1),
            |_d, _slot| async { Settlement::Ack },
        )
        .await;

        let depths = mq.depths(&[mq.topology().shared()]).await.unwrap();
        assert_eq!(
            (depths[0].unread, depths[0].pending),
            (3, 0),
            "a worker shutting down must leave every queued task unread"
        );
    }

    /// The loop runs every queued task and acknowledges it, then stops
    /// cleanly on shutdown.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn consumes_and_acks_queued_tasks_then_stops_on_shutdown() {
        let (mq, _container) = redis_mq().await;
        for i in 0..5 {
            mq.publish_task(&task(&format!("t{i}")), None)
                .await
                .expect("publish");
        }

        let processed = Arc::new(AtomicUsize::new(0));
        let all_done = Arc::new(tokio::sync::Notify::new());
        let shutdown = Arc::new(AtomicBool::new(false));
        let join = tokio::spawn({
            let processed = Arc::clone(&processed);
            let all_done = Arc::clone(&all_done);
            let shutdown = Arc::clone(&shutdown);
            let mq = mq.clone();
            async move {
                run_consume_loop(
                    mq.clone(),
                    mq.task_consumer("w"),
                    2,
                    equipped(),
                    InFlightCounter::new(),
                    shutdown,
                    Duration::from_secs(5),
                    move |_d, _slot| {
                        let processed = Arc::clone(&processed);
                        let all_done = Arc::clone(&all_done);
                        async move {
                            if processed.fetch_add(1, Ordering::SeqCst) + 1 == 5 {
                                all_done.notify_one();
                            }
                            Settlement::Ack
                        }
                    },
                )
                .await;
            }
        });

        all_done.notified().await;
        assert_eq!(processed.load(Ordering::SeqCst), 5);

        shutdown.store(true, Ordering::Relaxed);
        join.await.expect("consume loop joins after shutdown");

        let depths = mq.depths(&[mq.topology().shared()]).await.unwrap();
        assert_eq!(
            (depths[0].unread, depths[0].pending),
            (0, 0),
            "acknowledged tasks are gone"
        );
    }

    /// Over a slow link the refresh's snapshot and the worker's own settle
    /// overlap: the settle lands first and the refresh finds the entry gone.
    /// That is the worker's settle, not a takeover; an entry another worker
    /// reclaimed while this one still runs it is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_refresh_reports_a_takeover_only_for_an_entry_still_running_here() {
        let (_container, url) = common::test_util::redis().await;
        let port: u16 = url.rsplit(':').next().unwrap().parse().unwrap();
        let link = common::test_util::link::Link::start(([127, 0, 0, 1], port).into()).await;
        link.set_one_way_delay(Duration::from_millis(40));
        let mq = Mq::connect(&link.url_for(&url, port), "ops").await.unwrap();
        let tasks = mq.task_consumer("w");
        tasks.ensure_groups().await.unwrap();
        for id in ["settled", "taken"] {
            mq.publish_task(&task(id), None).await.unwrap();
        }
        let held = Held::default();
        let read = tasks.reader().read(2).await.unwrap();
        let entry = |id: &str| {
            read.iter()
                .find(|d| d.payload.as_ref().unwrap().id == id)
                .unwrap()
                .entry
                .clone()
        };
        let (settled, taken) = (entry("settled"), entry("taken"));
        held.insert(&settled);
        held.insert(&taken);

        // Another worker reclaims "taken" after it idled past the threshold.
        let direct = Mq::connect(&url, "ops").await.unwrap();
        let mut admin = redis::Client::open(url.as_str())
            .unwrap()
            .get_multiplexed_async_connection()
            .await
            .unwrap();
        common::test_util::age_entry(
            &mut admin,
            &taken.stream,
            mq::WORKERS_GROUP,
            "w",
            &taken.id,
            mq::CLAIM_IDLE + Duration::from_secs(1),
        )
        .await;
        let reclaimed = direct.task_consumer("w2").reclaim(1, &[]).await.unwrap();
        assert_eq!(reclaimed.len(), 1);

        // Both scripts loaded first, so neither call below waits on a
        // reload that lets the other overtake it.
        assert!(
            tasks
                .refresh(std::slice::from_ref(&settled))
                .await
                .unwrap()
                .is_empty()
        );
        let absent = EntryRef {
            stream: settled.stream.clone(),
            id: "0-1".into(),
        };
        assert_eq!(tasks.ack(&absent).await.unwrap(), Settled::HandedOver);

        // The worker settles "settled" and refreshes on the same connection:
        // the settle reaches Redis first.
        held.settling(&settled);
        let (acked, refreshed) = tokio::join!(tasks.ack(&settled), refresh_once(&tasks, &held));
        assert_eq!(acked.unwrap(), Settled::Done);
        let (mut gone, taken_over) = refreshed.unwrap();
        gone.sort_by(|a, b| a.id.cmp(&b.id));
        let mut both = vec![settled.clone(), taken.clone()];
        both.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(gone, both, "the refresh ran after the settle landed");
        assert_eq!(taken_over, vec![taken.clone()], "only the reclaimed entry");
        assert_eq!(
            held.snapshot(),
            vec![settled],
            "a taken entry is no longer held"
        );
    }

    /// A handler that records what it prepares and runs, and runs each task
    /// only once the test opens its gate.
    #[derive(Clone)]
    struct Gated {
        prepared: Arc<StdMutex<Vec<String>>>,
        ran: Arc<StdMutex<Vec<String>>>,
        changed: Arc<tokio::sync::Notify>,
        gate: tokio::sync::watch::Receiver<bool>,
    }

    impl TaskHandler for Gated {
        fn prepare(&self, delivery: &Delivery<Task>) {
            let id = delivery.payload.as_ref().unwrap().id.clone();
            self.prepared.lock().unwrap().push(id);
            self.changed.notify_one();
        }

        fn run(
            &self,
            delivery: Delivery<Task>,
            slot: Slot,
        ) -> impl std::future::Future<Output = Settlement> + Send + 'static {
            let id = delivery.payload.as_ref().unwrap().id.clone();
            self.ran.lock().unwrap().push(id);
            self.changed.notify_one();
            let mut gate = self.gate.clone();
            async move {
                let _ = gate.wait_for(|open| *open).await;
                slot.release();
                Settlement::Ack
            }
        }
    }

    /// While its one slot runs a task, a worker reads exactly one more and
    /// prepares it, so the next task is in hand when the slot frees; the
    /// rest stay unread for other workers.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_busy_worker_reads_and_prepares_one_task_ahead() {
        let (mq, _container) = redis_mq().await;
        for id in ["first", "second", "third"] {
            mq.publish_task(&task(id), None).await.unwrap();
        }
        let (gate_tx, gate) = tokio::sync::watch::channel(false);
        let handler = Gated {
            prepared: Arc::default(),
            ran: Arc::default(),
            changed: Arc::default(),
            gate,
        };
        let shutdown = Arc::new(AtomicBool::new(false));
        let join = tokio::spawn({
            let (shutdown, mq, handler) = (shutdown.clone(), mq.clone(), handler.clone());
            async move {
                run_consume_loop(
                    mq.clone(),
                    mq.task_consumer("w"),
                    1,
                    equipped(),
                    InFlightCounter::new(),
                    shutdown,
                    Duration::from_secs(5),
                    handler,
                )
                .await;
            }
        });
        while handler.prepared.lock().unwrap().len() < 2 {
            handler.changed.notified().await;
        }
        assert_eq!(*handler.prepared.lock().unwrap(), ["first", "second"]);
        let depths = mq.depths(&[mq.topology().shared()]).await.unwrap();
        assert_eq!(
            (depths[0].unread, depths[0].pending),
            (1, 2),
            "one running, one read ahead, one left for other workers"
        );

        gate_tx.send_replace(true);
        while handler.prepared.lock().unwrap().len() < 3 {
            handler.changed.notified().await;
        }
        shutdown.store(true, Ordering::Relaxed);
        join.await.unwrap();
    }

    /// With one slot, a handler that releases it once its exclusive work ends
    /// has the worker run the next task while the first still settles: its
    /// result's publish never delays the next task.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_released_slot_lets_the_next_task_run_while_the_first_settles() {
        let (mq, _container) = redis_mq().await;
        for id in ["first", "second"] {
            mq.publish_task(&task(id), None).await.unwrap();
        }
        let (gate_tx, gate_rx) = tokio::sync::watch::channel(false);
        let second_ran = Arc::new(tokio::sync::Notify::new());
        let shutdown = Arc::new(AtomicBool::new(false));
        let join = tokio::spawn({
            let (shutdown, mq, second_ran) = (shutdown.clone(), mq.clone(), second_ran.clone());
            async move {
                run_consume_loop(
                    mq.clone(),
                    mq.task_consumer("w"),
                    1,
                    equipped(),
                    InFlightCounter::new(),
                    shutdown,
                    Duration::from_secs(5),
                    move |d: Delivery<Task>, slot: Slot| {
                        let (mut gate, second_ran) = (gate_rx.clone(), second_ran.clone());
                        async move {
                            if d.payload.unwrap().id == "first" {
                                slot.release();
                                // Publishing its result, for as long as the
                                // test holds the gate.
                                let _ = gate.wait_for(|open| *open).await;
                            } else {
                                second_ran.notify_one();
                            }
                            Settlement::Ack
                        }
                    },
                )
                .await;
            }
        });
        tokio::time::timeout(Duration::from_secs(30), second_ran.notified())
            .await
            .expect("the second task runs while the first settles");
        gate_tx.send_replace(true);
        shutdown.store(true, Ordering::Relaxed);
        join.await.unwrap();
        let depths = mq.depths(&[mq.topology().shared()]).await.unwrap();
        assert_eq!((depths[0].unread, depths[0].pending), (0, 0));
    }

    /// A worker that restarts takes back what it held before at once,
    /// without waiting out the claim threshold. The task it was running
    /// counts that run as an attempt.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_restarted_worker_takes_back_its_own_pending_tasks() {
        let (mq, _container) = redis_mq().await;
        let before_crash = mq.task_consumer("w");
        before_crash.ensure_groups().await.unwrap();
        mq.publish_task(&task("running-at-crash"), None)
            .await
            .unwrap();
        let running = before_crash.reader().read(1).await.unwrap().remove(0);
        before_crash.mark_started(&running.entry).await.unwrap();

        let (seen_tx, seen_rx) = tokio::sync::oneshot::channel::<u32>();
        let seen_tx = Arc::new(StdMutex::new(Some(seen_tx)));
        let shutdown = Arc::new(AtomicBool::new(false));
        let join = tokio::spawn({
            let shutdown = Arc::clone(&shutdown);
            let mq = mq.clone();
            async move {
                run_consume_loop(
                    mq.clone(),
                    mq.task_consumer("w"),
                    1,
                    equipped(),
                    InFlightCounter::new(),
                    shutdown,
                    Duration::from_secs(5),
                    move |d: Delivery<Task>, _slot: Slot| {
                        let seen_tx = Arc::clone(&seen_tx);
                        async move {
                            if let Some(tx) = seen_tx.lock().unwrap().take() {
                                let _ = tx.send(d.deliveries);
                            }
                            Settlement::Ack
                        }
                    },
                )
                .await;
            }
        });
        assert_eq!(seen_rx.await.unwrap(), 2, "taken back as a second attempt");
        shutdown.store(true, Ordering::Relaxed);
        join.await.unwrap();
        let depths = mq.depths(&[mq.topology().shared()]).await.unwrap();
        assert_eq!((depths[0].unread, depths[0].pending), (0, 0));
    }

    /// A worker without its platform tools reads no task, so it can neither
    /// fail nor hold one; once the tools are in place it takes them.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_worker_without_platform_tools_takes_work_only_once_they_are_in_place() {
        let (mq, _container) = redis_mq().await;
        for i in 0..3 {
            mq.publish_task(&task(&format!("t{i}")), None)
                .await
                .unwrap();
        }
        let dir = tempfile::tempdir().unwrap();
        let tools = PlatformTools::new(Some(dir.path().into()));
        let ran_without_tools = Arc::new(AtomicUsize::new(0));
        let ran = Arc::new(AtomicUsize::new(0));
        let all_done = Arc::new(tokio::sync::Notify::new());
        let shutdown = Arc::new(AtomicBool::new(false));
        let join = tokio::spawn({
            let (tools, shutdown, mq) = (tools.clone(), shutdown.clone(), mq.clone());
            let (ran, ran_without_tools, all_done) =
                (ran.clone(), ran_without_tools.clone(), all_done.clone());
            async move {
                run_consume_loop(
                    mq.clone(),
                    mq.task_consumer("w"),
                    1,
                    tools.clone(),
                    InFlightCounter::new(),
                    shutdown,
                    Duration::from_secs(5),
                    move |_d, _slot| {
                        let (tools, ran, ran_without_tools, all_done) = (
                            tools.clone(),
                            ran.clone(),
                            ran_without_tools.clone(),
                            all_done.clone(),
                        );
                        async move {
                            if !tools.missing().is_empty() {
                                ran_without_tools.fetch_add(1, Ordering::SeqCst);
                            }
                            if ran.fetch_add(1, Ordering::SeqCst) + 1 == 3 {
                                all_done.notify_one();
                            }
                            Settlement::Ack
                        }
                    },
                )
                .await;
            }
        });
        let depths = mq.depths(&[mq.topology().shared()]).await.unwrap();
        assert_eq!((depths[0].unread, depths[0].pending), (3, 0));

        for tool in broccoli_types::types::PLATFORM_TOOLS {
            std::fs::write(dir.path().join(tool), "").unwrap();
        }
        all_done.notified().await;
        assert_eq!(ran_without_tools.load(Ordering::SeqCst), 0);
        shutdown.store(true, Ordering::Relaxed);
        join.await.unwrap();
        let depths = mq.depths(&[mq.topology().shared()]).await.unwrap();
        assert_eq!((depths[0].unread, depths[0].pending), (0, 0));
    }

    /// An abandoned task stays pending under this worker, to be reclaimed.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_abandoned_task_stays_pending() {
        let (mq, _container) = redis_mq().await;
        mq.publish_task(&task("t"), None).await.expect("publish");
        let shutdown = Arc::new(AtomicBool::new(false));
        let done = Arc::new(tokio::sync::Notify::new());
        let join = tokio::spawn({
            let shutdown = Arc::clone(&shutdown);
            let done = Arc::clone(&done);
            let mq = mq.clone();
            async move {
                run_consume_loop(
                    mq.clone(),
                    mq.task_consumer("w"),
                    1,
                    equipped(),
                    InFlightCounter::new(),
                    shutdown,
                    Duration::from_secs(5),
                    move |_d, _slot| {
                        let done = Arc::clone(&done);
                        async move {
                            done.notify_one();
                            Settlement::Abandon
                        }
                    },
                )
                .await;
            }
        });
        done.notified().await;
        shutdown.store(true, Ordering::Relaxed);
        join.await.unwrap();

        let depths = mq.depths(&[mq.topology().shared()]).await.unwrap();
        assert_eq!((depths[0].unread, depths[0].pending), (0, 1));
    }

    /// A handler that panics abandons its task: the worker stops holding it,
    /// so it becomes reclaimable instead of being refreshed forever.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_panicking_task_is_released_for_redelivery() {
        let (mq, _container) = redis_mq().await;
        mq.publish_task(&task("boom"), None).await.expect("publish");
        let shutdown = Arc::new(AtomicBool::new(false));
        let (ran_tx, ran_rx) = tokio::sync::oneshot::channel::<()>();
        let ran_tx = Arc::new(StdMutex::new(Some(ran_tx)));
        let in_flight = InFlightCounter::new();
        let join = tokio::spawn({
            let shutdown = Arc::clone(&shutdown);
            let mq = mq.clone();
            let in_flight = in_flight.clone();
            async move {
                run_consume_loop(
                    mq.clone(),
                    mq.task_consumer("w"),
                    1,
                    equipped(),
                    in_flight,
                    shutdown,
                    Duration::from_secs(5),
                    move |_d, _slot| {
                        let ran_tx = Arc::clone(&ran_tx);
                        async move {
                            if let Some(tx) = ran_tx.lock().unwrap().take() {
                                let _ = tx.send(());
                            }
                            panic!("handler bug");
                        }
                    },
                )
                .await;
            }
        });
        ran_rx.await.expect("the handler ran");
        shutdown.store(true, Ordering::Relaxed);
        join.await.expect("the loop survives a panicking handler");
        assert_eq!(
            in_flight.current(),
            0,
            "the panicked task is no longer in flight"
        );

        // Nothing holds it any more: aged past the threshold, it is reclaimable.
        let mut conn = redis::Client::open(mq_url(&_container).await.as_str())
            .unwrap()
            .get_multiplexed_async_connection()
            .await
            .unwrap();
        let pending: Vec<(String, String, u64, u64)> = redis::cmd("XPENDING")
            .arg(mq.topology().shared())
            .arg(mq::WORKERS_GROUP)
            .arg("-")
            .arg("+")
            .arg(10)
            .query_async(&mut conn)
            .await
            .unwrap();
        assert_eq!(pending.len(), 1, "the task stays pending for redelivery");
        common::test_util::age_entry(
            &mut conn,
            &mq.topology().shared(),
            mq::WORKERS_GROUP,
            "w",
            &pending[0].0,
            mq::CLAIM_IDLE * 2,
        )
        .await;
        let reclaimed = mq.task_consumer("w2").reclaim(1, &[]).await.unwrap();
        assert_eq!(reclaimed.len(), 1);
    }

    #[tokio::test]
    async fn a_held_entry_is_released_when_its_task_panics() {
        let held = Held::default();
        let entry = EntryRef {
            stream: Arc::from("ops"),
            id: "1-0".into(),
        };
        held.insert(&entry);
        let task = tokio::spawn({
            let guard = held.release_on_drop(entry.clone());
            async move {
                let _guard = guard;
                panic!("handler bug");
            }
        });
        assert!(task.await.unwrap_err().is_panic());
        assert!(held.snapshot().is_empty());
    }

    /// A settle that fails while Redis is down is retried, not given up:
    /// the finished task is acknowledged once Redis is back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_failed_settle_is_retried_until_it_lands() {
        let (container, url) = common::test_util::restartable_redis().await;
        let mq = Mq::connect(&url, "ops").await.unwrap();
        let tasks = mq.task_consumer("w");
        tasks.ensure_groups().await.unwrap();
        mq.publish_task(&task("done"), None).await.unwrap();
        let delivery = tasks.reader().read(1).await.unwrap().remove(0);

        container.stop().await.expect("stop redis");
        let settling = tokio::spawn({
            let tasks = tasks.clone();
            let entry = delivery.entry.clone();
            async move { settle(&tasks, &entry, Settlement::Ack).await }
        });
        container.start().await.expect("restart redis");
        settling.await.expect("the settle lands once Redis is back");

        let depths = mq.depths(&[mq.topology().shared()]).await.unwrap();
        assert_eq!((depths[0].unread, depths[0].pending), (0, 0));
    }

    /// A worker that dies (its machine switched off) while it runs one task
    /// and holds the next read ahead: the running task's delivery is an
    /// attempt, the one read ahead is not, so a lab's machines switching off
    /// one after another never turn a case none of them ran into a poison
    /// message.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_dead_worker_counts_the_task_it_ran_but_not_the_one_it_read_ahead() {
        let (mq, container) = redis_mq().await;
        let url = mq_url(&container).await;
        for id in ["running", "ahead"] {
            mq.publish_task(&task(id), None).await.unwrap();
        }
        let (_gate_tx, gate) = tokio::sync::watch::channel(false);
        let handler = Gated {
            prepared: Arc::default(),
            ran: Arc::default(),
            changed: Arc::default(),
            gate,
        };
        // The worker runs on a runtime of its own, shut down to kill it with
        // everything it spawned, its refresher included.
        let machine = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        machine.spawn({
            let (url, handler) = (url.clone(), handler.clone());
            async move {
                let mq = Mq::connect(&url, "ops").await.unwrap();
                run_consume_loop(
                    mq.clone(),
                    mq.task_consumer("w"),
                    1,
                    equipped(),
                    InFlightCounter::new(),
                    Arc::new(AtomicBool::new(false)),
                    Duration::from_secs(5),
                    handler,
                )
                .await;
            }
        });
        while handler.prepared.lock().unwrap().len() < 2 {
            handler.changed.notified().await;
        }
        let mut conn = redis::Client::open(url.as_str())
            .unwrap()
            .get_multiplexed_async_connection()
            .await
            .unwrap();
        let started = format!("{}:started", mq.topology().shared());
        // The start mark is sent beside the run.
        loop {
            let marked: usize = redis::cmd("HLEN")
                .arg(&started)
                .query_async(&mut conn)
                .await
                .unwrap();
            if marked == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        machine.shutdown_background();

        let pending: Vec<(String, String, u64, u64)> = redis::cmd("XPENDING")
            .arg(mq.topology().shared())
            .arg(mq::WORKERS_GROUP)
            .arg("-")
            .arg("+")
            .arg(10)
            .query_async(&mut conn)
            .await
            .unwrap();
        assert_eq!(pending.len(), 2);
        for (id, ..) in &pending {
            common::test_util::age_entry(
                &mut conn,
                &mq.topology().shared(),
                mq::WORKERS_GROUP,
                "w",
                id,
                mq::CLAIM_IDLE * 2,
            )
            .await;
        }
        let mut taken: Vec<(String, u32)> = mq
            .task_consumer("w2")
            .reclaim(10, &[])
            .await
            .unwrap()
            .into_iter()
            .map(|d| (d.payload.unwrap().id, d.deliveries))
            .collect();
        taken.sort();
        assert_eq!(taken, [("ahead".into(), 1), ("running".into(), 2)]);
    }

    /// A worker whose every slot is busy reads ahead in brief blocks, so a
    /// task published while an idle worker waits goes to the idle worker:
    /// Redis serves the reader blocked longest, and a busy worker that held
    /// a long block would take the task and hold it unrun.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_task_published_while_a_worker_idles_goes_to_it_not_to_a_busy_one() {
        let (mq, container) = redis_mq().await;
        let url = mq_url(&container).await;
        mq.publish_task(&task("long"), None).await.unwrap();
        let (gate_tx, gate) = tokio::sync::watch::channel(false);
        let handler = Gated {
            prepared: Arc::default(),
            ran: Arc::default(),
            changed: Arc::default(),
            gate,
        };
        let shutdown = Arc::new(AtomicBool::new(false));
        let busy = tokio::spawn({
            let (shutdown, mq, handler) = (shutdown.clone(), mq.clone(), handler.clone());
            async move {
                run_consume_loop(
                    mq.clone(),
                    mq.task_consumer("busy"),
                    1,
                    equipped(),
                    InFlightCounter::new(),
                    shutdown,
                    Duration::from_secs(5),
                    handler,
                )
                .await;
            }
        });
        while handler.ran.lock().unwrap().is_empty() {
            handler.changed.notified().await;
        }
        // The busy worker runs "long" and reads one task ahead meanwhile.
        // An idle worker blocks until a task comes.
        let idle = tokio::spawn({
            let (url, shared) = (url.clone(), mq.topology().shared());
            async move {
                let mut conn = redis::Client::open(url.as_str())
                    .unwrap()
                    .get_multiplexed_async_connection_with_config(
                        &redis::AsyncConnectionConfig::new().set_response_timeout(None),
                    )
                    .await
                    .unwrap();
                let () = redis::cmd("CLIENT")
                    .arg("SETNAME")
                    .arg("idle-worker")
                    .query_async(&mut conn)
                    .await
                    .unwrap();
                let reply: redis::streams::StreamReadReply = redis::cmd("XREADGROUP")
                    .arg("GROUP")
                    .arg(mq::WORKERS_GROUP)
                    .arg("idle")
                    .arg("COUNT")
                    .arg(1)
                    .arg("BLOCK")
                    .arg(0)
                    .arg("STREAMS")
                    .arg(&shared)
                    .arg(">")
                    .query_async(&mut conn)
                    .await
                    .unwrap();
                reply.keys.len()
            }
        });
        let mut admin = redis::Client::open(url.as_str())
            .unwrap()
            .get_multiplexed_async_connection()
            .await
            .unwrap();
        loop {
            let clients: String = redis::cmd("CLIENT")
                .arg("LIST")
                .query_async(&mut admin)
                .await
                .unwrap();
            if clients
                .lines()
                .any(|l| l.contains("name=idle-worker") && l.contains("cmd=xreadgroup"))
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // Every block the busy worker holds from here on began after the
        // idle worker's.
        tokio::time::sleep(READ_AHEAD_BLOCK * 3).await;
        mq.publish_task(&task("next"), None).await.unwrap();
        let got = tokio::time::timeout(Duration::from_secs(10), idle)
            .await
            .expect("the idle worker gets the task")
            .unwrap();
        assert_eq!(got, 1);
        assert_eq!(
            *handler.prepared.lock().unwrap(),
            ["long"],
            "the busy worker read nothing ahead"
        );

        gate_tx.send_replace(true);
        shutdown.store(true, Ordering::Relaxed);
        busy.await.unwrap();
    }

    /// A task read ahead that another worker takes over while it waits for
    /// a slot is no longer this worker's: it is dropped unrun.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_task_taken_over_while_it_waits_ahead_is_not_run_here() {
        let (mq, container) = redis_mq().await;
        let url = mq_url(&container).await;
        for id in ["long", "ahead"] {
            mq.publish_task(&task(id), None).await.unwrap();
        }
        let (gate_tx, gate) = tokio::sync::watch::channel(false);
        let handler = Gated {
            prepared: Arc::default(),
            ran: Arc::default(),
            changed: Arc::default(),
            gate,
        };
        let shutdown = Arc::new(AtomicBool::new(false));
        let join = tokio::spawn({
            let (shutdown, mq, handler) = (shutdown.clone(), mq.clone(), handler.clone());
            async move {
                run_consume_loop(
                    mq.clone(),
                    mq.task_consumer("w"),
                    1,
                    equipped(),
                    InFlightCounter::new(),
                    shutdown,
                    Duration::from_secs(5),
                    handler,
                )
                .await;
            }
        });
        while handler.prepared.lock().unwrap().len() < 2 {
            handler.changed.notified().await;
        }
        let mut conn = redis::Client::open(url.as_str())
            .unwrap()
            .get_multiplexed_async_connection()
            .await
            .unwrap();
        let ahead_id = {
            let entries: Vec<(String, Vec<(String, String)>)> = redis::cmd("XRANGE")
                .arg(mq.topology().shared())
                .arg("-")
                .arg("+")
                .query_async(&mut conn)
                .await
                .unwrap();
            entries[1].0.clone()
        };
        // Another worker takes it over (the refresher may get there first:
        // age it again until the takeover lands).
        let other = mq.task_consumer("other");
        let taken = loop {
            common::test_util::age_entry(
                &mut conn,
                &mq.topology().shared(),
                mq::WORKERS_GROUP,
                "w",
                &ahead_id,
                mq::CLAIM_IDLE * 2,
            )
            .await;
            if let Some(d) = other.reclaim(1, &[]).await.unwrap().pop() {
                break d;
            }
        };
        // The worker learns of it at its next refresh.
        tokio::time::sleep(mq::REFRESH_INTERVAL * 2).await;
        gate_tx.send_replace(true);
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(*handler.ran.lock().unwrap(), ["long"]);
        assert_eq!(other.ack(&taken.entry).await.unwrap(), Settled::Done);
        shutdown.store(true, Ordering::Relaxed);
        join.await.unwrap();
        let depths = mq.depths(&[mq.topology().shared()]).await.unwrap();
        assert_eq!((depths[0].unread, depths[0].pending), (0, 0));
    }

    /// A read across the private and shared streams counts per stream, so it
    /// can bring twice what the worker has room for: the worker keeps what it
    /// has room for and gives the rest back for other workers.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_read_across_both_streams_keeps_only_what_there_is_room_for() {
        let (mq, container) = redis_mq().await;
        let url = mq_url(&container).await;
        let mut conn = redis::Client::open(url.as_str())
            .unwrap()
            .get_multiplexed_async_connection()
            .await
            .unwrap();
        let _: () = redis::cmd("SET")
            .arg(NodeRole::Worker.key("ops", "w"))
            .arg(r#"{"intake":{"state":"accepting"}}"#)
            .query_async(&mut conn)
            .await
            .unwrap();
        let tasks = mq.task_consumer("w");
        tasks.ensure_groups().await.unwrap();
        for id in ["p0", "p1"] {
            assert_eq!(
                mq.publish_task(&task(id), Some("w")).await.unwrap(),
                mq::Route::Pinned
            );
        }
        for id in ["s0", "s1"] {
            mq.publish_task(&task(id), None).await.unwrap();
        }
        let (gate_tx, gate) = tokio::sync::watch::channel(false);
        let handler = Gated {
            prepared: Arc::default(),
            ran: Arc::default(),
            changed: Arc::default(),
            gate,
        };
        let shutdown = Arc::new(AtomicBool::new(false));
        let join = tokio::spawn({
            let (shutdown, mq, handler) = (shutdown.clone(), mq.clone(), handler.clone());
            async move {
                run_consume_loop(
                    mq.clone(),
                    tasks,
                    1,
                    equipped(),
                    InFlightCounter::new(),
                    shutdown,
                    Duration::from_secs(5),
                    handler,
                )
                .await;
            }
        });
        while handler.ran.lock().unwrap().is_empty() {
            handler.changed.notified().await;
        }
        // The loop has handed out its first read; let it read ahead too.
        tokio::time::sleep(Duration::from_millis(500)).await;
        let prepared = handler.prepared.lock().unwrap().clone();
        assert_eq!(prepared, ["p0", "p1"], "one running, one ahead");
        let depths = mq.depths(&[mq.topology().shared()]).await.unwrap();
        assert_eq!(
            (depths[0].unread, depths[0].pending),
            (2, 0),
            "both shared tasks wait for any worker"
        );
        gate_tx.send_replace(true);
        while handler.ran.lock().unwrap().len() < 4 {
            handler.changed.notified().await;
        }
        shutdown.store(true, Ordering::Relaxed);
        join.await.unwrap();
    }

    async fn mq_url(container: &testcontainers::ContainerAsync<Redis>) -> String {
        let port = container.get_host_port_ipv4(6379).await.unwrap();
        format!("redis://127.0.0.1:{port}")
    }
}
