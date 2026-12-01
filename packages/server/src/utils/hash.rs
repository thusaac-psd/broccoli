use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use anyhow::Result;
use argon2::{
    Argon2,
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
};

static DUMMY_HASH: OnceLock<String> = OnceLock::new();

pub fn hash_password(password: &str) -> Result<String> {
    let salt = SaltString::encode_b64(&rand::random::<[u8; argon2::RECOMMENDED_SALT_LEN]>())
        .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    let argon2 = Argon2::default();

    let password_hash = argon2
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| anyhow::anyhow!(e.to_string()))?
        .to_string();

    Ok(password_hash)
}

pub fn get_dummy_hash() -> &'static str {
    DUMMY_HASH.get_or_init(|| {
        hash_password("__broccoli_dummy__").expect("Failed to pre-compute dummy password hash")
    })
}

/// Whether `password` matches `password_hash`. No usable hash (an unknown
/// user, an account without a password, or a stored value that is not a
/// password hash) never matches, but costs the same check against a dummy
/// hash, so the time an answer takes does not tell the cases apart.
pub fn verify_password(password: &str, password_hash: Option<&str>) -> bool {
    let stored = password_hash.and_then(|hash| PasswordHash::new(hash).ok());
    let usable = stored.is_some();
    let hash = match stored {
        Some(hash) => hash,
        None => PasswordHash::new(get_dummy_hash()).expect("the dummy hash parses"),
    };
    let matches = Argon2::default()
        .verify_password(password.as_bytes(), &hash)
        .is_ok();
    matches && usable
}

pub fn generate_random_string() -> String {
    let mut key = [0u8; 32];
    rand::fill(&mut key);
    hex::encode(key)
}

/// Argon2 runs on its own threads, one per core, never on tokio's blocking
/// pool. It is deliberately slow (tens of milliseconds of CPU): on an async
/// worker it would stall every request scheduled there, and on the blocking
/// pool it would queue behind plugin calls, so a plugin flood would block
/// login. Jobs beyond the threads wait in the channel, holding no thread. A
/// job that panics ends that job, not its thread, and a job whose caller has
/// gone (its request timed out or its client hung up) is dropped unrun, so a
/// backlog never spends CPU on answers nobody reads.
static PASSWORD_POOL: std::sync::LazyLock<PasswordPool> =
    std::sync::LazyLock::new(|| PasswordPool::new(password_threads()));

type PasswordJob = Box<dyn FnOnce() + Send>;

/// Threads of the password pool: one per core.
fn password_threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
}

/// A sign-in whose password check would not start within this long of
/// arriving is refused at once ([`PasswordChecksBusy`]) instead of waiting:
/// half the request's budget, so a check that is admitted finishes well
/// inside the request timeout (`REQUEST_TIMEOUT`) and the gateways' own timeouts, and a
/// client that is refused learns it in milliseconds, not after a minute.
pub const SIGN_IN_WAIT_BUDGET: Duration = Duration::from_secs(crate::REQUEST_TIMEOUT.as_secs() / 2);

/// The password pool is too far behind to check a sign-in within
/// [`SIGN_IN_WAIT_BUDGET`]; `retry_after` is when the backlog ahead of it
/// will have shrunk enough.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PasswordChecksBusy {
    pub retry_after: Duration,
}

/// A queued job and whether its caller still waits for it.
struct Queued {
    work: PasswordJob,
    wanted: Box<dyn Fn() -> bool + Send>,
}

/// Threads that run argon2 jobs in arrival order, with the count of jobs
/// waiting and the measured cost of one, from which a new job's wait is
/// predicted.
struct PasswordPool {
    tx: std::sync::mpsc::Sender<Queued>,
    threads: usize,
    stats: Arc<PoolStats>,
}

#[derive(Default)]
struct PoolStats {
    /// Jobs sent and not yet taken by a thread.
    waiting: AtomicUsize,
    /// Moving average of one job's run time, in microseconds; 0 until a job
    /// has run, so nothing is refused before the cost is measured.
    job_micros: AtomicU64,
}

impl PoolStats {
    fn record(&self, ran: Duration) {
        let sample = u64::try_from(ran.as_micros()).unwrap_or(u64::MAX).max(1);
        let _ = self
            .job_micros
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |old| {
                Some(if old == 0 {
                    sample
                } else {
                    old - old / 8 + sample / 8
                })
            });
    }
}

impl PasswordPool {
    fn new(threads: usize) -> Self {
        let threads = threads.max(1);
        let (tx, rx) = std::sync::mpsc::channel::<Queued>();
        let rx = Arc::new(Mutex::new(rx));
        let stats = Arc::new(PoolStats::default());
        for _ in 0..threads {
            let rx = rx.clone();
            let stats = stats.clone();
            std::thread::Builder::new()
                .name("password-hash".into())
                .spawn(move || {
                    loop {
                        let job = rx.lock().unwrap_or_else(|e| e.into_inner()).recv();
                        let Ok(job) = job else { return };
                        stats.waiting.fetch_sub(1, Ordering::Relaxed);
                        if !(job.wanted)() {
                            continue;
                        }
                        let started = std::time::Instant::now();
                        // The job's result sender drops with it, so its
                        // caller gets an error.
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job.work));
                        stats.record(started.elapsed());
                    }
                })
                .expect("spawn a password hashing thread");
        }
        Self { tx, threads, stats }
    }

    /// How long a job sent now would wait before a thread takes it.
    fn predicted_wait(&self) -> Duration {
        predicted_wait(
            self.stats.waiting.load(Ordering::Relaxed),
            self.threads,
            Duration::from_micros(self.stats.job_micros.load(Ordering::Relaxed)),
        )
    }

    /// Queue `work`; the receiver answers its result. Dropping the receiver
    /// before a thread takes the job drops the job unrun.
    fn send<R: Send + 'static>(
        &self,
        work: impl FnOnce() -> R + Send + 'static,
    ) -> Result<tokio::sync::oneshot::Receiver<R>> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let tx = Arc::new(Mutex::new(Some(tx)));
        let probe = tx.clone();
        let queued = Queued {
            work: Box::new(move || {
                let result = work();
                if let Some(tx) = tx.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    let _ = tx.send(result);
                }
            }),
            wanted: Box::new(move || {
                probe
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_ref()
                    .is_some_and(|tx| !tx.is_closed())
            }),
        };
        self.stats.waiting.fetch_add(1, Ordering::Relaxed);
        if self.tx.send(queued).is_err() {
            self.stats.waiting.fetch_sub(1, Ordering::Relaxed);
            anyhow::bail!("password pool is gone");
        }
        Ok(rx)
    }

    async fn run<R: Send + 'static>(&self, work: impl FnOnce() -> R + Send + 'static) -> Result<R> {
        self.send(work)?
            .await
            .map_err(|_| anyhow::anyhow!("password task failed"))
    }
}

/// The wait of a job sent behind `waiting` others on `threads` threads, each
/// job taking `job`: the rounds of `threads` jobs ahead of it.
fn predicted_wait(waiting: usize, threads: usize, job: Duration) -> Duration {
    let rounds = u32::try_from(waiting / threads.max(1)).unwrap_or(u32::MAX);
    job.saturating_mul(rounds)
}

/// Whether a sign-in may queue for its password check: refused while the
/// predicted wait exceeds [`SIGN_IN_WAIT_BUDGET`], with a retry after the
/// excess, at least a second.
fn admit_sign_in(predicted: Duration) -> std::result::Result<(), PasswordChecksBusy> {
    match predicted.checked_sub(SIGN_IN_WAIT_BUDGET) {
        Some(excess) if !excess.is_zero() => Err(PasswordChecksBusy {
            retry_after: Duration::from_secs(excess.as_secs_f64().ceil() as u64)
                .max(Duration::from_secs(1)),
        }),
        _ => Ok(()),
    }
}

/// Run `work` on the password pool and await its result.
async fn on_password_pool<R: Send + 'static>(
    work: impl FnOnce() -> R + Send + 'static,
) -> Result<R> {
    PASSWORD_POOL.run(work).await
}

/// Why a sign-in's password check gave no answer.
#[derive(Debug, thiserror::Error)]
pub enum SignInCheckError {
    #[error("password checks are {:?} behind", .0.retry_after)]
    Busy(PasswordChecksBusy),
    #[error(transparent)]
    Failed(#[from] anyhow::Error),
}

/// [`verify_password`] for a sign-in, on the password pool: refused with
/// [`SignInCheckError::Busy`] instead of queued while the pool could not
/// start it within [`SIGN_IN_WAIT_BUDGET`].
pub async fn verify_sign_in_off_thread(
    password: String,
    password_hash: Option<String>,
) -> std::result::Result<bool, SignInCheckError> {
    admit_sign_in(PASSWORD_POOL.predicted_wait()).map_err(SignInCheckError::Busy)?;
    Ok(on_password_pool(move || verify_password(&password, password_hash.as_deref())).await?)
}

/// [`hash_password`] on the password pool.
pub async fn hash_password_off_thread(password: String) -> Result<String> {
    on_password_pool(move || hash_password(&password)).await?
}

/// [`hash_password`] for each of `passwords`, in order, several at once on the
/// password pool. At most half the pool's threads hash for one call, so a
/// bulk import never queues sign-ins behind more than a few of its hashes.
pub async fn hash_passwords_off_thread(passwords: Vec<String>) -> Result<Vec<String>> {
    use futures::{StreamExt, TryStreamExt};
    futures::stream::iter(passwords.into_iter().map(hash_password_off_thread))
        .buffered((password_threads() / 2).max(1))
        .try_collect()
        .await
}

/// Lowercase hex SHA-256 of `input`.
pub fn sha256_hex(input: impl AsRef<[u8]>) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(input.as_ref()))
}

/// Byte comparison whose running time does not depend on where the inputs
/// first differ.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_panicking_job_fails_its_caller_and_keeps_its_thread() {
        // One panic per pool thread: a pool that lost a thread per panic
        // would have none left, and the next job would fail to send.
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        for _ in 0..threads {
            assert!(
                on_password_pool(|| panic!("bug in a password job"))
                    .await
                    .is_err()
            );
        }
        assert_eq!(on_password_pool(|| 7).await.unwrap(), 7);
    }

    #[test]
    fn password_checks_run_while_the_blocking_pool_is_exhausted() {
        // A runtime whose only blocking thread is taken, as plugin calls
        // take every blocking thread under a flood.
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(1)
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let (release, held) = std::sync::mpsc::channel::<()>();
            let (started_tx, started) = tokio::sync::oneshot::channel();
            let blocker = tokio::task::spawn_blocking(move || {
                let _ = started_tx.send(());
                let _ = held.recv();
            });
            started.await.unwrap();
            let hash = hash_password_off_thread("secret".into()).await.unwrap();
            assert!(
                verify_sign_in_off_thread("secret".into(), Some(hash))
                    .await
                    .unwrap()
            );
            release.send(()).unwrap();
            blocker.await.unwrap();
        });
    }

    #[tokio::test]
    async fn a_job_whose_caller_has_gone_is_dropped_unrun() {
        let pool = PasswordPool::new(1);
        // Hold the only thread until the abandoned job is queued behind it.
        let (release, held) = std::sync::mpsc::channel::<()>();
        let (started_tx, started) = tokio::sync::oneshot::channel();
        let blocker = pool
            .send(move || {
                let _ = started_tx.send(());
                let _ = held.recv();
            })
            .unwrap();
        started.await.unwrap();
        let ran = Arc::new(AtomicUsize::new(0));
        let counted = ran.clone();
        let abandoned = pool
            .send(move || counted.fetch_add(1, Ordering::SeqCst))
            .unwrap();
        drop(abandoned);
        release.send(()).unwrap();
        blocker.await.unwrap();
        // Jobs run in arrival order on the one thread, so the abandoned job
        // was taken before this one.
        assert_eq!(pool.run(|| 7).await.unwrap(), 7);
        assert_eq!(ran.load(Ordering::SeqCst), 0, "the abandoned job ran");
        assert_eq!(pool.stats.waiting.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn the_wait_is_the_rounds_of_jobs_ahead() {
        let job = Duration::from_millis(100);
        assert_eq!(predicted_wait(0, 4, job), Duration::ZERO);
        assert_eq!(predicted_wait(3, 4, job), Duration::ZERO);
        assert_eq!(predicted_wait(4, 4, job), job);
        assert_eq!(predicted_wait(41, 4, job), job * 10);
        // Before any job has run the cost is unknown and nothing waits.
        assert_eq!(predicted_wait(10_000, 4, Duration::ZERO), Duration::ZERO);
    }

    #[test]
    fn a_sign_in_that_would_wait_past_the_budget_is_refused_with_the_excess() {
        assert_eq!(admit_sign_in(Duration::ZERO), Ok(()));
        assert_eq!(admit_sign_in(SIGN_IN_WAIT_BUDGET), Ok(()));
        assert_eq!(
            admit_sign_in(SIGN_IN_WAIT_BUDGET + Duration::from_millis(1)),
            Err(PasswordChecksBusy {
                retry_after: Duration::from_secs(1)
            })
        );
        assert_eq!(
            admit_sign_in(SIGN_IN_WAIT_BUDGET + Duration::from_millis(12_300)),
            Err(PasswordChecksBusy {
                retry_after: Duration::from_secs(13)
            })
        );
        assert!(SIGN_IN_WAIT_BUDGET < crate::REQUEST_TIMEOUT);
    }

    #[test]
    fn no_hash_never_matches_not_even_the_dummy_password() {
        assert!(!verify_password("__broccoli_dummy__", None));
        let hash = hash_password("secret").unwrap();
        assert!(verify_password("secret", Some(&hash)));
        assert!(!verify_password("wrong", Some(&hash)));
    }

    #[test]
    fn a_stored_hash_that_does_not_parse_never_matches() {
        for stored in ["", "not-an-argon2-hash"] {
            assert!(!verify_password("", Some(stored)), "{stored:?}");
        }
    }

    #[tokio::test]
    async fn bulk_hashes_come_back_in_the_order_of_their_passwords() {
        let passwords: Vec<String> = (0..9).map(|i| format!("password-{i}")).collect();
        let hashes = hash_passwords_off_thread(passwords.clone()).await.unwrap();
        assert_eq!(hashes.len(), passwords.len());
        for (password, hash) in passwords.iter().zip(&hashes) {
            assert!(verify_password(password, Some(hash)), "{password}");
        }
    }
}
