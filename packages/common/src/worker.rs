use anyhow::Result;
use async_trait::async_trait;
use broccoli_api_types::error::HostCode;
use chrono::Utc;
use serde::{Deserialize, Serialize};

/// An operation task as it travels from a server to a worker.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub task_type: String,
    pub executor_name: String,
    pub payload: serde_json::Value,
    /// Id of the server waiting for the replies; the queue derives its reply
    /// stream from it.
    pub reply_to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation_batch_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace_context: Option<String>,
    /// The judgement this task runs for, when it runs for one: a dead letter
    /// of the task is filed under its submission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judgement: Option<JudgementRef>,
}

/// One judgement of one submission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct JudgementRef {
    pub submission_id: i32,
    pub judgement_id: i32,
}

/// The payload a worker writes into its liveness key (see
/// [`crate::liveness`]) and the server reads for the system dashboard and
/// capacity planning.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeartbeatPayload {
    pub id: String,
    pub started_at: chrono::DateTime<Utc>,
    pub last_seen: chrono::DateTime<Utc>,
    pub in_flight: u32,
    pub max_concurrency: Option<u32>,
    pub fairness_mode: String,
    pub sandbox_backend: String,
    pub version: String,
    pub hostname: Option<String>,
    pub ip_addresses: Vec<String>,
    pub os: Option<String>,
    pub arch: Option<String>,
    pub cpu_count: Option<u32>,
    pub pid: Option<u32>,
    /// Whether the worker takes work, as of this heartbeat.
    pub intake: Intake,
    /// Postgres connections this worker's pool may hold: none unless its
    /// blobs are in the database. Servers leave these out of their own share
    /// of `max_connections`.
    pub database_connections: u32,
}

/// Whether a worker takes work. Every reader of the fleet reads this one
/// decision: the claim gate and fan-out ([`HeartbeatPayload::accepts_work`]),
/// pin validation, the system overview, and the queue's scripts that route a
/// pinned task and drain a private stream (they read `intake.state` from the
/// liveness key, see `mq`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Intake {
    /// The worker has every platform tool and reads tasks.
    Accepting,
    /// The worker lacks platform tools: it stays live and reads no task, not
    /// even one pinned to it, until it has them.
    Refusing { missing_platform_tools: Vec<String> },
}

impl Intake {
    /// The intake of a worker missing `missing_platform_tools`: it takes work
    /// only when it misses none.
    pub fn from_missing(missing_platform_tools: Vec<String>) -> Self {
        if missing_platform_tools.is_empty() {
            Self::Accepting
        } else {
            Self::Refusing {
                missing_platform_tools,
            }
        }
    }

    /// The platform tools the worker lacks; empty while it accepts work.
    pub fn missing_platform_tools(&self) -> &[String] {
        match self {
            Self::Accepting => &[],
            Self::Refusing {
                missing_platform_tools,
            } => missing_platform_tools,
        }
    }
}

impl HeartbeatPayload {
    /// Whether the worker takes work (see [`Intake`]).
    pub fn accepts_work(&self) -> bool {
        matches!(self.intake, Intake::Accepting)
    }

    /// What a server's view of the fleet's capacity reads from this
    /// heartbeat: whether the worker takes work and how many task slots it
    /// has. A worker announces every change of it (see
    /// [`crate::node_identity::NodeClaim::announce_changes`]).
    pub fn capacity(&self) -> (bool, Option<u32>) {
        (self.accepts_work(), self.max_concurrency)
    }
}

/// Why an operation failed when its programs did not decide it: the platform
/// lost it, or an input it names does not exist. The server's system-error
/// retry decides the judgement it ends by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OperationFault {
    /// The server could not publish the operation: the queue did not answer.
    QueueUnreachable,
    /// The queue lost the operation or its reply.
    OperationLost,
    /// The worker that took the operation lacks a platform tool it needs.
    PlatformToolMissing,
    /// No live worker takes work (each lacks a platform tool), so nothing can
    /// run the operation; the server fails it instead of leaving it at a
    /// queue no worker reads.
    NoCapableWorker,
    /// A blob the operation names is not in the store, so no attempt can
    /// run it.
    InputMissing,
}

impl OperationFault {
    /// Every fault, beside the definition so a new one is listed with it.
    pub const ALL: [OperationFault; 5] = [
        Self::QueueUnreachable,
        Self::OperationLost,
        Self::PlatformToolMissing,
        Self::NoCapableWorker,
        Self::InputMissing,
    ];

    /// The error code a judgement this fault ends carries.
    pub fn code(self) -> HostCode {
        match self {
            Self::QueueUnreachable => HostCode::QueueUnreachable,
            Self::OperationLost => HostCode::OperationLost,
            Self::PlatformToolMissing => HostCode::PlatformToolMissing,
            Self::NoCapableWorker => HostCode::NoCapableWorker,
            Self::InputMissing => HostCode::InputMissing,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskResult {
    pub task_id: String,
    pub success: bool,
    pub output: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_id: Option<String>,
    /// Set when the operation failed for the platform, not the job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fault: Option<OperationFault>,
}

impl TaskResult {
    pub fn attach_worker_metadata(&mut self, task: &Task, worker_id: &str) {
        self.task_type = Some(task.task_type.clone());
        self.operation = Some(task.executor_name.clone());
        self.worker_id = Some(worker_id.to_string());
    }
}

/// Sent when a worker starts executing an operation task. The server times
/// the start by its own clock on receipt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskStartedNotification {
    pub task_id: String,
}

/// What a worker tells the waiting server about a task.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TaskReply {
    Started {
        #[serde(flatten)]
        notification: TaskStartedNotification,
    },
    Completed {
        result: TaskResult,
    },
}

// `async_trait` marks each method `#[must_use]` on top of its boxed future.
#[allow(clippy::double_must_use)]
#[async_trait]
pub trait Executor: Send + Sync {
    fn if_accept(&self, _task_type: &str) -> bool;
    /// A task waits to run: start, without waiting for it, fetching what it
    /// will read, so its run finds it local.
    fn prefetch(&self, _task: &Task) {}
    async fn execute(&self, task: Task) -> Result<TaskResult>;
}

/// Tasks a worker reads beyond its free slots. One is enough to have the
/// next task in hand when a slot frees; more would hold work another idle
/// worker could start. Servers keep enough test cases outstanding to fill it
/// (`TEST_CASES_PER_WORKER_SLOT` in the server's fan-out).
pub const READ_AHEAD: usize = 1;

/// Database connections a worker with `max_concurrency` sandbox slots and its
/// blobs in the database holds: one per slot plus two for the contest cache
/// warming that runs beside judging.
pub fn database_connections(max_concurrency: u32) -> u32 {
    max_concurrency.saturating_add(2)
}

#[cfg(test)]
mod reply_tests {
    use super::{TaskReply, TaskResult, TaskStartedNotification};

    #[test]
    fn task_reply_serializes_started_notification() {
        let reply = TaskReply::Started {
            notification: TaskStartedNotification {
                task_id: "op-1".to_string(),
            },
        };

        assert_eq!(
            serde_json::to_value(reply).unwrap(),
            serde_json::json!({
                "type": "started",
                "task_id": "op-1"
            })
        );
    }

    #[test]
    fn task_reply_serializes_completed_result() {
        let reply = TaskReply::Completed {
            result: TaskResult {
                task_id: "op-1".to_string(),
                success: true,
                output: serde_json::json!({ "ok": true }),
                error: None,
                task_type: None,
                operation: None,
                worker_id: None,
                fault: None,
            },
        };

        assert_eq!(
            serde_json::to_value(reply).unwrap(),
            serde_json::json!({
                "type": "completed",
                "result": {
                    "task_id": "op-1",
                    "success": true,
                    "output": { "ok": true }
                }
            })
        );
    }

    #[test]
    fn task_result_metadata_serializes_when_present() {
        let result = TaskResult {
            task_id: "op-1".to_string(),
            success: true,
            output: serde_json::json!({ "ok": true }),
            error: None,
            task_type: Some("operation".to_string()),
            operation: Some("operation".to_string()),
            worker_id: Some("worker-a".to_string()),
            fault: None,
        };

        assert_eq!(
            serde_json::to_value(result).unwrap(),
            serde_json::json!({
                "task_id": "op-1",
                "success": true,
                "output": { "ok": true },
                "task_type": "operation",
                "operation": "operation",
                "worker_id": "worker-a"
            })
        );
    }
}
