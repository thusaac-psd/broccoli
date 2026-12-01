//! Whether a judged program's run is being timed on this machine now.
//!
//! Worker concurrency stays 1 so every submission is judged on the same
//! machine. Work the worker does beside a run, such as fetching the next
//! task's test data ahead of it, would load the run's CPU, disk and page
//! cache, so that work waits here: while a run is timed, only network waits
//! (a request in flight, bytes arriving into the socket's buffer) go on, and
//! the copying to disk and hashing that follow happen between runs.

use std::sync::Arc;

use tokio::sync::watch;

/// How many runs are timed now. Cheap to clone; clones share the count.
#[derive(Clone)]
pub struct TimedRuns(Arc<watch::Sender<usize>>);

impl Default for TimedRuns {
    fn default() -> Self {
        Self(Arc::new(watch::Sender::new(0)))
    }
}

impl TimedRuns {
    /// A run is timed until the returned guard drops.
    pub fn timed(&self) -> TimedRun {
        self.0.send_modify(|n| *n += 1);
        TimedRun(self.clone())
    }

    /// Complete once no run is timed.
    pub async fn quiet(&self) {
        let mut runs = self.0.subscribe();
        // The sender lives as long as `self`, so the wait cannot fail.
        let _ = runs.wait_for(|n| *n == 0).await;
    }

    /// Whether no run is timed now.
    pub fn is_quiet(&self) -> bool {
        *self.0.borrow() == 0
    }
}

/// One timed run; dropping it ends it.
pub struct TimedRun(TimedRuns);

impl Drop for TimedRun {
    fn drop(&mut self) {
        self.0.0.send_modify(|n| *n = n.saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn quiet_waits_for_every_timed_run_to_end() {
        let runs = TimedRuns::default();
        assert!(runs.is_quiet());
        let (a, b) = (runs.timed(), runs.timed());
        let waiting = tokio::spawn({
            let runs = runs.clone();
            async move { runs.quiet().await }
        });
        tokio::task::yield_now().await;
        drop(a);
        tokio::task::yield_now().await;
        assert!(!waiting.is_finished(), "one run is still timed");
        drop(b);
        waiting.await.unwrap();
        assert!(runs.is_quiet());
    }
}
