use std::collections::HashMap;

use async_trait::async_trait;

// `async_trait` marks each method `#[must_use]` on top of its boxed future.
#[allow(clippy::double_must_use)]
#[async_trait]
pub trait TaskCacheStore: Send + Sync {
    async fn get(&self, cache_key: &str) -> Result<Option<HashMap<String, String>>, String>;

    async fn put(
        &self,
        cache_key: &str,
        outputs: HashMap<String, String>,
    ) -> Result<TaskCachePutOutcome, String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskCachePutOutcome {
    Inserted,
    AlreadyExists,
}

/// Client-side bound on one task-cache round trip (a read or an insert).
/// Every caller treats a cache error as a miss, so giving up early only costs
/// a recompute, whereas a read hung on a vanished Redis would wedge the worker
/// for good while it keeps heartbeating `in_flight=1`.
const TASK_CACHE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

async fn bounded<T>(
    step: &'static str,
    fut: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    common::deadline::bounded(step, TASK_CACHE_TIMEOUT, fut)
        .await
        .unwrap_or_else(|| Err(format!("{step} timed out after {TASK_CACHE_TIMEOUT:?}")))
}

/// How long a stored entry lives. An entry is a cache key and a few output
/// hashes; a key unused for this long belongs to a toolchain or a problem no
/// longer judged, and its expiry keeps the cache from growing without end.
pub const TASK_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(30 * 24 * 3600);

/// The step cache in Redis, which every worker reaches already: one key per
/// cache key under the queue's namespace, its outputs as JSON, stored only if
/// absent, so the first worker to store a key wins and later stores keep it.
pub struct RedisTaskCacheStore {
    conn: common::redis_conn::Conn,
    prefix: String,
}

impl RedisTaskCacheStore {
    /// The store of `namespace` (the operation queue's name) over `conn`.
    pub fn new(conn: common::redis_conn::Conn, namespace: &str) -> Self {
        Self {
            conn,
            prefix: format!("{namespace}:task-cache:"),
        }
    }

    fn key(&self, cache_key: &str) -> String {
        format!("{}{cache_key}", self.prefix)
    }
}

#[async_trait]
impl TaskCacheStore for RedisTaskCacheStore {
    async fn get(&self, cache_key: &str) -> Result<Option<HashMap<String, String>>, String> {
        let key = self.key(cache_key);
        let raw: Option<String> = bounded("task cache lookup", async {
            self.conn
                .run(|mut c| {
                    let key = key.clone();
                    async move { redis::cmd("GET").arg(key).query_async(&mut c).await }
                })
                .await
                .map_err(|e| format!("task cache lookup failed: {e}"))
        })
        .await?;
        raw.map(|raw| {
            serde_json::from_str(&raw)
                .map_err(|e| format!("Failed to deserialize cached outputs: {e}"))
        })
        .transpose()
    }

    async fn put(
        &self,
        cache_key: &str,
        outputs: HashMap<String, String>,
    ) -> Result<TaskCachePutOutcome, String> {
        let key = self.key(cache_key);
        let value = serde_json::to_string(&outputs)
            .map_err(|e| format!("Failed to serialize outputs: {e}"))?;
        let stored: Option<String> = bounded("task cache insert", async {
            self.conn
                .run(|mut c| {
                    let (key, value) = (key.clone(), value.clone());
                    async move {
                        redis::cmd("SET")
                            .arg(key)
                            .arg(value)
                            .arg("NX")
                            .arg("EX")
                            .arg(TASK_CACHE_TTL.as_secs())
                            .query_async(&mut c)
                            .await
                    }
                })
                .await
                .map_err(|e| format!("task cache insert failed: {e}"))
        })
        .await?;
        Ok(match stored {
            Some(_) => TaskCachePutOutcome::Inserted,
            None => TaskCachePutOutcome::AlreadyExists,
        })
    }
}

/// How many entries [`MemoizedTaskCacheStore`] keeps. An entry is a cache key
/// and a few output hashes, so the memo stays well under a megabyte.
const MEMO_ENTRIES: std::num::NonZeroUsize = std::num::NonZeroUsize::new(4096).unwrap();

/// A task cache that answers repeat lookups from process memory.
///
/// Entries are immutable: the key covers the target, the toolchain, the argv
/// and every input byte, and an insert never replaces a stored key. So an entry
/// read or written once stays valid, and later lookups of its key skip the
/// round trip to `inner`. Misses are not memoized, since another worker may
/// store the key at any time.
///
/// The memo never vouches for blobs. Restoring a hit materializes each output
/// through the file cacher, which fetches it from the blob store when the local
/// copy is gone. When that fails too (evicted locally and deleted in the store),
/// the step runs, and storing its fresh outputs replaces the memoized entry.
pub struct MemoizedTaskCacheStore<S> {
    inner: S,
    memo: std::sync::Mutex<lru::LruCache<String, HashMap<String, String>>>,
}

impl<S: TaskCacheStore> MemoizedTaskCacheStore<S> {
    pub fn new(inner: S) -> Self {
        Self {
            inner,
            memo: std::sync::Mutex::new(lru::LruCache::new(MEMO_ENTRIES)),
        }
    }

    /// The memo, recovered from poisoning: every update is a single map call.
    fn memo(&self) -> std::sync::MutexGuard<'_, lru::LruCache<String, HashMap<String, String>>> {
        self.memo.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[async_trait]
impl<S: TaskCacheStore> TaskCacheStore for MemoizedTaskCacheStore<S> {
    async fn get(&self, cache_key: &str) -> Result<Option<HashMap<String, String>>, String> {
        if let Some(outputs) = self.memo().get(cache_key) {
            return Ok(Some(outputs.clone()));
        }
        let outputs = self.inner.get(cache_key).await?;
        if let Some(outputs) = &outputs {
            self.memo().put(cache_key.to_string(), outputs.clone());
        }
        Ok(outputs)
    }

    async fn put(
        &self,
        cache_key: &str,
        outputs: HashMap<String, String>,
    ) -> Result<TaskCachePutOutcome, String> {
        let outcome = self.inner.put(cache_key, outputs.clone()).await?;
        self.memo().put(cache_key.to_string(), outputs);
        Ok(outcome)
    }
}

pub struct NoopTaskCacheStore;

#[async_trait]
impl TaskCacheStore for NoopTaskCacheStore {
    async fn get(&self, _cache_key: &str) -> Result<Option<HashMap<String, String>>, String> {
        Ok(None)
    }

    async fn put(
        &self,
        _cache_key: &str,
        _outputs: HashMap<String, String>,
    ) -> Result<TaskCachePutOutcome, String> {
        Ok(TaskCachePutOutcome::Inserted)
    }
}

const TARGET_TRIPLE: &str = env!("TARGET_TRIPLE");

pub fn compute_cache_key(
    toolchain_fingerprint: &str,
    argv: &[String],
    input_files: &[(String, Vec<u8>)],
) -> String {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();

    hasher.update(TARGET_TRIPLE.as_bytes());
    hasher.update(b"\0");

    hasher.update(toolchain_fingerprint.as_bytes());
    hasher.update(b"\0");

    let argv_joined = argv.join("\0");
    hasher.update(argv_joined.as_bytes());
    hasher.update(b"\0");

    let mut sorted_inputs: Vec<_> = input_files.iter().collect();
    sorted_inputs.sort_by_key(|(name, _)| name.as_str());

    for (name, content) in sorted_inputs {
        hasher.update(name.as_bytes());
        hasher.update(b"\0");
        hasher.update(content.len().to_string().as_bytes());
        hasher.update(b"\0");
        hasher.update(content);
        hasher.update(b"\0");
    }

    hex::encode(hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_key_is_deterministic() {
        let argv = vec!["gcc".into(), "-o".into(), "out".into()];
        let files = vec![
            ("main.c".into(), b"int main() {}".to_vec()),
            ("helper.h".into(), b"void help();".to_vec()),
        ];
        let key1 = compute_cache_key("", &argv, &files);
        let key2 = compute_cache_key("", &argv, &files);
        assert_eq!(key1, key2);
    }

    #[test]
    fn cache_key_order_independent() {
        let argv = vec!["gcc".into()];
        let files_a = vec![
            ("a.c".into(), b"aaa".to_vec()),
            ("b.c".into(), b"bbb".to_vec()),
        ];
        let files_b = vec![
            ("b.c".into(), b"bbb".to_vec()),
            ("a.c".into(), b"aaa".to_vec()),
        ];
        assert_eq!(
            compute_cache_key("", &argv, &files_a),
            compute_cache_key("", &argv, &files_b)
        );
    }

    #[test]
    fn cache_key_differs_for_different_content() {
        let argv = vec!["gcc".into()];
        let files1 = vec![("main.c".into(), b"version 1".to_vec())];
        let files2 = vec![("main.c".into(), b"version 2".to_vec())];
        assert_ne!(
            compute_cache_key("", &argv, &files1),
            compute_cache_key("", &argv, &files2)
        );
    }

    #[test]
    fn cache_key_differs_for_different_fingerprints() {
        let argv = vec!["gcc".into()];
        let files = vec![("main.c".into(), b"int main() {}".to_vec())];
        let key_a = compute_cache_key("fingerprint-a", &argv, &files);
        let key_b = compute_cache_key("fingerprint-b", &argv, &files);
        assert_ne!(key_a, key_b);
    }

    #[tokio::test]
    async fn noop_cache_always_misses() {
        let cache = NoopTaskCacheStore;
        assert!(cache.get("any_key").await.unwrap().is_none());
        assert!(cache.put("any_key", HashMap::new()).await.is_ok());
    }

    /// The store keeps the first worker's outputs for a key, for later
    /// lookups, and expires them after [`TASK_CACHE_TTL`].
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_first_stored_outputs_of_a_key_are_kept_and_expire() {
        let (_redis, url) = common::test_util::redis().await;
        let client = redis::Client::open(url).expect("client");
        let store = RedisTaskCacheStore::new(
            common::redis_conn::Conn::new(client.clone(), common::redis_conn::COMMAND_TIMEOUT),
            "ops",
        );
        assert_eq!(store.get("k").await, Ok(None));
        let first: HashMap<String, String> = [("out".to_string(), "h1".to_string())].into();
        let second: HashMap<String, String> = [("out".to_string(), "h2".to_string())].into();
        assert_eq!(
            store.put("k", first.clone()).await,
            Ok(TaskCachePutOutcome::Inserted)
        );
        assert_eq!(
            store.put("k", second).await,
            Ok(TaskCachePutOutcome::AlreadyExists)
        );
        assert_eq!(store.get("k").await, Ok(Some(first)));
        let mut c = client
            .get_multiplexed_async_connection()
            .await
            .expect("connect");
        let ttl: i64 = redis::cmd("TTL")
            .arg("ops:task-cache:k")
            .query_async(&mut c)
            .await
            .expect("ttl");
        assert!(ttl > 0 && ttl as u64 <= TASK_CACHE_TTL.as_secs(), "{ttl}");
    }

    /// A cache call that never returns (here: a Redis that accepts the
    /// connection and never answers) gives up with an error the caller
    /// treats as a miss, instead of wedging the worker.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hung_cache_call_times_out_as_an_error() {
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = silent.local_addr().expect("addr").port();
        let accepting = tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((socket, _)) = silent.accept().await {
                held.push(socket);
            }
        });
        let conn = common::redis_conn::Conn::new(
            redis::Client::open(format!("redis://127.0.0.1:{port}")).expect("client"),
            TASK_CACHE_TIMEOUT * 4,
        );
        let store = RedisTaskCacheStore::new(conn, "ops");
        let started = std::time::Instant::now();
        let err = store
            .get("k")
            .await
            .expect_err("a lookup no one answers must time out");
        assert!(err.contains("timed out"), "{err}");
        assert!(started.elapsed() < TASK_CACHE_TIMEOUT + std::time::Duration::from_secs(5));
        accepting.abort();
    }

    /// Answers every lookup with `entry`, counting the lookups that reach it.
    struct CountingStore {
        entry: Option<HashMap<String, String>>,
        gets: std::sync::atomic::AtomicUsize,
    }

    impl CountingStore {
        fn new(entry: Option<HashMap<String, String>>) -> Self {
            Self {
                entry,
                gets: std::sync::atomic::AtomicUsize::new(0),
            }
        }
    }

    #[async_trait]
    impl TaskCacheStore for CountingStore {
        async fn get(&self, _cache_key: &str) -> Result<Option<HashMap<String, String>>, String> {
            self.gets.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(self.entry.clone())
        }

        async fn put(
            &self,
            _cache_key: &str,
            _outputs: HashMap<String, String>,
        ) -> Result<TaskCachePutOutcome, String> {
            Ok(TaskCachePutOutcome::AlreadyExists)
        }
    }

    fn outputs(hash: &str) -> HashMap<String, String> {
        HashMap::from([("main".to_string(), hash.to_string())])
    }

    #[tokio::test]
    async fn a_memoized_hit_is_answered_without_the_store() {
        let store = MemoizedTaskCacheStore::new(CountingStore::new(Some(outputs("a"))));
        assert_eq!(store.get("k").await.unwrap(), Some(outputs("a")));
        assert_eq!(store.get("k").await.unwrap(), Some(outputs("a")));
        assert_eq!(
            store.inner.gets.load(std::sync::atomic::Ordering::Relaxed),
            1
        );
    }

    #[tokio::test]
    async fn a_miss_asks_the_store_every_time() {
        let store = MemoizedTaskCacheStore::new(CountingStore::new(None));
        assert_eq!(store.get("k").await.unwrap(), None);
        assert_eq!(store.get("k").await.unwrap(), None);
        assert_eq!(
            store.inner.gets.load(std::sync::atomic::Ordering::Relaxed),
            2
        );
    }

    #[tokio::test]
    async fn a_stored_entry_replaces_the_memoized_one() {
        let store = MemoizedTaskCacheStore::new(CountingStore::new(Some(outputs("old"))));
        assert_eq!(store.get("k").await.unwrap(), Some(outputs("old")));
        store.put("k", outputs("fresh")).await.unwrap();
        assert_eq!(store.get("k").await.unwrap(), Some(outputs("fresh")));
        assert_eq!(
            store.inner.gets.load(std::sync::atomic::Ordering::Relaxed),
            1
        );
    }
}
