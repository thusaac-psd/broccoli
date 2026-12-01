use common::worker::*;
use std::collections::HashMap;
use std::sync::Arc;

use crate::error::WorkerError;
use crate::models::operation::file_cacher::{Deterministic, InputMissing};

/// Runs tasks on the executor registered under each task's `executor_name`.
/// The executors are fixed at construction.
pub struct Worker {
    executors: HashMap<String, Arc<dyn Executor>>,
}

impl Worker {
    pub fn new(executors: impl IntoIterator<Item = (String, Arc<dyn Executor>)>) -> Self {
        Self {
            executors: executors.into_iter().collect(),
        }
    }

    /// Start fetching what `task` will read (see [`Executor::prefetch`]).
    pub fn prefetch(&self, task: &Task) {
        if let Some(executor) = self.executors.get(&task.executor_name)
            && executor.if_accept(&task.task_type)
        {
            executor.prefetch(task);
        }
    }

    pub async fn execute_task(&self, task: Task) -> Result<TaskResult, WorkerError> {
        let executor = self.executors.get(&task.executor_name).cloned();

        let result = if let Some(executor) = executor {
            if !executor.if_accept(&task.task_type) {
                return Err(WorkerError::External(format!(
                    "Executor '{}' does not accept task type '{}'",
                    task.executor_name, task.task_type
                )));
            }
            match executor.execute(task.clone()).await {
                Ok(result) => result,
                Err(e) => {
                    let error_msg = format!("{e:#}");
                    // A store can answer that it lacks a blob it is still
                    // receiving (a lagging replica, a negative cache), so a
                    // missing input is retried like any failure, and stands
                    // only once the retries are spent.
                    if e.downcast_ref::<InputMissing>().is_some() {
                        return Err(WorkerError::Fault {
                            fault: OperationFault::InputMissing,
                            message: error_msg,
                        });
                    }
                    if e.downcast_ref::<Deterministic>().is_none() {
                        // Transient infra/IO failure (cold blob fetch under load,
                        // interrupted stream, sandbox hiccup). Return an error so the
                        // consumer's RetryTracker retries with backoff; only after
                        // retries are exhausted does it become a terminal failure.
                        // A failure every attempt would repeat falls through to
                        // success=false.
                        return Err(WorkerError::External(error_msg));
                    }
                    TaskResult {
                        task_id: task.id,
                        success: false,
                        output: serde_json::json!({ "error": error_msg }),
                        error: Some(error_msg),
                        task_type: None,
                        operation: None,
                        worker_id: None,
                        fault: None,
                    }
                }
            }
        } else {
            let error_msg = format!("No executor found for '{}'", task.executor_name);
            return Ok(TaskResult {
                task_id: task.id,
                success: false,
                output: serde_json::json!({ "error": &error_msg }),
                error: Some(error_msg),
                task_type: None,
                operation: None,
                worker_id: None,
                fault: None,
            });
        };

        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;

    struct Failing(fn() -> anyhow::Error);

    #[async_trait]
    impl Executor for Failing {
        fn if_accept(&self, _task_type: &str) -> bool {
            true
        }

        async fn execute(&self, _task: Task) -> anyhow::Result<TaskResult> {
            Err((self.0)())
        }
    }

    async fn run(error: fn() -> anyhow::Error) -> Result<TaskResult, WorkerError> {
        let worker = Worker::new([(
            "operation".to_string(),
            Arc::new(Failing(error)) as Arc<dyn Executor>,
        )]);
        worker
            .execute_task(Task {
                id: "t".into(),
                task_type: "operation".into(),
                executor_name: "operation".into(),
                payload: serde_json::json!({}),
                reply_to: "s".into(),
                operation_batch_id: None,
                trace_context: None,
                judgement: None,
            })
            .await
    }

    /// A failure every attempt would repeat is a failed result at once, by
    /// its type wherever it sits in the cause chain; anything else is an
    /// error the consumer retries.
    #[tokio::test]
    async fn only_a_deterministic_failure_is_reported_without_a_retry() {
        let reported = run(|| {
            anyhow::Error::new(Deterministic("blob over its size limit".into()))
                .context("Failed to load environment files")
        })
        .await
        .expect("a result, not an error");
        assert!(!reported.success);
        assert!(reported.error.unwrap().contains("blob over its size limit"));

        let retried =
            run(|| anyhow::anyhow!("connection reset").context("Failed to create sandbox"))
                .await
                .expect_err("an error the consumer retries");
        assert!(
            retried.to_string().contains("connection reset"),
            "{retried}"
        );
    }
}
