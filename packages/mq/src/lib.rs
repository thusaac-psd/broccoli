//! Broccoli's message queue on Redis Streams.
//!
//! Three flows and nothing else: operation tasks from servers to workers
//! ([`Mq::publish_task`], [`Mq::task_consumer`]), replies from a worker to the
//! one server waiting for them ([`Mq::publish_reply`], [`Mq::reply_inbox`]),
//! and dead letters from either to the servers that record them
//! ([`GroupConsumer::dead_letter`], [`Mq::publish_dead_letter`],
//! [`Mq::dead_letter_consumer`]). The design, with its tradeoffs, is in the
//! "Message queue" internals page of the docs site.

pub mod acl;
mod error;
mod group;
mod keys;
mod reply;
mod scripts;

use std::sync::Arc;

use common::DlqEnvelope;
use common::liveness::NodeRole;
use common::worker::{Task, TaskReply};

pub use error::MqError;
pub use group::{
    Attempts, BLOCK, CLAIM_IDLE, DecodeError, Delivery, EntryRef, GroupConsumer, GroupReader,
    MAX_DELIVERIES, REFRESH_INTERVAL, Settled,
};
pub use keys::{SERVERS_GROUP, StreamRole, Topology, WORKERS_GROUP};
pub use reply::{REPLY_BATCH, ReadMark, ReplyInbox};

use common::redis_conn::{COMMAND_TIMEOUT, Conn};

/// Oldest Redis major version the queue runs on.
pub const MIN_REDIS_MAJOR: u32 = 7;

/// `redis_version` from an `INFO server` reply.
fn redis_version(info: &str) -> Option<&str> {
    info.lines()
        .find_map(|line| line.strip_prefix("redis_version:"))
        .map(str::trim)
}

/// Entries one drain step moves out of a private stream nobody reads.
const DRAIN_BATCH: usize = 64;

/// Where a published task went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// The shared stream: any worker may run it.
    Shared,
    /// The pinned worker's private stream.
    Pinned,
}

/// How long a server's reply stream outlives its last renewal. Much longer
/// than the liveness TTL, so a server that stalls (or loses Redis) for a while
/// keeps its unread replies, while a dead server's stream still expires.
pub const REPLY_STREAM_TTL: std::time::Duration = std::time::Duration::from_secs(600);

/// How long a server's outstanding ledger outlives the last publish or check
/// that touched it, so a dead server's ledger expires with its reply stream.
pub const OUTSTANDING_TTL: std::time::Duration = REPLY_STREAM_TTL;

/// Age past which a ledger entry is dropped: longer than any operation waits
/// for its result. Only a task settled without a reply (the host cancelled
/// it) stays in the ledger that long.
pub const OUTSTANDING_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(2 * 60 * 60);

/// Task ids one [`Mq::check_outstanding`] round trip checks.
pub const CHECK_CHUNK: usize = 1024;

/// What [`Mq::check_outstanding`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outstanding {
    /// The checked task ids the ledger no longer holds.
    pub missing: Vec<String>,
    /// The id of the reply stream's last entry when the ledger was read;
    /// `None` when it had none. Every reply for a missing task that its
    /// server has not read yet is at or before it.
    pub replies_through: Option<String>,
}

/// Approximate cap on a reply stream's length. A server reads its replies as
/// they arrive, so only a stuck or dead server's stream gets near it; the cap
/// keeps that stream from filling Redis (and stopping every write under
/// `noeviction`) while it waits to expire.
pub const REPLY_STREAM_MAXLEN: u64 = 100_000;

/// Approximate cap on the dead-letter stream's length, so a long database
/// outage cannot fill Redis. Past it the oldest unrecorded dead letters go.
pub const DEAD_LETTER_MAXLEN: u64 = 100_000;

/// What happened to a published reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyOutcome {
    Delivered,
    /// The server's reply stream is gone: the server is gone, or lost the
    /// stream and failed every waiter. Nobody is waiting for this reply.
    ServerGone,
}

/// Length and pending count of one stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamDepth {
    pub key: String,
    /// Entries no consumer has taken yet.
    pub unread: u64,
    /// Entries a consumer holds and has not acknowledged (the PEL).
    pub pending: u64,
}

/// A handle on the queue. Cheap to clone; every clone shares one connection.
#[derive(Clone)]
pub struct Mq {
    conn: Arc<Conn>,
    topology: Topology,
}

impl Mq {
    /// Connect to `url` and check that Redis answers and is at least
    /// [`MIN_REDIS_MAJOR`]. `base` is `mq.operation_queue_name`, the prefix of
    /// every key.
    pub async fn connect(url: &str, base: &str) -> Result<Self, MqError> {
        let mq = Self::lazy(url, base)?;
        let info: String = mq
            .conn
            .run(|mut c| async move { redis::cmd("INFO").arg("server").query_async(&mut c).await })
            .await?;
        let found = redis_version(&info).unwrap_or("unknown").to_string();
        let major = found.split('.').next().and_then(|m| m.parse::<u32>().ok());
        if major.is_none_or(|m| m < MIN_REDIS_MAJOR) {
            return Err(MqError::RedisTooOld { found });
        }
        let t = &mq.topology;
        mq.check_key_types(&[
            (t.shared(), "stream"),
            (t.dead_letter(), "stream"),
            (t.pinned_set(), "set"),
        ])
        .await?;
        Ok(mq)
    }

    /// A handle on `url` that connects on first use, with none of
    /// [`Self::connect`]'s checks. For tests that need a queue handle but
    /// never reach Redis.
    pub fn lazy(url: &str, base: &str) -> Result<Self, MqError> {
        let client = redis::Client::open(url)?;
        Ok(Self {
            conn: Arc::new(Conn::new(client, COMMAND_TIMEOUT)),
            topology: Topology::new(base),
        })
    }

    pub fn topology(&self) -> &Topology {
        &self.topology
    }

    /// Whether Redis is reachable now. Costs no round trip while it is up (the
    /// last command answered) and one `PING` while it is down, so work that
    /// needs the queue can poll this before it starts (see
    /// [`common::redis_conn::Conn::check_reachable`]).
    pub async fn check_reachable(&self) -> bool {
        self.conn.check_reachable().await
    }

    /// Count an event in fixed window `window` of length `length` and return
    /// how many the window holds now, this one included, and how long until
    /// it closes. The window and its clock live in Redis, so every node
    /// sharing the queue shares the count, whatever their clocks say. One
    /// round trip.
    pub async fn count_in_window(
        &self,
        window: &str,
        length: std::time::Duration,
    ) -> Result<(u64, std::time::Duration), MqError> {
        let key = self.topology.window_counter(window);
        let length_ms = u64::try_from(length.as_millis()).unwrap_or(u64::MAX).max(1);
        let (count, left_ms): (u64, u64) = self
            .conn
            .run(|mut c| async move {
                scripts::COUNT_IN_WINDOW
                    .key(key)
                    .arg(length_ms)
                    .invoke_async(&mut c)
                    .await
            })
            .await?;
        Ok((count, std::time::Duration::from_millis(left_ms)))
    }

    /// Apply `op` to sliding-log quota `log`: at most `limit` events in any
    /// span of `window`, on the Redis clock, so every node sharing the queue
    /// shares the log whatever their clocks say. Returns whether it was
    /// admitted, and when refused, how long until the oldest event leaves the
    /// window. One round trip.
    pub async fn sliding_log(
        &self,
        log: &str,
        limit: u64,
        window: std::time::Duration,
        op: LogOp,
    ) -> Result<LogAnswer, MqError> {
        let key = self.topology.sliding_log(log);
        let window_us = u64::try_from(window.as_micros()).unwrap_or(u64::MAX).max(1);
        let op = match op {
            LogOp::Check => "check",
            LogOp::Count => "count",
            LogOp::Clear => "clear",
        };
        let nonce: u64 = rand::random();
        let (admitted, wait_us): (u8, i64) = self
            .conn
            .run(|mut c| async move {
                scripts::SLIDING_LOG
                    .key(key)
                    .arg(limit)
                    .arg(window_us)
                    .arg(op)
                    .arg(nonce)
                    .invoke_async(&mut c)
                    .await
            })
            .await?;
        Ok(if admitted == 1 {
            LogAnswer::Admitted
        } else {
            LogAnswer::Full {
                wait: std::time::Duration::from_micros(wait_us.max(0) as u64),
            }
        })
    }

    /// Send a `PING`, for health checks.
    pub async fn ping(&self) -> Result<(), MqError> {
        self.conn
            .run(|mut c| async move { redis::cmd("PING").query_async::<()>(&mut c).await })
            .await?;
        Ok(())
    }

    /// Check that each key is missing or of its expected type (`TYPE`), so a
    /// foreign key under the queue's name fails boot with its name instead of
    /// failing every command with `WRONGTYPE`.
    pub async fn check_key_types(&self, keys: &[(String, &'static str)]) -> Result<(), MqError> {
        let types: Vec<String> = self
            .conn
            .run(|mut c| async move {
                let mut pipe = redis::pipe();
                for (key, _) in keys {
                    pipe.cmd("TYPE").arg(key);
                }
                pipe.query_async(&mut c).await
            })
            .await?;
        for ((key, expected), found) in keys.iter().zip(types) {
            if found != "none" && found != *expected {
                return Err(MqError::WrongKeyType {
                    key: key.clone(),
                    expected,
                    found,
                });
            }
        }
        Ok(())
    }

    /// Publish an operation task: to `pin`'s private stream when that worker
    /// is live and takes work (`common::worker::Intake`), else to the shared
    /// stream. The task is recorded in its
    /// server's outstanding ledger (`task.reply_to`) in the same step.
    pub async fn publish_task(&self, task: &Task, pin: Option<&str>) -> Result<Route, MqError> {
        let payload = serde_json::to_string(task)?;
        let t = &self.topology;
        let ledger = t.outstanding(&task.reply_to);
        let ttl = OUTSTANDING_TTL.as_millis() as u64;
        let pinned: bool = match pin {
            None => {
                self.conn
                    .run(|mut c| async move {
                        scripts::PUBLISH_SHARED
                            .key(&ledger)
                            .key(t.shared())
                            .arg(&task.id)
                            .arg(ttl)
                            .arg(&payload)
                            .invoke_async::<()>(&mut c)
                            .await
                    })
                    .await?;
                false
            }
            Some(worker_id) => {
                self.conn
                    .run(|mut c| async move {
                        scripts::PUBLISH_PINNED
                            .key(&ledger)
                            .key(NodeRole::Worker.key(t.namespace(), worker_id))
                            .key(t.private(worker_id))
                            .key(t.shared())
                            .key(t.pinned_set())
                            .arg(&task.id)
                            .arg(ttl)
                            .arg(&payload)
                            .arg(worker_id)
                            .invoke_async(&mut c)
                            .await
                    })
                    .await?
            }
        };
        Ok(if pinned { Route::Pinned } else { Route::Shared })
    }

    /// Publish a reply to server `server_id`. A completed task leaves the
    /// server's outstanding ledger in the same step.
    pub async fn publish_reply(
        &self,
        server_id: &str,
        reply: &TaskReply,
    ) -> Result<ReplyOutcome, MqError> {
        let payload = serde_json::to_string(reply)?;
        let completed = match reply {
            TaskReply::Completed { result } => result.task_id.as_str(),
            TaskReply::Started { .. } => "",
        };
        let code: i64 = self
            .conn
            .run(|mut c| async move {
                scripts::PUBLISH_REPLY
                    .key(self.topology.reply(server_id))
                    .key(self.topology.outstanding(server_id))
                    .arg(&payload)
                    .arg(REPLY_STREAM_MAXLEN)
                    .arg(completed)
                    .invoke_async(&mut c)
                    .await
            })
            .await?;
        Ok(if code == 1 {
            ReplyOutcome::Delivered
        } else {
            ReplyOutcome::ServerGone
        })
    }

    /// Which of `task_ids`, operations server `server_id` published and has
    /// no reply for, the queue no longer holds. A task leaves the ledger only
    /// with its completed reply, so a missing one either has its reply in the
    /// reply stream at or before [`Outstanding::replies_through`], or was lost
    /// with a Redis that restarted without it. Ids are checked
    /// [`CHECK_CHUNK`] per round trip.
    pub async fn check_outstanding(
        &self,
        server_id: &str,
        task_ids: &[String],
    ) -> Result<Outstanding, MqError> {
        let ledger = self.topology.outstanding(server_id);
        let reply = self.topology.reply(server_id);
        let mut out = Outstanding::default();
        // One round trip even with nothing to check: it keeps the ledger and
        // shows whether Redis answers.
        let mut chunks: Vec<&[String]> = task_ids.chunks(CHECK_CHUNK).collect();
        if chunks.is_empty() {
            chunks.push(&[]);
        }
        for chunk in chunks {
            let (ledger, reply) = (&ledger, &reply);
            let (missing, last): (Vec<String>, Option<String>) = self
                .conn
                .run(|mut c| async move {
                    scripts::CHECK_OUTSTANDING
                        .key(ledger)
                        .key(reply)
                        .arg(OUTSTANDING_TTL.as_millis() as u64)
                        .arg(OUTSTANDING_MAX_AGE.as_millis() as u64)
                        .arg(chunk)
                        .invoke_async(&mut c)
                        .await
                })
                .await?;
            out.missing.extend(missing);
            out.replies_through = last;
        }
        Ok(out)
    }

    /// Publish a dead letter that has no source entry (a server-side timeout).
    pub async fn publish_dead_letter(&self, envelope: &DlqEnvelope) -> Result<(), MqError> {
        let payload = serde_json::to_string(envelope)?;
        let key = self.topology.dead_letter();
        self.conn
            .run(|mut c| async move {
                redis::cmd("XADD")
                    .arg(&key)
                    .arg("MAXLEN")
                    .arg("~")
                    .arg(DEAD_LETTER_MAXLEN)
                    .arg("*")
                    .arg("p")
                    .arg(&payload)
                    .query_async::<String>(&mut c)
                    .await
            })
            .await?;
        Ok(())
    }

    /// The reply stream of server `server_id`. The server's node claim must
    /// own [`Topology::reply`], with [`REPLY_STREAM_TTL`], for it to exist.
    pub fn reply_inbox(&self, server_id: &str) -> ReplyInbox {
        ReplyInbox::new(self.conn.client().clone(), self.topology.reply(server_id))
    }

    /// Worker `worker_id`'s consumer of its private stream and the shared
    /// stream, private first.
    pub fn task_consumer(&self, worker_id: &str) -> GroupConsumer<Task> {
        GroupConsumer::new(
            Arc::clone(&self.conn),
            vec![self.topology.private(worker_id), self.topology.shared()],
            WORKERS_GROUP,
            worker_id,
            self.topology.dead_letter(),
            Attempts::Starts,
        )
    }

    /// Server `server_id`'s consumer of the dead-letter stream.
    pub fn dead_letter_consumer(&self, server_id: &str) -> GroupConsumer<DlqEnvelope> {
        GroupConsumer::new(
            Arc::clone(&self.conn),
            vec![self.topology.dead_letter()],
            SERVERS_GROUP,
            server_id,
            self.topology.dead_letter(),
            Attempts::Deliveries,
        )
    }

    /// Workers that may have a private stream (live, or dead or refusing work
    /// and not drained yet).
    pub async fn pinned_workers(&self) -> Result<Vec<String>, MqError> {
        let pinned_set = self.topology.pinned_set();
        Ok(self
            .conn
            .run(|mut c| async move {
                redis::cmd("SMEMBERS")
                    .arg(&pinned_set)
                    .query_async(&mut c)
                    .await
            })
            .await?)
    }

    /// Move the private streams nobody reads to the shared stream: those of
    /// dead workers, and of live workers that take no work
    /// (`common::worker::Intake::Refusing`), less the entries such a worker
    /// still holds (refreshed within [`crate::CLAIM_IDLE`]). Streams of
    /// workers that take work are left alone. Returns the entries moved.
    pub async fn drain_unread_private_streams(&self) -> Result<usize, MqError> {
        let t = &self.topology;
        let owners = self.pinned_workers().await?;
        let mut moved = 0;
        for worker_id in &owners {
            loop {
                let n: i64 = self
                    .conn
                    .run(|mut c| async move {
                        scripts::DRAIN_PRIVATE
                            .key(NodeRole::Worker.key(t.namespace(), worker_id))
                            .key(t.private(worker_id))
                            .key(t.shared())
                            .key(t.pinned_set())
                            .key(t.dead_letter())
                            .key(crate::keys::started(&t.private(worker_id)))
                            .arg(worker_id)
                            .arg(WORKERS_GROUP)
                            .arg(DRAIN_BATCH)
                            .arg(DEAD_LETTER_MAXLEN)
                            .arg(crate::group::CLAIM_IDLE.as_millis() as u64)
                            .invoke_async(&mut c)
                            .await
                    })
                    .await?;
                let n = usize::try_from(n).unwrap_or(0);
                moved += n;
                if n < DRAIN_BATCH {
                    break;
                }
            }
        }
        Ok(moved)
    }

    /// Depth of each stream in `keys`, in one round trip. Pending counts are
    /// those of the stream's consumer group (none for a reply stream).
    pub async fn depths(&self, keys: &[String]) -> Result<Vec<StreamDepth>, MqError> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        let counts: Vec<(u64, u64)> = self
            .conn
            .run(|mut c| async move {
                let mut invocation = scripts::DEPTHS.prepare_invoke();
                for key in keys {
                    invocation.key(key);
                }
                invocation
                    .arg(WORKERS_GROUP)
                    .arg(SERVERS_GROUP)
                    .invoke_async(&mut c)
                    .await
            })
            .await?;
        Ok(keys
            .iter()
            .zip(counts)
            .map(|(key, (len, pending))| StreamDepth {
                key: key.clone(),
                unread: len.saturating_sub(pending),
                pending,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::redis_version;

    #[test]
    fn redis_version_is_read_from_info_server() {
        let info = "# Server\r\nredis_version:7.4.12\r\nredis_mode:standalone\r\n";
        assert_eq!(redis_version(info), Some("7.4.12"));
        assert_eq!(redis_version("# Server\r\n"), None);
    }
}

/// What [`Mq::sliding_log`] does to a log once it has dropped the events
/// older than the window. Each refuses while the log is full.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogOp {
    /// Change nothing.
    Check,
    /// Record one event.
    Count,
    /// Forget every event.
    Clear,
}

/// The answer of [`Mq::sliding_log`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogAnswer {
    Admitted,
    /// The log holds its limit; `wait` is how long until its oldest event
    /// leaves the window.
    Full {
        wait: std::time::Duration,
    },
}
