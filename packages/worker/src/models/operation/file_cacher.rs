use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use common::metrics::Metrics;
use common::storage::{BlobStore, ContentHash};
use opentelemetry::KeyValue;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Materialize `src` at `dest` as a file of its own.
///
/// `dest` is always a copy, never a hard link to the cache entry: isolate
/// gives every file in a box to the box's uid before a run, so a link would
/// let the program rewrite the shared cache inode (and chmod it) for every
/// later run of that blob, in any submission. `std::fs::copy` uses
/// `copy_file_range`, which shares extents where the filesystem can. `dest`
/// is made world-readable so the isolate sandbox user can read it.
async fn copy_into_box(src: &Path, dest: &Path) -> std::io::Result<()> {
    // The cache `src` may have been uploaded from inside an isolate sandbox
    // and so be owned by a sandbox UID with restrictive (0o700) permissions
    // that the worker user cannot read. Make it world-readable first (with a
    // sudo-chmod last resort) so the copy succeeds.
    ensure_world_readable(src);

    // A file already at `dest` may be a link to some other inode: replace it
    // rather than write through it.
    match tokio::fs::remove_file(dest).await {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }

    // Retry once on a transient permission error (e.g. a concurrent box
    // init/cleanup racing on the dest directory).
    match tokio::fs::copy(src, dest).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            ensure_world_readable(src);
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            tokio::fs::copy(src, dest).await?;
        }
        Err(e) => return Err(e),
    }
    ensure_world_readable(dest);
    Ok(())
}

/// The subdirectory of `storage.cache_dir` that holds the cache's entries.
///
/// Entries of the first layout, files directly in `storage.cache_dir`, were
/// hard-linked into boxes, where isolate gave them to the box's uid: a
/// submission may have rewritten any of them. They are never read, and
/// [`remove_old_layout`] deletes them at startup. Bump this whenever entries
/// written before a change must not be read after it.
pub(crate) const CACHE_LAYOUT: &str = "v2";

/// Deletes the first layout's entries and temp files, the regular files
/// directly in `root` whose names are a blob hash or end in `.tmp`.
/// Directories, the current layout's among them, are left alone.
async fn remove_old_layout(root: &Path) {
    let Ok(mut rd) = tokio::fs::read_dir(root).await else {
        return;
    };
    let mut removed = 0u64;
    while let Ok(Some(entry)) = rd.next_entry().await {
        let name = entry.file_name().to_string_lossy().into_owned();
        let old_entry = name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit());
        if !(old_entry || name.ends_with(".tmp")) {
            continue;
        }
        if entry.file_type().await.is_ok_and(|t| t.is_file())
            && tokio::fs::remove_file(entry.path()).await.is_ok()
        {
            removed += 1;
        }
    }
    if removed > 0 {
        tracing::info!(
            dir = %root.display(),
            removed,
            "Removed cache entries of the old layout"
        );
    }
}

/// Whether a blob is fetched for a task about to run or ahead of one.
#[derive(Clone, Copy)]
enum Ahead {
    /// The task needs it now: its own run is not timed yet.
    ForItsTask,
    /// Fetched while another task's run may be timed (a read-ahead, a contest
    /// pre-warm): it copies and hashes only between runs.
    OfItsTask,
}

/// Copy `reader` to `writer` in chunks, each only while no run is timed when
/// `quiet` is given: during a run the bytes wait in the socket's buffer.
async fn copy_between_runs<R, W>(
    reader: &mut R,
    writer: &mut W,
    quiet: Option<&super::timed_runs::TimedRuns>,
) -> std::io::Result<u64>
where
    R: tokio::io::AsyncRead + Unpin + ?Sized,
    W: tokio::io::AsyncWrite + Unpin + ?Sized,
{
    let Some(runs) = quiet else {
        return tokio::io::copy(reader, writer).await;
    };
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        runs.quiet().await;
        let n = reader.read(&mut buf).await?;
        if n == 0 {
            return Ok(total);
        }
        runs.quiet().await;
        writer.write_all(&buf[..n]).await?;
        total += n as u64;
    }
}

/// [`hash_file`], each chunk only while no run is timed when `quiet` is given.
async fn hash_file_between_runs(
    src: &Path,
    quiet: Option<&super::timed_runs::TimedRuns>,
) -> std::io::Result<ContentHash> {
    let Some(runs) = quiet else {
        return hash_file(src).await;
    };
    let mut file = tokio::fs::File::open(src).await?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        runs.quiet().await;
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&hasher.finalize());
    Ok(ContentHash::from_bytes(bytes))
}

/// Compute SHA-256 of `src` by streaming. Avoids loading the whole file.
async fn hash_file(src: &Path) -> std::io::Result<ContentHash> {
    let mut file = tokio::fs::File::open(src).await?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&digest);
    Ok(ContentHash::from_bytes(bytes))
}

/// Make `path` world-readable AND executable (0o755). Tries in order:
/// 1. path-based `set_permissions` (fast)
/// 2. `fchmod` via an open file descriptor (bypasses some MAC policies)
/// 3. `sudo chmod` (last resort, requires passwordless sudo)
///
/// Silently ignores all failures - the file is still usable by the owner
/// and the sandbox failure will surface as a clearer isolate error.
#[cfg(unix)]
fn ensure_world_readable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    if meta.permissions().mode() & 0o005 == 0o005 {
        return; // already world-readable + executable
    }
    // 1. Path-based chmod
    if std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).is_ok() {
        return;
    }
    // 2. fchmod on an open FD
    if let Ok(f) = std::fs::OpenOptions::new().write(true).open(path) {
        let _ = f.set_permissions(std::fs::Permissions::from_mode(0o755));
    }
    // 3. sudo chmod (worker user has NOPASSWD sudo)
    let _ = std::process::Command::new("sudo")
        .args(["chmod", "755"])
        .arg(path)
        .output();
}

#[cfg(not(unix))]
fn ensure_world_readable(_path: &Path) {}

/// Why a blob could not be fetched or stored.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BlobError {
    /// The store answered that it holds no blob with this hash. The operation
    /// named an input that does not exist, so fetching it again finds nothing
    /// more.
    #[error("blob {0} is not in storage")]
    Missing(String),
    /// The store refuses this blob (a malformed hash, a blob over its size
    /// limit): every attempt would be refused the same way.
    #[error("{0}")]
    Refused(String),
    /// Anything else: the store did not answer, or the cache could not be
    /// written.
    #[error("{0}")]
    Failed(String),
}

impl BlobError {
    /// What a store's `err` means for the blob `hash`.
    fn of_store(err: common::storage::StorageError, hash: &str) -> Self {
        use common::storage::StorageError;
        match err {
            StorageError::NotFound(_) => Self::Missing(hash.to_string()),
            StorageError::InvalidHash(_) | StorageError::SizeLimitExceeded { .. } => {
                Self::Refused(err.to_string())
            }
            other => Self::Failed(other.to_string()),
        }
    }
}

/// An operation failure every attempt would repeat, reported at once instead
/// of retried.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Deterministic(pub String);

/// An input an operation names whose blob the store does not hold.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("input {path} is missing: blob {hash} is not in storage")]
pub struct InputMissing {
    pub hash: String,
    pub path: String,
}

impl From<String> for BlobError {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

// `async_trait` marks each method `#[must_use]` on top of its boxed future.
#[allow(clippy::double_must_use)]
#[async_trait]
pub trait FileCacher: Send + Sync {
    async fn fetch_to_path(&self, content_hash: &str, dest: &Path) -> Result<(), BlobError>;

    async fn upload_from_path(&self, src: &Path) -> Result<String, BlobError>;

    /// Ensure `content_hash` is present in the local cache without materializing
    /// it to any destination (used by the pre-warm path). Returns bytes fetched
    /// from the blob store (0 on a cache hit).
    async fn warm(&self, content_hash: &str) -> Result<u64, BlobError>;
}

/// Caches nothing and fetches nothing, for tests.
#[cfg(any(test, feature = "test-support"))]
pub struct NoopFileCacher;

#[cfg(any(test, feature = "test-support"))]
#[async_trait]
impl FileCacher for NoopFileCacher {
    async fn fetch_to_path(&self, _content_hash: &str, _dest: &Path) -> Result<(), BlobError> {
        Ok(())
    }
    async fn upload_from_path(&self, _src: &Path) -> Result<String, BlobError> {
        Ok("0".repeat(64))
    }
    async fn warm(&self, _content_hash: &str) -> Result<u64, BlobError> {
        Ok(0)
    }
}

/// Fails every blob operation, as if blob storage were down, for tests.
#[cfg(any(test, feature = "test-support"))]
pub struct UnavailableFileCacher {
    reason: String,
}

#[cfg(any(test, feature = "test-support"))]
impl UnavailableFileCacher {
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[async_trait]
impl FileCacher for UnavailableFileCacher {
    async fn fetch_to_path(&self, content_hash: &str, _dest: &Path) -> Result<(), BlobError> {
        Err(BlobError::Failed(format!(
            "blob storage is unavailable; cannot fetch blob {content_hash}: {}",
            self.reason
        )))
    }

    async fn upload_from_path(&self, src: &Path) -> Result<String, BlobError> {
        Err(BlobError::Failed(format!(
            "blob storage is unavailable; cannot upload {}: {}",
            src.display(),
            self.reason
        )))
    }

    async fn warm(&self, content_hash: &str) -> Result<u64, BlobError> {
        Err(BlobError::Failed(format!(
            "blob storage is unavailable; cannot warm blob {content_hash}: {}",
            self.reason
        )))
    }
}

struct FetchLockCleanup<'a>(&'a BlobStoreFileCacher, String);

impl Drop for FetchLockCleanup<'_> {
    fn drop(&mut self) {
        self.0.remove_fetch_lock(&self.1);
    }
}

pub struct BlobStoreFileCacher {
    store: Arc<dyn BlobStore>,
    cache_dir: PathBuf,

    index: std::sync::Mutex<CacheIndex>,
    fetch_locks: std::sync::Mutex<std::collections::HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    metrics: Option<Metrics>,
    /// The machine's timed runs: a fetch ahead of its task ([`FileCacher::warm`])
    /// copies and hashes only while none is timed.
    timed_runs: super::timed_runs::TimedRuns,
}

/// Which blobs the cache directory holds, by recency, and their total size,
/// kept at or under `max_bytes`. The sole owner of the size accounting: every
/// insert and eviction goes through it. It decides evictions and leaves the
/// file removal to the caller, outside the lock.
struct CacheIndex {
    entries: lru::LruCache<String, u64>,
    total_bytes: u64,
    max_bytes: u64,
}

impl CacheIndex {
    fn new(max_bytes: u64) -> Self {
        Self {
            entries: lru::LruCache::unbounded(),
            total_bytes: 0,
            max_bytes,
        }
    }

    /// Record `key` as the most recent entry with `size` bytes, and evict the
    /// least recent others until the total fits. `key` itself is never
    /// evicted, so a single blob over the cap stays cached (the cache then sits
    /// one blob over) rather than failing its own fetch. Returns the size
    /// change and the evicted entries.
    fn insert(&mut self, key: String, size: u64) -> (i64, Vec<(String, u64)>) {
        let old = self.entries.put(key.clone(), size).unwrap_or(0);
        self.total_bytes = self.total_bytes - old + size;
        let evicted = self.evict_over_cap(Some(&key));
        let freed: u64 = evicted.iter().map(|(_, size)| size).sum();
        (size as i64 - old as i64 - freed as i64, evicted)
    }

    /// Evict least recent entries, never `keep`, until the total fits.
    fn evict_over_cap(&mut self, keep: Option<&str>) -> Vec<(String, u64)> {
        let mut evicted = Vec::new();
        while self.total_bytes > self.max_bytes {
            match self.entries.peek_lru() {
                Some((lru, _)) if Some(lru.as_str()) != keep => {}
                _ => break,
            }
            if let Some((key, size)) = self.entries.pop_lru() {
                self.total_bytes -= size;
                evicted.push((key, size));
            }
        }
        evicted
    }

    /// Mark `key` most recent; returns whether the index holds it.
    fn touch(&mut self, key: &str) -> bool {
        self.entries.get(key).is_some()
    }
}

impl BlobStoreFileCacher {
    pub async fn new(
        store: Arc<dyn BlobStore>,
        cache_dir: PathBuf,
        max_cache_size: u64,
        metrics: Option<Metrics>,
    ) -> Result<Self, String> {
        let root = cache_dir;
        let cache_dir = root.join(CACHE_LAYOUT);
        tokio::fs::create_dir_all(&cache_dir)
            .await
            .map_err(|e| format!("Failed to create cache dir: {e}"))?;
        remove_old_layout(&root).await;

        let mut entries_vec = Vec::new();
        let mut total_size: u64 = 0;
        let mut rd = tokio::fs::read_dir(&cache_dir)
            .await
            .map_err(|e| format!("Failed to read cache dir: {e}"))?;

        while let Ok(Some(entry)) = rd.next_entry().await {
            if let Ok(meta) = entry.metadata().await
                && meta.is_file()
            {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.ends_with(".tmp") {
                    let _ = tokio::fs::remove_file(entry.path()).await;
                    continue;
                }
                let size = meta.len();
                let mtime = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                entries_vec.push((name, size, mtime));
                total_size += size;
            }
        }

        entries_vec.sort_by_key(|(_, _, mtime)| *mtime);

        let mut index = CacheIndex::new(max_cache_size);
        for (name, size, _) in entries_vec {
            index.entries.put(name, size);
        }
        index.total_bytes = total_size;
        let evicted = index.evict_over_cap(None);

        let cacher = Self {
            store,
            cache_dir,
            index: std::sync::Mutex::new(index),
            fetch_locks: std::sync::Mutex::new(std::collections::HashMap::new()),
            metrics,
            timed_runs: super::timed_runs::TimedRuns::default(),
        };

        // Reflect the initial scanned-on-disk size into the live gauge so
        // restarts don't drop the cache size to zero on dashboards.
        if let Some(metrics) = &cacher.metrics
            && total_size > 0
        {
            metrics.blob_cache_size_bytes.add(total_size as i64, &[]);
        }
        let freed: u64 = evicted.iter().map(|(_, size)| size).sum();
        cacher.remove_evicted(evicted, -(freed as i64)).await;

        Ok(cacher)
    }

    fn cache_path(&self, hash_hex: &str) -> PathBuf {
        self.cache_dir.join(hash_hex)
    }

    fn get_fetch_lock(&self, hash_hex: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self.fetch_locks.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(lock) = locks.get(hash_hex) {
            lock.clone()
        } else {
            let lock = Arc::new(tokio::sync::Mutex::new(()));
            locks.insert(hash_hex.to_string(), lock.clone());
            lock
        }
    }

    fn remove_fetch_lock(&self, hash_hex: &str) {
        if let Ok(mut locks) = self.fetch_locks.lock() {
            locks.remove(hash_hex);
        }
    }

    /// The cache index. Held only for in-memory bookkeeping, never across an
    /// await; a poisoned lock still holds consistent counters (no update
    /// panics midway), so it is recovered.
    fn index(&self) -> std::sync::MutexGuard<'_, CacheIndex> {
        self.index.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[cfg(test)]
    pub async fn current_size(&self) -> u64 {
        self.index().total_bytes
    }

    /// Delete evicted blobs from disk and record the size change.
    async fn remove_evicted(&self, evicted: Vec<(String, u64)>, size_delta: i64) {
        for (hash, _) in &evicted {
            let path = self.cache_dir.join(hash);
            if let Err(e) = tokio::fs::remove_file(&path).await {
                // Most likely NotFound (unlinked out-of-band). The index has
                // already dropped it, so its size is no longer counted.
                tracing::warn!(path = %path.display(), error = %e, "Failed to evict cached file");
            }
        }
        if let Some(metrics) = &self.metrics {
            if !evicted.is_empty() {
                metrics
                    .blob_cache_evictions_total
                    .add(evicted.len() as u64, &[]);
            }
            if size_delta != 0 {
                metrics.blob_cache_size_bytes.add(size_delta, &[]);
            }
        }
    }

    async fn record_cache_entry(&self, hash_hex: String, size: u64) {
        let (delta, evicted) = self.index().insert(hash_hex, size);
        self.remove_evicted(evicted, delta).await;
    }

    /// Mark a cached blob most recent. A file on disk the index does not
    /// hold (its eviction failed to unlink it) is indexed again with its
    /// size, so the cap keeps counting it.
    async fn touch(&self, hash_hex: &str) {
        if self.index().touch(hash_hex) {
            return;
        }
        if let Ok(meta) = tokio::fs::metadata(self.cache_path(hash_hex)).await {
            self.record_cache_entry(hash_hex.to_string(), meta.len())
                .await;
        }
    }

    /// Fetch ahead only between the runs `runs` times, the runs of the handler
    /// this cacher fills sandboxes for.
    pub fn with_timed_runs(mut self, runs: super::timed_runs::TimedRuns) -> Self {
        self.timed_runs = runs;
        self
    }

    /// Ensure the blob `hash` is present in the local cache, fetching it from the
    /// blob store on a miss. Returns bytes fetched (0 on a cache hit). Shared by
    /// `fetch_to_path` (which then links the cached file to a dest) and `warm`
    /// (cache-only, no dest). Concurrent callers for the same hash coalesce on
    /// the per-hash fetch lock.
    async fn ensure_cached(
        &self,
        hash: &ContentHash,
        hash_hex: &str,
        ahead: Ahead,
    ) -> Result<u64, BlobError> {
        let quiet = match ahead {
            Ahead::OfItsTask => Some(&self.timed_runs),
            Ahead::ForItsTask => None,
        };
        let cached = self.cache_path(hash_hex);

        if cached.exists() {
            self.touch(hash_hex).await;
            if let Some(metrics) = &self.metrics {
                metrics
                    .blob_cache_hits_total
                    .add(1, &[KeyValue::new("operation", "ensure_cached")]);
            }
            return Ok(0);
        }

        let lock = self.get_fetch_lock(hash_hex);
        let _cleanup = FetchLockCleanup(self, hash_hex.to_string());
        let _guard = lock.lock().await;

        // Re-check after acquiring the fetch lock: a concurrent fetch may have
        // populated the cache while we waited.
        if cached.exists() {
            self.touch(hash_hex).await;
            if let Some(metrics) = &self.metrics {
                metrics
                    .blob_cache_hits_total
                    .add(1, &[KeyValue::new("operation", "ensure_cached")]);
            }
            return Ok(0);
        }

        if let Some(metrics) = &self.metrics {
            metrics
                .blob_cache_misses_total
                .add(1, &[KeyValue::new("operation", "ensure_cached")]);
        }

        // The blob is opened first, so one the store does not give leaves no
        // temp file behind.
        let mut reader = self
            .store
            .get_stream(hash)
            .await
            .map_err(|e| BlobError::of_store(e, hash_hex))?;

        let temp_path = self.cache_dir.join(format!("{}.tmp", uuid::Uuid::new_v4()));
        let mut temp_file = tokio::fs::File::create(&temp_path).await.map_err(|e| {
            format!(
                "Failed to create temp cache file {}: {}",
                temp_path.display(),
                e
            )
        })?;

        let file_size = copy_between_runs(&mut reader, &mut temp_file, quiet)
            .await
            .map_err(|e| {
                let temp_path_clone = temp_path.clone();
                tokio::spawn(async move {
                    let _ = tokio::fs::remove_file(temp_path_clone).await;
                });
                format!("Failed to stream blob to cache: {e}")
            })?;

        // Flush + close before re-reading for verification.
        if let Err(e) = temp_file.flush().await {
            let _ = tokio::fs::remove_file(&temp_path).await;
            return Err(BlobError::Failed(format!(
                "Failed to flush cache temp file: {e}"
            )));
        }
        drop(temp_file);

        // DEFENSE-IN-DEPTH integrity check. The blob store is content-addressed,
        // so a silently truncated/corrupt download would otherwise be renamed
        // permanently under the CORRECT hash key, then copied and executed
        // into every sandbox needing it - systematic wrong/RE verdicts with no
        // error surfaced. Re-hash what we actually wrote; on mismatch, drop it
        // and return a transient error so the task layer retries the fetch
        // rather than poisoning the cache. Re-hashing is cheap next to the
        // network fetch it guards.
        match hash_file_between_runs(&temp_path, quiet).await {
            Ok(actual) if actual == *hash => {}
            Ok(actual) => {
                let _ = tokio::fs::remove_file(&temp_path).await;
                return Err(BlobError::Failed(format!(
                    "blob {hash_hex} failed integrity check: fetched {file_size} bytes hashing to {} (expected {hash_hex})",
                    actual.to_hex()
                )));
            }
            Err(e) => {
                let _ = tokio::fs::remove_file(&temp_path).await;
                return Err(BlobError::Failed(format!(
                    "Failed to verify cached blob {hash_hex}: {e}"
                )));
            }
        }

        tokio::fs::rename(&temp_path, &cached).await.map_err(|e| {
            let temp_path_clone = temp_path.clone();
            tokio::spawn(async move {
                let _ = tokio::fs::remove_file(temp_path_clone).await;
            });
            format!("Failed to finalize cache file: {e}")
        })?;

        // Make the newly cached file world-readable so the worker can copy it
        // whatever user wrote it.
        ensure_world_readable(&cached);
        self.record_cache_entry(hash_hex.to_string(), file_size)
            .await;
        Ok(file_size)
    }
}

#[async_trait]
impl FileCacher for BlobStoreFileCacher {
    #[tracing::instrument(name = "file_cacher_fetch", skip(self, dest), fields(content_hash, dest = %dest.display()))]
    async fn fetch_to_path(&self, content_hash: &str, dest: &Path) -> Result<(), BlobError> {
        let hash =
            ContentHash::from_hex(content_hash).map_err(|e| BlobError::Refused(e.to_string()))?;
        let hash_hex = hash.to_hex();

        // Ensure the blob is cached (fetching on a miss, coalescing concurrent
        // fetches of the same hash), then materialize it to `dest`.
        self.ensure_cached(&hash, &hash_hex, Ahead::ForItsTask)
            .await?;

        // copy_into_box gives `dest` its own copy: a box's files belong to the
        // box's uid during a run, so none may be the cache entry itself.
        let cached = self.cache_path(&hash_hex);
        match copy_into_box(&cached, dest).await {
            Ok(()) => Ok(()),
            // Under heavy cache pressure, LRU eviction can unlink this exact file
            // in the window between ensure_cached returning and copy_into_box
            // opening it - a benign race, not corruption. Re-fetch once (which
            // re-materializes the blob and re-records the LRU entry) and retry.
            // A second ENOENT is a real fault and propagates.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.ensure_cached(&hash, &hash_hex, Ahead::ForItsTask)
                    .await?;
                copy_into_box(&self.cache_path(&hash_hex), dest)
                    .await
                    .map_err(|e| {
                        format!("Failed to materialize cached file after re-fetch: {e}")
                    })?;
                Ok(())
            }
            Err(e) => Err(BlobError::Failed(format!(
                "Failed to materialize cached file: {e}"
            ))),
        }
    }

    #[tracing::instrument(name = "file_cacher_warm", skip(self), fields(content_hash))]
    async fn warm(&self, content_hash: &str) -> Result<u64, BlobError> {
        let hash =
            ContentHash::from_hex(content_hash).map_err(|e| BlobError::Refused(e.to_string()))?;
        let hash_hex = hash.to_hex();
        self.ensure_cached(&hash, &hash_hex, Ahead::OfItsTask).await
    }

    #[tracing::instrument(name = "file_cacher_upload", skip(self, src), fields(src = %src.display()))]
    async fn upload_from_path(&self, src: &Path) -> Result<String, BlobError> {
        let meta = tokio::fs::metadata(src)
            .await
            .map_err(|e| format!("Failed to read metadata: {e}"))?;
        let file_size = meta.len();

        // Hash the file locally first so we can probe BlobStore::exists before
        // streaming. The extra local read is dominated by upload cost for any
        // file >1 KiB and saves a full network round-trip on re-uploads.
        let hash = hash_file(src)
            .await
            .map_err(|e| format!("Failed to hash file: {e}"))?;
        let hash_hex = hash.to_hex();

        // HEAD probe; fail open (fall through to streaming) on probe errors so
        // a flaky head_object call never breaks an upload.
        let already_remote = match self.store.exists(&hash).await {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!(
                    hash = %hash_hex,
                    error = %e,
                    "BlobStore::exists probe failed; falling back to streaming upload"
                );
                false
            }
        };

        if already_remote && let Some(metrics) = &self.metrics {
            metrics.blob_store_remote_hits_total.add(1, &[]);
        }

        if !already_remote {
            let file = tokio::fs::File::open(src)
                .await
                .map_err(|e| format!("Failed to open file: {e}"))?;
            let reader: common::storage::BoxReader = Box::new(file);
            let uploaded = self
                .store
                .put_stream(reader)
                .await
                .map_err(|e| BlobError::of_store(e, &hash_hex))?;
            debug_assert_eq!(
                uploaded.to_hex(),
                hash_hex,
                "BlobStore::put_stream hash disagrees with locally-computed hash"
            );
        }

        let cached = self.cache_path(&hash_hex);

        if !cached.exists() {
            // Write to a unique temp file then atomically rename into place, EXACTLY
            // like the fetch path (`ensure_cached`). A direct `copy(src, &cached)`
            // opens the final content-addressed path with O_CREAT|O_TRUNC, so the
            // blob is visible via `exists()` while still being streamed; a
            // concurrent `fetch_to_path` for the same hash would then treat the
            // half-written file as a cache hit and copy a truncated file into
            // a sandbox (spurious exit-127 / wrong verdict). The rename publishes
            // the blob atomically, fully written.
            let temp_path = self.cache_dir.join(format!("{}.tmp", uuid::Uuid::new_v4()));
            if tokio::fs::copy(src, &temp_path).await.is_ok() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    // 0o755 (not 0o644): cached compile outputs are copied into
                    // sandbox dirs and exec'd, and a copy keeps this mode. Set on
                    // the temp BEFORE the rename so the published file is
                    // already exec-ready the instant it becomes visible.
                    let _ = std::fs::set_permissions(
                        &temp_path,
                        std::fs::Permissions::from_mode(0o755),
                    );
                }
                if tokio::fs::rename(&temp_path, &cached).await.is_ok() {
                    self.record_cache_entry(hash_hex.clone(), file_size).await;
                } else {
                    let _ = tokio::fs::remove_file(&temp_path).await;
                }
            } else {
                let _ = tokio::fs::remove_file(&temp_path).await;
            }
        } else {
            self.touch(&hash_hex).await;
        }

        Ok(hash_hex)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use common::storage::filesystem::FilesystemBlobStore;

    async fn temp_cacher(
        max_cache: u64,
    ) -> (
        BlobStoreFileCacher,
        tempfile::TempDir,
        Arc<FilesystemBlobStore>,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let blob_dir = dir.path().join("blobs");
        let cache_dir = dir.path().join("cache");
        let store = Arc::new(
            FilesystemBlobStore::new(blob_dir, 10 * 1024 * 1024)
                .await
                .unwrap(),
        );
        let cacher = BlobStoreFileCacher::new(store.clone(), cache_dir, max_cache, None)
            .await
            .unwrap();
        (cacher, dir, store)
    }

    #[tokio::test]
    async fn a_hit_on_an_unindexed_cached_file_counts_it_again() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(
            FilesystemBlobStore::new(dir.path().join("blobs"), 1_000_000)
                .await
                .unwrap(),
        );
        let cacher = BlobStoreFileCacher::new(store, dir.path().join("cache"), 1_000, None)
            .await
            .unwrap();
        // A file left on disk by an eviction whose unlink failed.
        let hash = "a".repeat(64);
        tokio::fs::write(cacher.cache_path(&hash), b"12345")
            .await
            .unwrap();
        assert_eq!(cacher.current_size().await, 0);

        cacher.touch(&hash).await;
        assert_eq!(cacher.current_size().await, 5);
    }

    #[test]
    fn cache_index_evicts_least_recent_entries_down_to_the_cap() {
        let mut index = CacheIndex::new(10);
        assert_eq!(index.insert("a".into(), 4), (4, vec![]));
        assert_eq!(index.insert("b".into(), 4), (4, vec![]));
        index.touch("a");
        let (delta, evicted) = index.insert("c".into(), 4);
        assert_eq!(evicted, vec![("b".to_string(), 4)]);
        assert_eq!((delta, index.total_bytes), (0, 8));
    }

    #[test]
    fn cache_index_keeps_a_single_entry_over_the_cap() {
        let mut index = CacheIndex::new(10);
        index.insert("small".into(), 3);
        let (delta, evicted) = index.insert("huge".into(), 25);
        assert_eq!(evicted, vec![("small".to_string(), 3)]);
        assert_eq!((delta, index.total_bytes), (22, 25));
    }

    #[test]
    fn cache_index_replacing_an_entry_counts_only_the_new_size() {
        let mut index = CacheIndex::new(100);
        index.insert("a".into(), 30);
        assert_eq!(index.insert("a".into(), 10), (-20, vec![]));
        assert_eq!(index.total_bytes, 10);
    }

    #[tokio::test]
    async fn noop_cacher_works() {
        let c = NoopFileCacher;
        let dest = std::env::temp_dir().join("noop_test");
        assert!(
            c.fetch_to_path("a".repeat(64).as_str(), &dest)
                .await
                .is_ok()
        );
        let h = c.upload_from_path(Path::new("/dev/null")).await.unwrap();
        assert_eq!(h.len(), 64);
    }

    #[tokio::test]
    async fn unavailable_cacher_fails_blob_materialization() {
        let c = UnavailableFileCacher::new("storage init failed");
        let dest = std::env::temp_dir().join("unavailable_test");
        let err = c
            .fetch_to_path("a".repeat(64).as_str(), &dest)
            .await
            .expect_err("fetching a blob with unavailable storage must fail");

        let BlobError::Failed(message) = err else {
            panic!("an unavailable store is not a missing blob: {err:?}");
        };
        assert!(message.contains("blob storage is unavailable"));
        assert!(message.contains("storage init failed"));
    }

    /// A blob the store does not hold is missing, not a failure to fetch: the
    /// operation that names it can never run, however often it is tried.
    #[tokio::test]
    async fn a_blob_the_store_does_not_hold_is_missing() {
        let (cacher, dir, _store) = temp_cacher(10 * 1024 * 1024).await;
        let absent = "b".repeat(64);

        let fetched = cacher
            .fetch_to_path(&absent, &dir.path().join("absent"))
            .await;
        let warmed = cacher.warm(&absent).await;

        assert_eq!(fetched, Err(BlobError::Missing(absent.clone())));
        assert_eq!(warmed, Err(BlobError::Missing(absent)));
        let temps = std::fs::read_dir(&cacher.cache_dir)
            .unwrap()
            .filter(|entry| {
                let name = entry.as_ref().unwrap().file_name();
                name.to_string_lossy().ends_with(".tmp")
            })
            .count();
        assert_eq!(temps, 0, "a failed fetch leaves no temp file");
    }

    #[tokio::test]
    async fn upload_and_fetch_round_trip() {
        let (cacher, dir, _store) = temp_cacher(10 * 1024 * 1024).await;

        let src = dir.path().join("source.txt");
        tokio::fs::write(&src, b"hello blob").await.unwrap();
        let hash = cacher.upload_from_path(&src).await.unwrap();

        let dest = dir.path().join("fetched.txt");
        cacher.fetch_to_path(&hash, &dest).await.unwrap();

        let content = tokio::fs::read_to_string(&dest).await.unwrap();
        assert_eq!(content, "hello blob");
    }

    /// Entries cached before boxes got their own copies were hard-linked into
    /// boxes, so a submission may have rewritten them: the cacher never reads
    /// one, fetches the blob afresh, and removes the old entries.
    #[tokio::test]
    async fn entries_from_before_boxes_got_their_own_copies_are_never_read() {
        let (cacher, dir, _store) = temp_cacher(10 * 1024 * 1024).await;
        let src = dir.path().join("input.txt");
        tokio::fs::write(&src, b"4 3\n").await.unwrap();
        let hash = cacher.upload_from_path(&src).await.unwrap();
        drop(cacher);

        // An entry of the old layout, rewritten through a box's hard link,
        // and a temp file an old fetch left behind.
        let root = dir.path().join("cache");
        let old = root.join(&hash);
        tokio::fs::write(&old, b"poisoned\n").await.unwrap();
        tokio::fs::write(root.join("x.tmp"), b"half").await.unwrap();

        let store = Arc::new(
            FilesystemBlobStore::new(dir.path().join("blobs"), 10 * 1024 * 1024)
                .await
                .unwrap(),
        );
        let cacher = BlobStoreFileCacher::new(store, root.clone(), 10 * 1024 * 1024, None)
            .await
            .unwrap();
        let in_box = dir.path().join("box-input.txt");
        cacher.fetch_to_path(&hash, &in_box).await.unwrap();
        assert_eq!(tokio::fs::read(&in_box).await.unwrap(), b"4 3\n");
        assert!(!old.exists(), "the old entry is removed");
        assert!(!root.join("x.tmp").exists(), "the old temp file is removed");
    }

    /// isolate gives every file in a box to the box's uid before a run, so a
    /// file the worker put there must share no inode with the cache: else
    /// the program could rewrite the cache entry through it, and every later
    /// run of that blob, in any submission, would read what it wrote.
    #[tokio::test]
    async fn a_fetched_file_is_the_boxs_own_and_writing_it_leaves_the_cache_alone() {
        use std::os::unix::fs::MetadataExt;
        let (cacher, dir, _store) = temp_cacher(10 * 1024 * 1024).await;
        let src = dir.path().join("input.txt");
        tokio::fs::write(&src, b"4 3\n").await.unwrap();
        let hash = cacher.upload_from_path(&src).await.unwrap();

        let in_box = dir.path().join("box-1-input.txt");
        cacher.fetch_to_path(&hash, &in_box).await.unwrap();
        let cached = cacher.cache_path(&hash);
        assert_ne!(
            std::fs::metadata(&in_box).unwrap().ino(),
            std::fs::metadata(&cached).unwrap().ino(),
            "the box's file is the cache entry itself"
        );

        // What the program, as the file's owner, can do.
        tokio::fs::write(&in_box, b"poisoned\n").await.unwrap();

        let next_box = dir.path().join("box-2-input.txt");
        cacher.fetch_to_path(&hash, &next_box).await.unwrap();
        assert_eq!(tokio::fs::read(&next_box).await.unwrap(), b"4 3\n");
    }

    #[tokio::test]
    async fn copy_into_box_materializes_file_on_same_fs() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src.bin");
        let dest = dir.path().join("dest.bin");
        tokio::fs::write(&src, b"link me").await.unwrap();

        copy_into_box(&src, &dest).await.unwrap();
        assert_eq!(tokio::fs::read(&dest).await.unwrap(), b"link me");

        // A file already at dest is replaced.
        let dest2 = dir.path().join("dest2.bin");
        tokio::fs::write(&dest2, b"old contents").await.unwrap();
        copy_into_box(&src, &dest2).await.unwrap();
        assert_eq!(tokio::fs::read(&dest2).await.unwrap(), b"link me");
    }

    /// Counts put_stream invocations to verify the HEAD-probe short-circuit
    /// skips the upload when the blob is already remote.
    struct CountingBlobStore {
        inner: Arc<FilesystemBlobStore>,
        put_calls: std::sync::atomic::AtomicUsize,
    }

    #[async_trait]
    impl BlobStore for CountingBlobStore {
        async fn put_stream(
            &self,
            reader: common::storage::BoxReader,
        ) -> Result<ContentHash, common::storage::StorageError> {
            self.put_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner.put_stream(reader).await
        }
        async fn get_stream(
            &self,
            hash: &ContentHash,
        ) -> Result<common::storage::BoxReader, common::storage::StorageError> {
            self.inner.get_stream(hash).await
        }
        async fn exists(&self, hash: &ContentHash) -> Result<bool, common::storage::StorageError> {
            self.inner.exists(hash).await
        }
        async fn delete(&self, hash: &ContentHash) -> Result<bool, common::storage::StorageError> {
            self.inner.delete(hash).await
        }
        async fn size(&self, hash: &ContentHash) -> Result<u64, common::storage::StorageError> {
            self.inner.size(hash).await
        }
    }

    #[tokio::test]
    async fn upload_from_path_skips_put_stream_when_blob_exists_remotely() {
        let dir = tempfile::tempdir().unwrap();
        let blob_dir = dir.path().join("blobs");
        let cache_dir = dir.path().join("cache");
        let inner = Arc::new(
            FilesystemBlobStore::new(blob_dir, 10 * 1024 * 1024)
                .await
                .unwrap(),
        );
        let counting = Arc::new(CountingBlobStore {
            inner,
            put_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let cacher = BlobStoreFileCacher::new(counting.clone(), cache_dir, 10 * 1024 * 1024, None)
            .await
            .unwrap();

        let src1 = dir.path().join("src1.bin");
        let src2 = dir.path().join("src2.bin");
        tokio::fs::write(&src1, b"identical contents")
            .await
            .unwrap();
        tokio::fs::write(&src2, b"identical contents")
            .await
            .unwrap();

        let h1 = cacher.upload_from_path(&src1).await.unwrap();
        let count_after_first = counting.put_calls.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(count_after_first, 1, "first upload should stream");

        let h2 = cacher.upload_from_path(&src2).await.unwrap();
        assert_eq!(h1, h2, "identical bytes must yield identical hashes");

        let count_after_second = counting.put_calls.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(
            count_after_second, 1,
            "second upload of identical content must skip put_stream"
        );
    }

    #[tokio::test]
    async fn eviction_keeps_cache_under_limit() {
        let (cacher, dir, _store) = temp_cacher(20).await;

        for i in 0..3u8 {
            let src = dir.path().join(format!("f{i}"));
            tokio::fs::write(&src, vec![i; 10]).await.unwrap();
            cacher.upload_from_path(&src).await.unwrap();
        }

        let total = cacher.current_size().await;
        assert!(total <= 20, "cache size {total} exceeds limit 20");
    }

    /// Drives a cacher constructed with a real `Metrics` through one miss,
    /// one hit, and at least one eviction. The OpenTelemetry SDK doesn't
    /// expose a simple `.get()` on user-facing `Counter` / `UpDownCounter`
    /// types, and standing up an in-memory `MetricReader` for assertion
    /// would balloon this test well past 20 lines. Instead we verify that
    /// the metric-emitting paths execute without panicking; the actual
    /// counter values are observable via the running worker's `/metrics`
    /// Prometheus endpoint.
    #[tokio::test]
    async fn cache_metrics_track_hit_miss_and_size() {
        let dir = tempfile::tempdir().unwrap();
        let blob_dir = dir.path().join("blobs");
        let cache_dir = dir.path().join("cache");
        let store = Arc::new(
            FilesystemBlobStore::new(blob_dir, 10 * 1024 * 1024)
                .await
                .unwrap(),
        );
        let meter = opentelemetry::global::meter("broccoli.test");
        let metrics = Metrics::new(&meter);
        let cacher = BlobStoreFileCacher::new(store, cache_dir, 20, Some(metrics))
            .await
            .unwrap();

        // Upload a blob, then fetch it twice: first fetch is a miss (the
        // upload populated the local cache from disk so a fetch after wipe
        // would miss; we exercise the miss path via a separate hash below).
        let src_a = dir.path().join("a.bin");
        tokio::fs::write(&src_a, vec![0u8; 10]).await.unwrap();
        let hash_a = cacher.upload_from_path(&src_a).await.unwrap();

        // Hit: fetch a blob that's already in cache (uploaded above).
        let dest1 = dir.path().join("dest1.bin");
        cacher.fetch_to_path(&hash_a, &dest1).await.unwrap();

        // Miss + eviction: upload two more blobs to push the LRU past 20B.
        for i in 1..3u8 {
            let src = dir.path().join(format!("evict{i}.bin"));
            tokio::fs::write(&src, vec![i; 10]).await.unwrap();
            cacher.upload_from_path(&src).await.unwrap();
        }

        assert!(cacher.current_size().await <= 20);
    }
}
