use std::collections::HashMap;
use std::time::{Duration, Instant};

use tokio::sync::Mutex;

pub const CANCEL_KEY_TTL_SECS: usize = 21_600;
/// How long a worker remembers a batch it saw cancelled, answering its other
/// tasks without asking Redis. Expired entries leave at the next check, so the
/// map holds only the batches cancelled this long.
const CANCELLED_BATCH_MEMORY: Duration = Duration::from_secs(60);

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
pub struct RedisCancelChecker {
    conn: crate::redis_conn::Conn,
    cancelled_batches: Mutex<HashMap<String, Instant>>,
}

impl RedisCancelChecker {
    pub fn new(redis_url: &str) -> Result<Self, redis::RedisError> {
        Ok(Self {
            conn: crate::redis_conn::Conn::new(
                redis::Client::open(redis_url)?,
                crate::redis_conn::COMMAND_TIMEOUT,
            ),
            cancelled_batches: Mutex::new(HashMap::new()),
        })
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
        let checker = RedisCancelChecker::new(&link.url_for(&url, port)).unwrap();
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

    #[test]
    fn cancel_keys_are_stable() {
        assert_eq!(cancel_batch_key("abc"), "broccoli:cancel:batch:abc");
        assert_eq!(cancel_op_key("xyz"), "broccoli:cancel:op:xyz");
    }
}
