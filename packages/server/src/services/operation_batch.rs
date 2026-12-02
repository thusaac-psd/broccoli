use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow};
use async_trait::async_trait;
use broccoli_server_sdk::types::{OperationResult, OperationTask, SessionFile};
use common::storage::{BlobStore, ContentHash, StorageError};
use common::worker::{Task, TaskResult};
use futures::stream::{self, StreamExt, TryStreamExt};
use opentelemetry::KeyValue;
use uuid::Uuid;

use crate::host_funcs::context::OperationHostDeps;
use crate::registry::{EvaluateCaseRef, OperationBatches, OperationWaiter, OperationWaiters};
use crate::services::batch_table::{BatchSender, Removal};
use crate::services::batch_wait::{BatchWait, WaitCtx, WaitPolicy};

/// Inline files at least this large go to the queue as blob hashes. A plugin
/// builds one operation per test case and may put the same bundled file
/// (testlib.h, about 220 KB) in each: inline, it would cross Redis once per
/// test. [`StoredBlobs`] uploads each distinct file once, not once per
/// operation.
const INLINE_FILE_BLOB_THRESHOLD_BYTES: usize = 64 * 1024;

/// Operations of one batch being externalized and published at once. Each
/// publish is one Redis round trip, so a window this size starts a
/// thousand-operation batch in a few dozen round trips without flooding the
/// broker; the fleet-wide bound on outstanding work is the judging fan-out.
const PUBLISH_WINDOW: usize = 32;

/// Hashes this server remembers as stored, at most. An evicted hash costs
/// one more upload of that file.
const STORED_BLOBS_CAPACITY: usize = 4096;

/// The blobs this server has stored, by content hash, so an inline file that
/// many operations carry is uploaded once. A store's `put` uploads the whole
/// payload each time (object storage has no existence check), and a plugin
/// puts the same file in every test's operation. Nothing deletes blobs, so a
/// hash once stored stays stored. Concurrent puts of one file wait for the
/// first instead of uploading it again.
#[derive(Clone, Default)]
pub struct StoredBlobs(Arc<StoredBlobsInner>);

#[derive(Default)]
struct StoredBlobsInner {
    known: std::sync::Mutex<KnownHashes>,
    uploading: dashmap::DashMap<ContentHash, Arc<tokio::sync::Mutex<()>>>,
}

#[derive(Default)]
struct KnownHashes {
    set: std::collections::HashSet<ContentHash>,
    order: std::collections::VecDeque<ContentHash>,
}

impl StoredBlobs {
    fn is_stored(&self, hash: &ContentHash) -> bool {
        self.0
            .known
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set
            .contains(hash)
    }

    fn remember(&self, hash: ContentHash) {
        let mut known = self.0.known.lock().unwrap_or_else(|e| e.into_inner());
        if known.set.insert(hash) {
            known.order.push_back(hash);
            if known.order.len() > STORED_BLOBS_CAPACITY
                && let Some(oldest) = known.order.pop_front()
            {
                known.set.remove(&oldest);
            }
        }
    }

    /// Stores `data` in `store` unless this server already has, and returns
    /// its hash.
    pub async fn put(
        &self,
        store: &dyn BlobStore,
        data: &[u8],
    ) -> Result<ContentHash, StorageError> {
        let hash = ContentHash::compute(data);
        if self.is_stored(&hash) {
            return Ok(hash);
        }
        let upload = self.0.uploading.entry(hash).or_default().clone();
        // Removes the in-flight entry however this ends: stored, failed, or
        // cancelled with its publish.
        let _in_flight = InFlight { blobs: self, hash };
        let _turn = upload.lock().await;
        if !self.is_stored(&hash) {
            let stored = store.put(data).await?;
            self.remember(stored);
        }
        Ok(hash)
    }
}

struct InFlight<'a> {
    blobs: &'a StoredBlobs,
    hash: ContentHash,
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.blobs.0.uploading.remove(&self.hash);
    }
}

// `async_trait` marks each method `#[must_use]` on top of its boxed future.
#[allow(clippy::double_must_use)]
#[async_trait]
pub trait OperationTaskPublisher: Send + Sync {
    /// Publish `task`, pinned to worker `pin` while that worker is live.
    async fn publish_operation_task(
        &self,
        task: &Task,
        pin: Option<&str>,
    ) -> anyhow::Result<mq::Route>;

    /// Whether the queue behind this publisher answers now (see
    /// [`mq::Mq::check_reachable`]).
    async fn queue_reachable(&self) -> bool {
        true
    }
}

#[async_trait]
impl OperationTaskPublisher for mq::Mq {
    async fn publish_operation_task(
        &self,
        task: &Task,
        pin: Option<&str>,
    ) -> anyhow::Result<mq::Route> {
        Ok(self.publish_task(task, pin).await?)
    }

    async fn queue_reachable(&self) -> bool {
        self.check_reachable().await
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OperationResultE2eLabels {
    task_type: String,
    operation: String,
    worker_id: String,
    outcome: &'static str,
}

fn operation_result_e2e_labels(
    task_result: &TaskResult,
    outcome: &'static str,
) -> OperationResultE2eLabels {
    OperationResultE2eLabels {
        task_type: task_result
            .task_type
            .clone()
            .unwrap_or_else(|| "unknown".to_string()),
        operation: task_result
            .operation
            .clone()
            .unwrap_or_else(|| "unknown".to_string()),
        worker_id: task_result
            .worker_id
            .clone()
            .unwrap_or_else(|| "unknown".to_string()),
        outcome,
    }
}

/// Record an operation's time from its publish to its result's arrival, both
/// on this server's monotonic clock.
pub(crate) fn record_operation_result_e2e(
    metrics: &common::metrics::Metrics,
    task_result: &TaskResult,
    outcome: &'static str,
    elapsed: Duration,
) {
    let labels = operation_result_e2e_labels(task_result, outcome);
    let duration_seconds = elapsed.as_secs_f64();
    let attrs = [
        KeyValue::new("task_type", labels.task_type),
        KeyValue::new("operation", labels.operation),
        KeyValue::new("worker.id", labels.worker_id),
        KeyValue::new("outcome", labels.outcome),
        KeyValue::new("task_success", task_result.success.to_string()),
    ];
    metrics
        .operation_result_e2e_duration
        .record(duration_seconds, &attrs);
}

pub async fn start_operation_batch(
    plugin_id: String,
    deps: OperationHostDeps,
    operations: Vec<OperationTask>,
) -> anyhow::Result<String> {
    // Fast-fail before allocating batch state if MQ isn't configured. Each
    // per-op future also re-checks (since they clone `deps`), but rejecting
    // here preserves the early-return semantic (and avoids opening a batch
    // whose ops can never publish).
    deps.operation_publisher
        .as_ref()
        .ok_or_else(|| anyhow!("MQ not available"))?;

    let batch_id = Uuid::new_v4().to_string();

    let correlation_ids = operations
        .iter()
        .map(|_| Uuid::new_v4().to_string())
        .collect::<Vec<_>>();
    let batch_tx =
        deps.operation_batches
            .open(&batch_id, correlation_ids.clone(), correlation_ids.clone());

    tracing::info!(
        plugin_id = %plugin_id,
        batch_id = %batch_id,
        operation_count = operations.len(),
        "Starting operation batch"
    );

    if let Some(metrics) = deps.metrics.as_ref() {
        metrics.batch_started_total.add(
            1,
            &[
                KeyValue::new("batch.kind", "operation"),
                KeyValue::new("plugin.id", plugin_id.clone()),
            ],
        );
    }

    // Parallelize per-op blob-externalize + mq.publish via
    // buffer_unordered. Each per-op future preserves the waiter-insert ->
    // publish ordering invariant by sequential await inside one
    // closure; cross-op ordering is intentionally unordered. First error
    // short-circuits via try_collect; in-flight peers are dropped.
    let per_op_inputs: Vec<(String, OperationTask)> =
        correlation_ids.iter().cloned().zip(operations).collect();

    stream::iter(per_op_inputs.into_iter().map(|(correlation_id, op)| {
        let deps = deps.clone();
        let batch_tx = batch_tx.clone();
        let plugin_id = plugin_id.clone();
        let batch_id = batch_id.clone();
        async move {
            let (op_tx, op_rx) = tokio::sync::oneshot::channel();
            let evaluate_case = op.evaluate_batch_id.clone().zip(op.test_case_id).map(
                |(batch_id, test_case_id)| EvaluateCaseRef {
                    batch_id,
                    test_case_id,
                },
            );

            // Waiter insert must precede publish for THIS op, or a fast
            // reply could arrive before anyone is waiting for it. These
            // sync calls happen before the awaits below.
            if let Some(case) = evaluate_case.as_ref() {
                deps.evaluate_batches.record_ops(
                    &case.batch_id,
                    case.test_case_id,
                    &batch_id,
                    vec![correlation_id.clone()],
                );
            }
            deps.operation_waiters.insert(
                correlation_id.clone(),
                OperationWaiter::new(op_tx, evaluate_case, deps.faults().cloned()),
            );
            spawn_waiter_forwarder(correlation_id.clone(), op_rx, batch_tx);
            // Checked once the waiter is in: a fleet that stops taking work
            // after this either fails the waiter itself (see
            // `consumers::operation_result::hand_back_while_none_accepting`)
            // or is seen here.
            if deps.worker_slots.none_accepting() {
                if let Some(faults) = deps.faults() {
                    faults.record(
                        common::worker::OperationFault::NoCapableWorker,
                        crate::consumers::operation_result::NONE_ACCEPTING,
                    );
                }
                anyhow::bail!(crate::consumers::operation_result::NONE_ACCEPTING);
            }

            // A pin is a cache-locality hint: an invalid worker id is dropped,
            // and the queue routes a pin for a dead worker to the shared stream.
            let pin = match op.target_worker_id.as_deref() {
                Some(worker_id) if !crate::config::is_valid_server_id(worker_id) => {
                    tracing::warn!(
                        plugin_id = %plugin_id,
                        target = %worker_id,
                        "Ignoring an invalid target_worker_id"
                    );
                    None
                }
                other => other.map(str::to_string),
            };

            let op =
                externalize_large_inline_files(op, &deps.stored_blobs, deps.blob_store.as_ref())
                    .await
                    .with_context(|| "Blob store error")?;

            let task = Task {
                id: correlation_id.clone(),
                task_type: "operation".to_string(),
                executor_name: "operation".to_string(),
                payload: serde_json::to_value(&op)
                    .with_context(|| "Failed to serialize operation")?,
                reply_to: deps.server_id.clone(),
                operation_batch_id: None,
                trace_context: common::observability::inject_trace_context(),
                judgement: deps.judgement,
            };

            let publisher = deps
                .operation_publisher
                .as_ref()
                .ok_or_else(|| anyhow!("MQ not available"))?;
            let publish_start = Instant::now();
            let publish_result = publisher
                .publish_operation_task(&task, pin.as_deref())
                .await;
            record_mq_publish(
                deps.metrics.as_ref(),
                match &publish_result {
                    Ok(mq::Route::Pinned) => mq::StreamRole::Private,
                    Ok(mq::Route::Shared) | Err(_) => mq::StreamRole::Shared,
                },
                "operation_task",
                if publish_result.is_ok() {
                    "success"
                } else {
                    "error"
                },
                publish_start,
            );
            if let (Err(e), Some(faults)) = (&publish_result, deps.faults()) {
                faults.record(
                    common::worker::OperationFault::QueueUnreachable,
                    format!("the message queue refused operation {correlation_id}: {e}"),
                );
            }
            publish_result.with_context(|| "MQ publish error")?;
            if let Some(mut waiter) = deps.operation_waiters.get_mut(&correlation_id) {
                waiter.published = true;
            }

            tracing::debug!(
                batch_id = %batch_id,
                correlation_id = %correlation_id,
                "Operation dispatched"
            );

            Ok::<(), anyhow::Error>(())
        }
    }))
    .buffer_unordered(PUBLISH_WINDOW)
    .try_collect::<Vec<()>>()
    .await
    .inspect_err(|_| cleanup_failed_operation_batch(&deps, &batch_id))?;

    Ok(batch_id)
}

/// Remove an operation batch that failed to start, together with its
/// waiters and the operation refs it recorded on evaluate cases.
fn cleanup_failed_operation_batch(deps: &OperationHostDeps, batch_id: &str) {
    let Some(correlation_ids) = deps.operation_batches.remove(batch_id, Removal::Failed) else {
        return;
    };
    for correlation_id in &correlation_ids {
        if let Some((_, waiter)) = deps.operation_waiters.remove(correlation_id)
            && let Some(case) = waiter.evaluate_case
        {
            deps.evaluate_batches.remove_operation_batch(
                &case.batch_id,
                case.test_case_id,
                batch_id,
            );
        }
    }
}

const OPERATION_RESULT_WAIT_TICK: Duration = Duration::from_millis(50);

/// Minimum time an in-flight operation is allowed before the result-wait gives
/// up, independent of the (small) solution-derived `timeout`. Large in
/// production so a slow or backed-up worker yields slow results, not failures:
/// the operation's real time limit is enforced inside isolate, a dead worker's
/// task is redelivered by the queue, and a task the queue lost fails its
/// waiter within one ledger check (see
/// [`crate::consumers::operation_result::OutstandingCheck`]). This ceiling is
/// only the last resort behind those. Zero in tests so the explicit `timeout`
/// still governs.
#[cfg(not(test))]
fn operation_infra_floor() -> Duration {
    Duration::from_secs(30 * 60)
}
#[cfg(test)]
fn operation_infra_floor() -> Duration {
    Duration::from_secs(0)
}

/// The operation batch result-wait policy: wait while the operation is in
/// flight, up to a large infrastructure ceiling, instead of a hard timeout at
/// the small budget. A queued op (waiting for a backed-up worker) or a slowly
/// executing op thus degrades to a slow result, never a spurious failure. An
/// operation that cannot finish any more is answered with a failure by the
/// result consumer, which ends the wait like any result.
struct OperationWait {
    ceiling: Duration,
}

impl WaitPolicy<TaskResult, Vec<String>> for OperationWait {
    const DISCONNECTED: &'static str = "Batch channel disconnected";

    fn next_tick(&self, waited: Duration) -> Option<Duration> {
        (waited < self.ceiling).then(|| (self.ceiling - waited).min(OPERATION_RESULT_WAIT_TICK))
    }

    /// A pending operation keeps waiting until the ceiling: its result, or
    /// the failure the result consumer sends for it, ends the wait.
    fn extend(&self, _wait: &WaitCtx<'_, TaskResult, Vec<String>>) -> bool {
        true
    }

    fn on_delivered(&self, wait: &WaitCtx<'_, TaskResult, Vec<String>>, task_result: &TaskResult) {
        wait.record_outcome(
            "result",
            Some(KeyValue::new(
                "task_success",
                task_result.success.to_string(),
            )),
        );
        tracing::debug!(
            plugin_id = %wait.plugin_id,
            batch_id = %wait.batch_id,
            task_id = %task_result.task_id,
            "Operation result received"
        );
    }
}

fn operation_wait<'a>(
    plugin_id: &'a str,
    batches: &'a OperationBatches,
    batch_id: &'a str,
    timeout: Duration,
) -> anyhow::Result<BatchWait<'a, TaskResult, Vec<String>, OperationWait>> {
    let ceiling = timeout.max(operation_infra_floor());
    BatchWait::open(plugin_id, batches, batch_id, OperationWait { ceiling })
}

/// What a plugin reads for an operation: the [`OperationResult`] its worker
/// reported or, when the operation ended without one (the queue lost it, the
/// worker dead-lettered it), a failed result carrying the reason it ended. A
/// plugin always reads an operation result, never a bare worker reply.
pub(crate) fn operation_result_of(task: TaskResult) -> OperationResult {
    match serde_json::from_value::<OperationResult>(task.output) {
        Ok(result) => result,
        Err(unread) => OperationResult {
            success: false,
            task_results: std::collections::HashMap::new(),
            error: Some(task.error.unwrap_or_else(|| {
                format!(
                    "operation {} ended without a result: {unread}",
                    task.task_id
                )
            })),
        },
    }
}

/// Wait for the batch's next operation result, blocking the calling thread.
/// Kept for the Extism host-function boundary, which runs in a sync plugin
/// context and cannot await.
pub fn next_operation_result(
    plugin_id: &str,
    batches: &OperationBatches,
    batch_id: &str,
    timeout: Duration,
) -> anyhow::Result<Option<TaskResult>> {
    operation_wait(plugin_id, batches, batch_id, timeout)?.blocking()
}

/// Async sibling of [`next_operation_result`]. Awaits the result via flume's
/// `recv_async`, so a waiting detached-driver slot is a cheap future instead of
/// a `spawn_blocking` OS thread - this is what lets the server hold thousands of
/// in-flight waits without the thread blow-up. On a dropped sender (the batch was
/// removed because the submission was cancelled/superseded) the await returns
/// `Disconnected` immediately, so a superseded wait never lingers to the infra
/// ceiling.
pub async fn next_operation_result_async(
    plugin_id: &str,
    batches: &OperationBatches,
    batch_id: &str,
    timeout: Duration,
) -> anyhow::Result<Option<TaskResult>> {
    operation_wait(plugin_id, batches, batch_id, timeout)?
        .wait()
        .await
}

pub fn cancel_operation_batch(
    plugin_id: &str,
    batches: &OperationBatches,
    waiters: &OperationWaiters,
    batch_id: &str,
) {
    if let Some(correlation_ids) = batches.remove(batch_id, Removal::Cancelled { plugin_id }) {
        release_waiters(waiters, &correlation_ids);
    }

    tracing::info!(
        plugin_id = %plugin_id,
        batch_id = %batch_id,
        "Operation batch cancelled"
    );
}

/// Drop the waiters of a batch that will not take their results.
pub fn release_waiters(waiters: &OperationWaiters, correlation_ids: &[String]) {
    for correlation_id in correlation_ids {
        waiters.remove(correlation_id);
    }
}

/// Forward one operation's result into its batch. A dropped waiter (cancelled
/// batch, removed by the reaper) still delivers an error result, so the batch
/// always receives exactly one result per operation.
fn spawn_waiter_forwarder(
    correlation_id: String,
    op_rx: tokio::sync::oneshot::Receiver<TaskResult>,
    batch_tx: BatchSender<TaskResult>,
) {
    tokio::spawn(async move {
        let result = op_rx.await.unwrap_or_else(|_| TaskResult {
            task_id: correlation_id,
            success: false,
            output: serde_json::json!({}),
            error: Some("Operation cancelled or timed out".into()),
            task_type: Some("operation".to_string()),
            operation: Some("operation".to_string()),
            worker_id: None,
            fault: None,
        });
        batch_tx.deliver(result);
    });
}

async fn externalize_large_inline_files(
    mut op: OperationTask,
    stored_blobs: &StoredBlobs,
    blob_store: &dyn BlobStore,
) -> Result<OperationTask, StorageError> {
    let mut replaced = 0usize;
    let mut replaced_bytes = 0usize;

    for env in &mut op.environments {
        for (_path, file) in &mut env.files_in {
            let SessionFile::Content { content } = file else {
                continue;
            };
            if content.len() < INLINE_FILE_BLOB_THRESHOLD_BYTES {
                continue;
            }

            let hash = stored_blobs.put(blob_store, content.as_bytes()).await?;
            replaced += 1;
            replaced_bytes += content.len();
            *file = SessionFile::Blob {
                hash: hash.to_hex(),
            };
        }
    }

    if replaced > 0 {
        tracing::info!(
            replaced,
            replaced_bytes,
            "Externalized large inline operation files to blob storage"
        );
    }

    Ok(op)
}

fn record_mq_publish(
    metrics: Option<&common::metrics::Metrics>,
    stream: mq::StreamRole,
    message_type: &'static str,
    outcome: &'static str,
    start: Instant,
) {
    let Some(metrics) = metrics else {
        return;
    };
    let attrs = [
        KeyValue::new("queue", stream.as_str()),
        KeyValue::new("message.type", message_type),
        KeyValue::new("outcome", outcome),
    ];
    metrics
        .mq_publish_duration
        .record(start.elapsed().as_secs_f64(), &attrs);
    metrics.mq_publish_messages_total.add(1, &attrs);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use broccoli_server_sdk::types::{Environment, OperationTask, SessionFile};
    use common::storage::BlobStore;
    use common::storage::filesystem::FilesystemBlobStore;

    use super::*;

    fn dummy_task_result(task_id: &str) -> TaskResult {
        TaskResult {
            task_id: task_id.to_string(),
            success: true,
            output: serde_json::json!({}),
            error: None,
            task_type: None,
            operation: None,
            worker_id: None,
            fault: None,
        }
    }

    #[test]
    fn a_worker_reply_without_a_result_reads_as_a_failed_operation_naming_why() {
        let reply = TaskResult {
            success: false,
            error: Some("Operation failed after 3 retries: box ids exhausted".into()),
            ..dummy_task_result("t1")
        };
        let result = operation_result_of(reply);
        assert!(!result.success);
        assert!(result.task_results.is_empty());
        assert_eq!(
            result.error.as_deref(),
            Some("Operation failed after 3 retries: box ids exhausted")
        );

        let silent = operation_result_of(TaskResult {
            success: false,
            ..dummy_task_result("t2")
        });
        assert!(silent.error.is_some_and(|why| why.contains("t2")));
    }

    #[test]
    fn a_worker_result_reads_as_itself() {
        let ran = OperationResult {
            success: true,
            task_results: Default::default(),
            error: None,
        };
        let result = operation_result_of(TaskResult {
            output: serde_json::to_value(&ran).unwrap(),
            ..dummy_task_result("t3")
        });
        assert!(result.success);
        assert_eq!(result.error, None);
    }

    #[tokio::test]
    async fn async_wait_delivers_a_result() {
        let batches = OperationBatches::default();
        let tx = batches.open("b1", ["op-1".to_string()], Vec::new());
        tx.deliver(dummy_task_result("op-1"));

        let got = next_operation_result_async("p", &batches, "b1", Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(got.unwrap().task_id, "op-1");
        assert!(!batches.contains("b1"), "the drained batch is removed");
    }

    #[tokio::test]
    async fn async_wait_drains_buffered_result_when_giving_up() {
        // Each result is buffered BEFORE the pending count drops, so the
        // instant the wait observes the batch as settled the result is already
        // in the channel. A give-up that returns `Ok(None)` without draining
        // drops it, which `wait_for_operation_results` then maps to a "timed
        // out" SystemError. `Duration::ZERO` (ceiling 0 via the test infra
        // floor) forces the give-up branch on the first poll.
        let batches = OperationBatches::default();
        let tx = batches.open("b1", ["op-1".to_string()], Vec::new());
        tx.deliver(dummy_task_result("op-1"));

        let got = next_operation_result_async("p", &batches, "b1", Duration::ZERO)
            .await
            .unwrap();
        assert_eq!(
            got.expect("a delivered result must never be dropped by a give-up branch")
                .task_id,
            "op-1"
        );
    }

    #[test]
    fn sync_wait_drains_buffered_result_when_giving_up() {
        // Sync sibling of the give-up drain (the Extism host-fn boundary).
        let batches = OperationBatches::default();
        let tx = batches.open("b1", ["op-1".to_string()], Vec::new());
        tx.deliver(dummy_task_result("op-1"));

        let got = next_operation_result("p", &batches, "b1", Duration::ZERO).unwrap();
        assert_eq!(
            got.expect("a delivered result must never be dropped by a give-up branch")
                .task_id,
            "op-1"
        );
    }

    #[tokio::test]
    async fn async_wait_ends_promptly_on_dropped_sender() {
        // An orphaned op (sender dropped) must end the async wait at once, not
        // linger to the infra ceiling. The batch stays pending, so only the
        // disconnect can end it.
        let batches = OperationBatches::default();
        drop(batches.open("b2", ["op-1".to_string()], Vec::new()));

        let outcome =
            next_operation_result_async("p", &batches, "b2", Duration::from_secs(30)).await;
        assert!(outcome.is_err(), "dropped sender surfaces as an error");
    }

    #[test]
    fn operation_result_e2e_labels_prefer_result_metadata() {
        let result = TaskResult {
            task_id: "op-1".to_string(),
            success: true,
            output: serde_json::json!({}),
            error: None,
            task_type: Some("operation".to_string()),
            operation: Some("compile".to_string()),
            worker_id: Some("worker-a".to_string()),
            fault: None,
        };

        let labels = operation_result_e2e_labels(&result, "delivered");

        assert_eq!(labels.task_type, "operation");
        assert_eq!(labels.operation, "compile");
        assert_eq!(labels.worker_id, "worker-a");
        assert_eq!(labels.outcome, "delivered");
    }

    fn operation_with_file(file: SessionFile) -> OperationTask {
        OperationTask {
            environments: vec![Environment {
                id: "env".to_string(),
                files_in: vec![("input.txt".to_string(), file)],
            }],
            tasks: vec![],
            channels: vec![],
            target_worker_id: None,
            evaluate_batch_id: None,
            test_case_id: None,
            arbiter: None,
        }
    }

    #[tokio::test]
    async fn externalizes_large_inline_files() {
        let temp = tempfile::tempdir().unwrap();
        let store = Arc::new(
            FilesystemBlobStore::new(temp.path().to_path_buf(), 2_000_000)
                .await
                .unwrap(),
        );
        let content = "x".repeat(INLINE_FILE_BLOB_THRESHOLD_BYTES);

        let op = externalize_large_inline_files(
            operation_with_file(SessionFile::Content {
                content: content.clone(),
            }),
            &StoredBlobs::default(),
            store.as_ref(),
        )
        .await
        .unwrap();

        let SessionFile::Blob { hash } = &op.environments[0].files_in[0].1 else {
            panic!("large inline file should be replaced with a blob reference");
        };
        assert!(
            store
                .exists(&common::storage::ContentHash::compute(content.as_bytes()))
                .await
                .unwrap()
        );
        assert!(!hash.is_empty());
    }

    /// A bundled header the size of testlib.h (about 220 KB), sent inline
    /// by a plugin in every test's operation, goes to the queue as a hash:
    /// the published operation stays a few hundred bytes instead of a
    /// quarter of a megabyte per test. A small inline file stays inline.
    #[tokio::test]
    async fn an_inline_header_the_size_of_testlib_rides_as_a_blob() {
        let temp = tempfile::tempdir().unwrap();
        let store = Arc::new(
            FilesystemBlobStore::new(temp.path().to_path_buf(), 2_000_000)
                .await
                .unwrap(),
        );
        let header = "/* testlib */\n".repeat(220_000 / 14);
        let stored_blobs = StoredBlobs::default();

        let op = externalize_large_inline_files(
            operation_with_file(SessionFile::Content { content: header }),
            &stored_blobs,
            store.as_ref(),
        )
        .await
        .unwrap();
        assert!(matches!(
            op.environments[0].files_in[0].1,
            SessionFile::Blob { .. }
        ));
        let size = serde_json::to_vec(&op).unwrap().len();
        assert!(size < 1_024, "the operation is {size} bytes");

        let small = "int main() {}\n".repeat(200);
        let op = externalize_large_inline_files(
            operation_with_file(SessionFile::Content { content: small }),
            &stored_blobs,
            store.as_ref(),
        )
        .await
        .unwrap();
        assert!(matches!(
            op.environments[0].files_in[0].1,
            SessionFile::Content { .. }
        ));
    }

    /// A store that uploads on every `put`, as object storage does: it
    /// counts the uploads it receives.
    #[derive(Default)]
    struct UploadCountingStore {
        blobs: std::sync::Mutex<std::collections::HashMap<common::storage::ContentHash, Vec<u8>>>,
        uploads: std::sync::atomic::AtomicUsize,
        /// The next upload fails.
        fail_next: std::sync::atomic::AtomicBool,
        /// Uploads never finish, as one stuck on the network does.
        hang: std::sync::atomic::AtomicBool,
    }

    #[async_trait]
    impl BlobStore for UploadCountingStore {
        async fn put_stream(
            &self,
            mut reader: common::storage::BoxReader,
        ) -> Result<common::storage::ContentHash, common::storage::StorageError> {
            use tokio::io::AsyncReadExt;
            let mut data = Vec::new();
            reader.read_to_end(&mut data).await?;
            // Yields, as a network upload does, so concurrent puts overlap.
            tokio::task::yield_now().await;
            if self.hang.load(std::sync::atomic::Ordering::SeqCst) {
                std::future::pending::<()>().await;
            }
            if self
                .fail_next
                .swap(false, std::sync::atomic::Ordering::SeqCst)
            {
                return Err(common::storage::StorageError::Backend(
                    "upload failed".into(),
                ));
            }
            self.uploads
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let hash = common::storage::ContentHash::compute(&data);
            self.blobs.lock().unwrap().insert(hash, data);
            Ok(hash)
        }

        async fn get_stream(
            &self,
            hash: &common::storage::ContentHash,
        ) -> Result<common::storage::BoxReader, common::storage::StorageError> {
            let data = self.blobs.lock().unwrap().get(hash).cloned();
            data.map(|d| Box::new(std::io::Cursor::new(d)) as common::storage::BoxReader)
                .ok_or_else(|| common::storage::StorageError::NotFound(hash.to_hex()))
        }

        async fn exists(
            &self,
            hash: &common::storage::ContentHash,
        ) -> Result<bool, common::storage::StorageError> {
            Ok(self.blobs.lock().unwrap().contains_key(hash))
        }

        async fn delete(
            &self,
            _hash: &common::storage::ContentHash,
        ) -> Result<bool, common::storage::StorageError> {
            unreachable!("nothing deletes blobs")
        }

        async fn size(
            &self,
            hash: &common::storage::ContentHash,
        ) -> Result<u64, common::storage::StorageError> {
            Ok(self
                .blobs
                .lock()
                .unwrap()
                .get(hash)
                .map_or(0, |d| d.len() as u64))
        }
    }

    /// The same bundled header in every test's operation is uploaded once,
    /// not once per operation: across a submission's operations published
    /// one by one, and within a publish window of operations externalized
    /// at once.
    #[tokio::test]
    async fn the_same_large_inline_file_in_every_operation_is_uploaded_once() {
        let store = UploadCountingStore::default();
        let stored_blobs = StoredBlobs::default();
        let header = "/* testlib */\n".repeat(220_000 / 14);
        let op = || {
            operation_with_file(SessionFile::Content {
                content: header.clone(),
            })
        };

        for _ in 0..100 {
            externalize_large_inline_files(op(), &stored_blobs, &store)
                .await
                .unwrap();
        }
        futures::future::try_join_all(
            (0..PUBLISH_WINDOW)
                .map(|_| externalize_large_inline_files(op(), &stored_blobs, &store)),
        )
        .await
        .unwrap();

        assert_eq!(store.uploads.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(
            store
                .exists(&common::storage::ContentHash::compute(header.as_bytes()))
                .await
                .unwrap()
        );
    }

    /// A failed upload is not remembered as stored: the next put of the
    /// same file uploads it again.
    #[tokio::test]
    async fn a_failed_upload_is_not_remembered_and_the_next_put_uploads_again() {
        let store = UploadCountingStore::default();
        let stored_blobs = StoredBlobs::default();
        let header = "/* testlib */\n".repeat(220_000 / 14);

        store
            .fail_next
            .store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(stored_blobs.put(&store, header.as_bytes()).await.is_err());
        assert_eq!(store.uploads.load(std::sync::atomic::Ordering::SeqCst), 0);

        stored_blobs.put(&store, header.as_bytes()).await.unwrap();
        stored_blobs.put(&store, header.as_bytes()).await.unwrap();
        assert_eq!(store.uploads.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(stored_blobs.0.uploading.is_empty());
    }

    /// An upload cancelled midway (its publish dropped) leaves no in-flight
    /// entry behind, and the file is not remembered as stored.
    #[tokio::test]
    async fn a_cancelled_upload_leaves_no_in_flight_entry() {
        let store = UploadCountingStore::default();
        let stored_blobs = StoredBlobs::default();
        let header = "/* testlib */\n".repeat(220_000 / 14);

        store.hang.store(true, std::sync::atomic::Ordering::SeqCst);
        let cancelled = tokio::time::timeout(
            Duration::from_millis(50),
            stored_blobs.put(&store, header.as_bytes()),
        )
        .await;
        assert!(cancelled.is_err(), "the upload should still be pending");
        assert!(stored_blobs.0.uploading.is_empty());

        store.hang.store(false, std::sync::atomic::Ordering::SeqCst);
        stored_blobs.put(&store, header.as_bytes()).await.unwrap();
        assert_eq!(store.uploads.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    fn deps(
        blob_store: Arc<dyn BlobStore>,
        operation_batches: OperationBatches,
        operation_waiters: OperationWaiters,
        evaluate_batches: crate::registry::EvaluateBatches,
    ) -> OperationHostDeps {
        OperationHostDeps {
            plugin_manager: None,
            operation_publisher: None,
            operation_batches,
            operation_waiters,
            server_id: "server-1".to_string(),
            blob_store,
            metrics: None,
            evaluate_batches,
            judgement: None,
            dispatch: None,
            worker_slots: Default::default(),
            stored_blobs: Default::default(),
        }
    }

    async fn blob_store(temp: &tempfile::TempDir) -> Arc<dyn BlobStore> {
        Arc::new(
            FilesystemBlobStore::new(temp.path().to_path_buf(), 2_000_000)
                .await
                .unwrap(),
        )
    }

    fn waiter(evaluate_case: Option<EvaluateCaseRef>) -> OperationWaiter {
        OperationWaiter::new(tokio::sync::oneshot::channel().0, evaluate_case, None)
    }

    #[tokio::test]
    async fn start_operation_batch_fails_when_mq_unavailable() {
        let temp = tempfile::tempdir().unwrap();
        let deps = deps(
            blob_store(&temp).await,
            OperationBatches::default(),
            Arc::default(),
            Default::default(),
        );

        let err = start_operation_batch("plugin".to_string(), deps, vec![])
            .await
            .unwrap_err();
        assert!(err.to_string().contains("MQ not available"));
    }

    #[tokio::test]
    async fn failed_operation_batch_cleanup_removes_batch_waiters_and_eval_refs() {
        let temp = tempfile::tempdir().unwrap();
        let operation_batches = OperationBatches::default();
        let operation_waiters: OperationWaiters = Arc::default();
        let evaluate_batches = crate::registry::EvaluateBatches::default();
        evaluate_batches.open(
            "eval-1",
            ["10".to_string()],
            crate::services::evaluate_batch::EvaluateCases::new([10]),
        );
        let correlation_ids = vec!["op-1".to_string(), "op-2".to_string()];
        operation_batches.open("batch-1", correlation_ids.clone(), correlation_ids.clone());
        for id in &correlation_ids {
            evaluate_batches.record_ops("eval-1", 10, "batch-1", vec![id.clone()]);
            operation_waiters.insert(
                id.clone(),
                waiter(Some(EvaluateCaseRef {
                    batch_id: "eval-1".into(),
                    test_case_id: 10,
                })),
            );
        }
        evaluate_batches.record_ops("eval-1", 10, "batch-0", vec!["kept".into()]);

        let deps = deps(
            blob_store(&temp).await,
            operation_batches.clone(),
            operation_waiters.clone(),
            evaluate_batches.clone(),
        );
        cleanup_failed_operation_batch(&deps, "batch-1");

        assert!(!operation_batches.contains("batch-1"));
        assert!(operation_waiters.is_empty());
        assert_eq!(evaluate_batches.operation_task_ids("eval-1"), vec!["kept"]);
    }

    #[test]
    fn cancel_operation_batch_removes_waiters() {
        let batches = OperationBatches::default();
        let waiters: OperationWaiters = Arc::default();
        batches.open(
            "batch-1",
            ["task-1".to_string()],
            vec!["task-1".to_string()],
        );
        waiters.insert("task-1".to_string(), waiter(None));

        cancel_operation_batch("plugin", &batches, &waiters, "batch-1");

        assert!(!batches.contains("batch-1"));
        assert!(waiters.get("task-1").is_none());
    }
}
