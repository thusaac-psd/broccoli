use std::collections::HashMap;
use std::time::{Duration, Instant};

use tokio::sync::Mutex;

pub const CANCEL_KEY_TTL_SECS: usize = 21_600;
/// How long a worker remembers a batch it saw cancelled, answering its other
/// tasks without asking Redis. Expired entries leave at the next check, so the
/// map holds only the batches cancelled this long.
const CANCELLED_BATCH_MEMORY: Duration = Duration::from_secs(60);
/// How long an answer taken ahead is kept for its task's run.
const AHEAD_MEMORY: Duration = Duration::from_secs(600);
/// How old an answer taken ahead may be and still answer its task's run: a
/// task that waited longer for its slot (behind a long run) asks afresh, so
/// a cancel that landed meanwhile is seen.
const AHEAD_FRESH: Duration = Duration::from_secs(10);

const BULK_SET_CANCEL_KEYS_LUA: &str = r#"
for i = 1, #KEYS do
  redis.call('SET', KEYS[i], '1', 'EX', ARGV[1])
end
return #KEYS
"#;

pub fn cancel_batch_key(batch_id: &str) -> String {
    format!("broccoli:cancel:batch:{batch_id}")
}

pub fn cancel_op_key(task_id: &str) -> String {
    format!("broccoli:cancel:op:{task_id}")
}

pub async fn set_cancel_batch_key(
    client: &redis::Client,
    batch_id: &str,
) -> Result<(), redis::RedisError> {
    let mut conn = client.get_multiplexed_async_connection().await?;
    let _: () = redis::cmd("SET")
        .arg(cancel_batch_key(batch_id))
        .arg("1")
        .arg("EX")
        .arg(CANCEL_KEY_TTL_SECS)
        .query_async(&mut conn)
        .await?;
    Ok(())
}

pub async fn set_cancel_op_keys(
    client: &redis::Client,
    task_ids: &[String],
) -> Result<usize, redis::RedisError> {
    if task_ids.is_empty() {
        return Ok(0);
    }

    let mut conn = client.get_multiplexed_async_connection().await?;
    let keys = task_ids
        .iter()
        .map(|id| cancel_op_key(id))
        .collect::<Vec<_>>();
    let count: usize = redis::cmd("EVAL")
        .arg(BULK_SET_CANCEL_KEYS_LUA)
        .arg(keys.len())
        .arg(keys)
        .arg(CANCEL_KEY_TTL_SECS)
        .query_async(&mut conn)
        .await?;
    Ok(count)
}

/// Answers whether the host cancelled a task before a worker runs it, in one
/// round trip to Redis: the task's own key and its batch's, read together. A
/// cancelled batch stays cancelled, so once seen it is answered from memory.
/// A task read ahead is asked when it is read ([`Self::check_ahead`]), so its
/// run waits on no round trip: a cancel that lands while it waits runs the
/// task once more than needed, whose result nobody waits for. An answer
/// taken ahead more than ten seconds before its run is asked again.
pub struct RedisCancelChecker {
    conn: crate::redis_conn::Conn,
    cancelled_batches: Mutex<HashMap<String, Instant>>,
    /// Answers taken ahead, by task id.
    ahead: Mutex<HashMap<String, Ahead>>,
    /// How old an answer taken ahead may be ([`AHEAD_FRESH`]).
    fresh_for: Duration,
}

/// A task's cancel answer taken ahead of its run.
enum Ahead {
    /// Asked at this instant; no answer yet.
    Asking(Instant),
    /// Answered at this instant.
    Answered(bool, Instant),
}

impl Ahead {
    fn at(&self) -> Instant {
        match self {
            Self::Asking(at) | Self::Answered(_, at) => *at,
        }
    }
}

impl RedisCancelChecker {
    pub fn new(client: redis::Client) -> Self {
        Self {
            conn: crate::redis_conn::Conn::new(client, crate::redis_conn::COMMAND_TIMEOUT),
            cancelled_batches: Mutex::new(HashMap::new()),
            ahead: Mutex::new(HashMap::new()),
            fresh_for: AHEAD_FRESH,
        }
    }

    /// A checker whose answers taken ahead go stale after `fresh_for`.
    #[cfg(test)]
    fn with_fresh_for(mut self, fresh_for: Duration) -> Self {
        self.fresh_for = fresh_for;
        self
    }

    /// Ask now for a task that runs later; its [`Self::is_cancelled`] then
    /// answers from this. An answer that fails is not kept: the run asks.
    /// An answer that arrives after the task's run asked for itself is
    /// dropped, so it never answers a later delivery of the same task.
    pub async fn check_ahead(&self, batch_id: Option<&str>, task_id: &str) {
        {
            let now = Instant::now();
            let mut ahead = self.ahead.lock().await;
            // A task read ahead and never run (given back, taken over) leaves
            // its entry behind; one older than any wait for a slot is dropped.
            ahead.retain(|_, entry| now.duration_since(entry.at()) < AHEAD_MEMORY);
            ahead.insert(task_id.to_string(), Ahead::Asking(now));
        }
        let answer = self.ask(batch_id, task_id).await;
        let mut ahead = self.ahead.lock().await;
        if let Some(entry) = ahead.get_mut(task_id)
            && let Ahead::Asking(at) = *entry
        {
            match answer {
                Ok(cancelled) => *entry = Ahead::Answered(cancelled, at),
                Err(_) => {
                    ahead.remove(task_id);
                }
            }
        }
    }

    /// Drop the answer taken ahead for `task_id`: its run asks afresh.
    pub async fn forget_ahead(&self, task_id: &str) {
        self.ahead.lock().await.remove(task_id);
    }

    async fn known_cancelled(&self, batch_id: &str) -> bool {
        let now = Instant::now();
        let mut batches = self.cancelled_batches.lock().await;
        batches.retain(|_, until| *until > now);
        batches.contains_key(batch_id)
    }

    pub async fn is_cancelled(
        &self,
        batch_id: Option<&str>,
        task_id: &str,
    ) -> Result<bool, redis::RedisError> {
        if let Some(Ahead::Answered(cancelled, at)) = self.ahead.lock().await.remove(task_id)
            && at.elapsed() < self.fresh_for
        {
            return Ok(cancelled);
        }
        self.ask(batch_id, task_id).await
    }

    async fn ask(&self, batch_id: Option<&str>, task_id: &str) -> Result<bool, redis::RedisError> {
        let Some(batch_id) = batch_id else {
            let op: i64 = self
                .conn
                .run(|mut c| async move {
                    redis::cmd("EXISTS")
                        .arg(cancel_op_key(task_id))
                        .query_async(&mut c)
                        .await
                })
                .await?;
            return Ok(op > 0);
        };
        if self.known_cancelled(batch_id).await {
            return Ok(true);
        }
        let (batch, op): (i64, i64) = self
            .conn
            .run(|mut c| async move {
                redis::pipe()
                    .cmd("EXISTS")
                    .arg(cancel_batch_key(batch_id))
                    .cmd("EXISTS")
                    .arg(cancel_op_key(task_id))
                    .query_async(&mut c)
                    .await
            })
            .await?;
        if batch > 0 {
            self.cancelled_batches.lock().await.insert(
                batch_id.to_string(),
                Instant::now() + CANCELLED_BATCH_MEMORY,
            );
        }
        Ok(batch > 0 || op > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A task's cancel check is one round trip to Redis, whatever the
    /// batch's cached state: a lab worker pays it on every task.
    #[cfg(feature = "test-util")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_cancel_check_is_one_round_trip() {
        let (_redis, url) = crate::test_util::redis().await;
        let port: u16 = url.rsplit(':').next().unwrap().parse().unwrap();
        let link = crate::test_util::link::Link::start(([127, 0, 0, 1], port).into()).await;
        let checker =
            RedisCancelChecker::new(redis::Client::open(link.url_for(&url, port)).unwrap());
        // Connected, and the batch's state cached as far as it ever is.
        assert!(!checker.is_cancelled(Some("b"), "t0").await.unwrap());
        for (batch, task) in [(Some("b"), "t1"), (None, "t2"), (Some("other"), "t3")] {
            let before = link.round_trips();
            assert!(!checker.is_cancelled(batch, task).await.unwrap());
            assert_eq!(link.round_trips() - before, 1, "{batch:?} {task}");
        }

        let client = redis::Client::open(url.as_str()).unwrap();
        set_cancel_op_keys(&client, &["t4".into()]).await.unwrap();
        assert!(checker.is_cancelled(Some("b"), "t4").await.unwrap());
        set_cancel_batch_key(&client, "b").await.unwrap();
        let before = link.round_trips();
        assert!(checker.is_cancelled(Some("b"), "t5").await.unwrap());
        assert!(link.round_trips() - before <= 1);
    }

    /// A task read ahead is asked once, when read; its run waits on nothing.
    #[cfg(feature = "test-util")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_task_checked_ahead_runs_without_a_round_trip() {
        let (_redis, url) = crate::test_util::redis().await;
        let port: u16 = url.rsplit(':').next().unwrap().parse().unwrap();
        let link = crate::test_util::link::Link::start(([127, 0, 0, 1], port).into()).await;
        let checker =
            RedisCancelChecker::new(redis::Client::open(link.url_for(&url, port)).unwrap());
        let client = redis::Client::open(url.as_str()).unwrap();
        set_cancel_op_keys(&client, &["gone".into()]).await.unwrap();
        checker.check_ahead(Some("b"), "kept").await;
        checker.check_ahead(Some("b"), "gone").await;
        let before = link.round_trips();
        assert!(!checker.is_cancelled(Some("b"), "kept").await.unwrap());
        assert!(checker.is_cancelled(Some("b"), "gone").await.unwrap());
        assert_eq!(link.round_trips(), before, "answered from the reads ahead");
        // An answer serves one run; a later ask goes to Redis.
        assert!(checker.is_cancelled(Some("b"), "gone").await.unwrap());
        assert_eq!(link.round_trips() - before, 1);
    }

    /// A task that waited for its slot longer than an answer stays fresh asks
    /// again, and sees a cancel that landed while it waited.
    #[cfg(feature = "test-util")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stale_answer_ahead_is_asked_again() {
        let (_redis, url) = crate::test_util::redis().await;
        let client = redis::Client::open(url.as_str()).unwrap();
        let checker = RedisCancelChecker::new(client.clone()).with_fresh_for(Duration::ZERO);
        checker.check_ahead(Some("b"), "waited").await;
        set_cancel_op_keys(&client, &["waited".into()])
            .await
            .unwrap();
        assert!(checker.is_cancelled(Some("b"), "waited").await.unwrap());
    }

    /// A run that asked for itself while its answer ahead was in flight is
    /// not answered by that late answer the next time the task runs.
    #[cfg(feature = "test-util")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_answer_ahead_that_lands_after_its_run_asked_is_dropped() {
        let (_redis, url) = crate::test_util::redis().await;
        let port: u16 = url.rsplit(':').next().unwrap().parse().unwrap();
        let link = crate::test_util::link::Link::start(([127, 0, 0, 1], port).into()).await;
        link.set_one_way_delay(Duration::from_millis(40));
        let checker = std::sync::Arc::new(RedisCancelChecker::new(
            redis::Client::open(link.url_for(&url, port)).unwrap(),
        ));
        // Connected first, so the race below is between the two asks alone.
        assert!(!checker.is_cancelled(None, "warm").await.unwrap());
        let ahead = tokio::spawn({
            let checker = checker.clone();
            async move { checker.check_ahead(Some("b"), "t").await }
        });
        // The run starts before the answer ahead lands and asks for itself.
        while !checker.ahead.lock().await.contains_key("t") {
            tokio::task::yield_now().await;
        }
        assert!(!checker.is_cancelled(Some("b"), "t").await.unwrap());
        ahead.await.unwrap();
        assert!(
            !checker.ahead.lock().await.contains_key("t"),
            "the late answer is not kept"
        );
    }

    #[test]
    fn cancel_keys_are_stable() {
        assert_eq!(cancel_batch_key("abc"), "broccoli:cancel:batch:abc");
        assert_eq!(cancel_op_key("xyz"), "broccoli:cancel:op:xyz");
    }
}
