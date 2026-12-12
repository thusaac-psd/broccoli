//! A node's recent log, kept in memory and read on demand.
//!
//! Every server and worker keeps the last lines it logged ([`LINES`] lines,
//! at most [`BYTES`] bytes) in a ring in its own memory, as its own log
//! filter lets them through. Nothing leaves the process until an
//! administrator asks: the server they ask PUBLISHes a [`LogQuery`] on the
//! node's own channel ([`channel`]); the node answers once, into a reply key
//! that expires ([`reply_key`], [`REPLY_TTL_SECS`]). A node that is not
//! listening costs the asker nothing: the publish reaches no subscriber and
//! it answers so at once.
//!
//! The cost while nobody reads is one more formatting of each line the node
//! logs anyway, and one idle subscription per node.

use std::collections::VecDeque;
use std::io;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use futures::StreamExt;
use serde::{Deserialize, Serialize};
use tracing::{Level, Metadata};
use tracing_subscriber::fmt::MakeWriter;

use crate::liveness::NodeRole;

/// Lines the ring keeps.
pub const LINES: usize = 2_000;
/// Bytes the ring keeps, over every line's text.
pub const BYTES: usize = 1024 * 1024;
/// Bytes of one line kept; the rest is cut.
pub const LINE_BYTES: usize = 4 * 1024;
/// Lines one answer carries at most: everything the ring holds.
pub const MAX_LIMIT: u32 = LINES as u32;
/// How long an answer waits in its reply key for the asker.
pub const REPLY_TTL_SECS: u64 = 30;
/// How long an asker waits for a node's answer.
pub const ANSWER_WAIT: Duration = Duration::from_secs(3);
/// The asker's first look for the answer comes this soon after the ask, and
/// each later look waits twice as long as the one before, up to
/// [`ANSWER_POLL_MAX`]: a node answers from memory in about a millisecond,
/// so most reads are answered at the first or second look.
const ANSWER_POLL_FIRST: Duration = Duration::from_millis(2);
/// The longest an asker waits between two looks for the answer.
const ANSWER_POLL_MAX: Duration = Duration::from_millis(100);

/// The channel node `id` of `role` listens on for log queries.
pub fn channel(role: NodeRole, id: &str) -> String {
    format!("broccoli:logs:{}:{id}", role.as_str())
}

/// The key the answer to query `request_id` is written to.
pub fn reply_key(request_id: &str) -> String {
    format!("broccoli:logs:reply:{request_id}")
}

/// The least severe level a query keeps.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

impl From<&Level> for LogLevel {
    fn from(level: &Level) -> Self {
        match *level {
            Level::TRACE => Self::Trace,
            Level::DEBUG => Self::Debug,
            Level::INFO => Self::Info,
            Level::WARN => Self::Warn,
            Level::ERROR => Self::Error,
        }
    }
}

/// What an administrator asks a node for.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LogQuery {
    pub request_id: String,
    /// Only lines after this sequence number: what a reader following the
    /// log has not seen yet.
    pub after: Option<u64>,
    /// The least severe level kept; every level when absent.
    pub level: Option<LogLevel>,
    /// Text a line contains, ignoring case.
    pub search: Option<String>,
    /// The latest this many lines that match, at most [`MAX_LIMIT`].
    pub limit: u32,
}

/// One logged line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct LogLine {
    /// Counts every line the process logged since it started.
    pub seq: u64,
    pub level: LogLevel,
    /// The line as the node's plain-text log writes it, with its own
    /// timestamp (the node's clock), level, spans and fields.
    pub text: String,
}

/// A node's answer.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LogPage {
    /// The matching lines, oldest first.
    pub lines: Vec<LogLine>,
    /// The sequence number of the latest line logged, matching or not: where
    /// a follower asks from next.
    pub latest_seq: u64,
    /// The sequence number of the oldest line the ring still holds; lines
    /// before it are gone.
    pub oldest_seq: u64,
    /// Matching lines left out by `limit`.
    pub truncated: bool,
}

/// The ring of a process's recent lines.
#[derive(Debug, Default)]
pub struct LogRing {
    inner: Mutex<Ring>,
}

#[derive(Debug, Default)]
struct Ring {
    lines: VecDeque<LogLine>,
    bytes: usize,
    next_seq: u64,
}

impl LogRing {
    /// Keeps `text` at `level`, dropping the oldest lines past the bounds.
    pub fn push(&self, level: LogLevel, text: &str) {
        let text = cut(text.trim_end_matches(['\n', '\r']), LINE_BYTES);
        let mut ring = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        ring.next_seq += 1;
        let seq = ring.next_seq;
        ring.bytes += text.len();
        ring.lines.push_back(LogLine { seq, level, text });
        while ring.lines.len() > LINES || ring.bytes > BYTES {
            match ring.lines.pop_front() {
                Some(old) => ring.bytes -= old.text.len(),
                None => break,
            }
        }
    }

    /// The lines `query` asks for.
    pub fn read(&self, query: &LogQuery) -> LogPage {
        let limit = query.limit.clamp(1, MAX_LIMIT) as usize;
        let search = query
            .search
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_lowercase);
        let ring = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut lines: Vec<LogLine> = ring
            .lines
            .iter()
            .rev()
            .take_while(|l| query.after.is_none_or(|after| l.seq > after))
            .filter(|l| query.level.is_none_or(|level| l.level >= level))
            .filter(|l| {
                search
                    .as_deref()
                    .is_none_or(|s| l.text.to_lowercase().contains(s))
            })
            .take(limit + 1)
            .cloned()
            .collect();
        let truncated = lines.len() > limit;
        lines.truncate(limit);
        lines.reverse();
        LogPage {
            lines,
            latest_seq: ring.next_seq,
            oldest_seq: ring.lines.front().map_or(ring.next_seq, |l| l.seq),
            truncated,
        }
    }
}

/// `text` cut to at most `max` bytes, on a character boundary.
fn cut(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

/// This process's ring.
pub fn ring() -> &'static LogRing {
    static RING: OnceLock<LogRing> = OnceLock::new();
    RING.get_or_init(LogRing::default)
}

/// The writer the ring's log layer formats each line into: the plain-text
/// format, without colours, one line per event.
#[derive(Debug, Clone, Copy, Default)]
pub struct RingWriter;

/// One event's line, kept when the formatter is done with it.
pub struct RingLine {
    level: LogLevel,
    buf: Vec<u8>,
}

impl io::Write for RingLine {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.buf.len() < LINE_BYTES * 2 {
            self.buf.extend_from_slice(bytes);
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for RingLine {
    fn drop(&mut self) {
        if !self.buf.is_empty() {
            ring().push(self.level, &String::from_utf8_lossy(&self.buf));
        }
    }
}

impl<'a> MakeWriter<'a> for RingWriter {
    type Writer = RingLine;

    fn make_writer(&'a self) -> Self::Writer {
        RingLine {
            level: LogLevel::Info,
            buf: Vec::new(),
        }
    }

    fn make_writer_for(&'a self, meta: &Metadata<'_>) -> Self::Writer {
        RingLine {
            level: meta.level().into(),
            buf: Vec::new(),
        }
    }
}

/// The log layer that fills this process's ring.
pub fn layer<S>() -> impl tracing_subscriber::Layer<S>
where
    S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
{
    tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_target(false)
        .with_writer(RingWriter)
}

/// Asks node `id` of `role` for `query` and waits up to [`ANSWER_WAIT`] for
/// its answer. `None` when no node of that id listens or it does not answer
/// in time.
pub async fn ask(
    conn: &mut redis::aio::MultiplexedConnection,
    role: NodeRole,
    id: &str,
    query: &LogQuery,
) -> anyhow::Result<Option<LogPage>> {
    let body = serde_json::to_string(query)?;
    let listeners: i64 = redis::cmd("PUBLISH")
        .arg(channel(role, id))
        .arg(body)
        .query_async(conn)
        .await?;
    if listeners == 0 {
        return Ok(None);
    }
    let key = reply_key(&query.request_id);
    let started = tokio::time::Instant::now();
    let mut poll = ANSWER_POLL_FIRST;
    loop {
        let left = ANSWER_WAIT.saturating_sub(started.elapsed());
        if left.is_zero() {
            return Ok(None);
        }
        tokio::time::sleep(poll.min(left)).await;
        let reply: Option<String> = redis::cmd("GETDEL").arg(&key).query_async(conn).await?;
        if let Some(reply) = reply {
            return Ok(Some(serde_json::from_str(&reply)?));
        }
        poll = (poll * 2).min(ANSWER_POLL_MAX);
    }
}

/// Delay before listening again after the subscription drops.
const RESUBSCRIBE_DELAY: Duration = Duration::from_secs(5);
/// A subscription idle this long is pinged, since a half-open socket to a
/// Redis that died never errors.
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(30);
/// How long the ping's reply may take before the node subscribes again.
const KEEPALIVE_TIMEOUT: Duration = Duration::from_secs(5);

/// Answers the log queries addressed to node `id` of `role` from this
/// process's ring, until the process exits. A lost subscription is taken
/// again; nothing here touches judging.
pub fn spawn_listener(
    client: redis::Client,
    role: NodeRole,
    id: String,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let served = match Listener::subscribe(&client, role, &id).await {
                Ok(listener) => listener.serve().await,
                Err(error) => Err(error),
            };
            if let Err(error) = served {
                tracing::debug!(%error, "The log query subscription dropped; subscribing again");
            }
            tokio::time::sleep(RESUBSCRIBE_DELAY).await;
        }
    })
}

/// A node's subscription to its log queries, subscribed once
/// [`Listener::subscribe`] returns.
pub struct Listener {
    pubsub: redis::aio::PubSub,
    cmd: redis::aio::MultiplexedConnection,
}

impl Listener {
    /// Subscribes to the queries addressed to node `id` of `role`.
    pub async fn subscribe(
        client: &redis::Client,
        role: NodeRole,
        id: &str,
    ) -> anyhow::Result<Self> {
        let mut pubsub = client.get_async_pubsub().await?;
        pubsub.subscribe(channel(role, id)).await?;
        let cmd = client.get_multiplexed_async_connection().await?;
        Ok(Self { pubsub, cmd })
    }

    /// Answers queries from this process's ring until the subscription
    /// drops.
    pub async fn serve(self) -> anyhow::Result<()> {
        let Self { pubsub, mut cmd } = self;
        let (mut sink, mut stream) = pubsub.split();
        loop {
            let msg = match tokio::time::timeout(KEEPALIVE_INTERVAL, stream.next()).await {
                Ok(Some(msg)) => msg,
                Ok(None) => return Ok(()),
                Err(_idle) => {
                    match tokio::time::timeout(KEEPALIVE_TIMEOUT, sink.ping::<()>()).await {
                        Ok(Ok(())) => continue,
                        Ok(Err(e)) => anyhow::bail!("log query keepalive ping failed: {e}"),
                        Err(_) => anyhow::bail!("log query keepalive ping got no reply"),
                    }
                }
            };
            let query: LogQuery = match msg
                .get_payload::<String>()
                .map_err(anyhow::Error::from)
                .and_then(|p| serde_json::from_str(&p).map_err(anyhow::Error::from))
            {
                Ok(query) => query,
                Err(error) => {
                    tracing::warn!(%error, "Ignoring a log query that does not parse");
                    continue;
                }
            };
            let page = serde_json::to_string(&ring().read(&query))?;
            let _: () = redis::cmd("SET")
                .arg(reply_key(&query.request_id))
                .arg(page)
                .arg("EX")
                .arg(REPLY_TTL_SECS)
                .query_async(&mut cmd)
                .await?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(limit: u32) -> LogQuery {
        LogQuery {
            limit,
            ..LogQuery::default()
        }
    }

    #[test]
    fn the_ring_keeps_the_latest_lines_within_its_bounds() {
        let ring = LogRing::default();
        for n in 0..LINES + 10 {
            ring.push(LogLevel::Info, &format!("line {n}\n"));
        }
        let page = ring.read(&query(MAX_LIMIT));
        assert_eq!(page.latest_seq, (LINES + 10) as u64);
        assert_eq!(page.oldest_seq, 11);
        assert_eq!(page.lines.len(), LINES);
        assert!(!page.truncated, "the limit reaches every line held");
        let page = ring.read(&query(100));
        assert_eq!(page.lines.len(), 100);
        assert!(page.truncated);
        assert_eq!(
            page.lines.last().unwrap().text,
            format!("line {}", LINES + 9)
        );

        let big = "x".repeat(LINE_BYTES);
        for _ in 0..(BYTES / LINE_BYTES) + 5 {
            ring.push(LogLevel::Info, &big);
        }
        let held = ring.inner.lock().unwrap();
        assert!(held.bytes <= BYTES);
        assert_eq!(
            held.bytes,
            held.lines.iter().map(|l| l.text.len()).sum::<usize>()
        );
    }

    #[test]
    fn a_query_reads_by_sequence_level_and_text() {
        let ring = LogRing::default();
        ring.push(LogLevel::Info, "worker started");
        ring.push(LogLevel::Warn, "Sandbox EAGAIN on box 3");
        ring.push(LogLevel::Error, "lost redis");
        ring.push(LogLevel::Debug, "claim pass");

        let warn = ring.read(&LogQuery {
            level: Some(LogLevel::Warn),
            ..query(10)
        });
        assert_eq!(
            warn.lines.iter().map(|l| l.seq).collect::<Vec<_>>(),
            vec![2, 3]
        );

        let after = ring.read(&LogQuery {
            after: Some(2),
            ..query(10)
        });
        assert_eq!(
            after.lines.iter().map(|l| l.seq).collect::<Vec<_>>(),
            vec![3, 4]
        );

        let found = ring.read(&LogQuery {
            search: Some("eagain".into()),
            ..query(10)
        });
        assert_eq!(found.lines.len(), 1);
        assert_eq!(found.latest_seq, 4);
    }

    #[test]
    fn a_long_line_is_cut_on_a_character_boundary() {
        let line = "é".repeat(LINE_BYTES);
        let kept = cut(&line, LINE_BYTES - 1);
        assert!(kept.len() <= LINE_BYTES - 1 + '…'.len_utf8());
        assert!(kept.ends_with('…'));
    }

    #[test]
    fn channels_are_per_node() {
        assert_eq!(channel(NodeRole::Worker, "w1"), "broccoli:logs:worker:w1");
        assert_eq!(channel(NodeRole::Server, "s1"), "broccoli:logs:server:s1");
        assert_eq!(reply_key("r"), "broccoli:logs:reply:r");
    }
}
