//! Shared reads: the answers of plugin routes that declare
//! `[server.routes.shared]`, computed once for every viewer of one class and
//! served from memory, with an `ETag`, until they are `max_age_ms` old or a
//! plugin config changes anywhere in the fleet.
//!
//! The handler of a shared read is called with a request built by
//! [`shared_request`]: no `auth`, no headers, no body, only the viewer's
//! class ([`SharedViewer`]: signed in or not, and the permissions held) and
//! the contest and problem the host resolved for the route. The cache key is
//! that request, whole. So an answer depends on nothing the key leaves out,
//! and two viewers share an answer exactly when the plugin could not have
//! told them apart: no viewer is served another's view, whatever the plugin
//! does.
//!
//! A cached answer is the state of the plugin's data when it was computed.
//! Serving it later shows older data, never newer, so a scoreboard freeze or
//! a hidden phase is never leaked by the cache; it only shows what it showed
//! up to `max_age_ms` late. A config write anywhere clears every replica's
//! plugin config cache ([`PluginConfigCache`]), and a shared answer is valid
//! only in the config cache generation it was computed in, so a board made
//! private stops being served at once. A write a plugin's own route accepts
//! here (an organizer revealing a frozen board), or a timer of it that runs
//! here, forgets that plugin's answers on this replica
//! ([`SharedReads::forget`]); other replicas serve theirs until they
//! are `max_age_ms` old.
//!
//! Concurrent requests for one key wait for one computation instead of each
//! running the handler: a poll burst at an expiry costs one call. An answer
//! that has only aged out is served to every request but the one that
//! computes its successor, so no viewer waits on the recomputation; an answer
//! is so served at most [`AGED_GRACE`] past `max_age_ms`. An answer of an
//! older config generation or plugin write epoch is never served: requests
//! wait for the new one, at most [`WAIT_CAP`]. When the computation they wait
//! for fails, every one of them is answered "busy, retry" at once rather
//! than computing again in turn; the proxy then serves the key's last good
//! answer in its place, marked stale, while it is within [`AGED_GRACE`] past
//! its age ([`SharedReads::last_good`]). A plugin's refusal (a client error) is not a
//! failure: it is the class's answer, kept and shared like any other. The answer is compressed once too, when it
//! is computed, and served compressed to every client that accepts gzip, so
//! a burst of thousands of viewers reloading a large board costs no
//! compression per request.
//!
//! What a client controls cannot grow the cache: the key holds only the
//! query parameters the route declares (`shared.query`), the proxy writes
//! resolved contest and problem ids into the path, and the cache keeps at
//! most [`MAX_BYTES`] of answers and [`MAX_KEYS`] keys, dropping the least
//! recently used past either and every entry past its grace.
//!
//! [`PluginConfigCache`]: crate::services::plugin_config_cache::PluginConfigCache

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use plugin_core::http::{PluginHttpRequest, SharedViewer};
use sha2::{Digest, Sha256};
use tokio::time::Instant;

/// Bytes of answers kept at most, bodies and their gzip together. Past it
/// the least recently used answers are dropped, to be computed again on
/// their next request: a contest's boards make a few megabytes, and the
/// bound keeps a client that reaches many keys from growing the cache.
pub const MAX_BYTES: usize = 256 << 20;

/// Keys kept at most, for the same reason; past it the least recently used
/// are dropped.
pub const MAX_KEYS: usize = 4096;

/// What a kept entry costs beside its bytes, so tiny answers count too.
const ENTRY_OVERHEAD: usize = 256;

/// How long past its `max_age` an answer is still served while its successor
/// is computed. Past it a request waits for the successor, so a computation
/// that keeps failing never leaves an old answer served without end; an
/// entry past it is dropped.
pub const AGED_GRACE: Duration = Duration::from_secs(30);

/// The longest a request waits for another request's computation of its
/// key. Past it the request is answered "busy, retry".
pub const WAIT_CAP: Duration = Duration::from_secs(5);

/// How soon after one computation of a broadcast answer began the next may
/// begin, when a live event retired it ([`live_owner`]): a request in
/// between waits for the end of this floor and reads the change then, so a
/// burst of events costs a broadcast key a few computations a second, never
/// one each.
pub const LIVE_FLOOR: Duration = Duration::from_millis(250);

/// What a shared read answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The answer every viewer of the class shares: its status, its JSON
    /// body, the body gzipped, and the body's entity tag.
    Shared {
        status: u16,
        body: Arc<[u8]>,
        gzip: Arc<[u8]>,
        etag: Arc<str>,
    },
    /// The answer of a listed route ([`plugin_core::manifest::RouteList`]),
    /// every viewer of the class shares, kept as JSON so each request is
    /// served its own page of it.
    Listed {
        status: u16,
        listed: Arc<crate::services::listed_rows::Listed>,
    },
    /// The answer depends on who asks: call the handler with the caller's
    /// full request.
    PerViewer,
    /// The plugin refused the class (a client error): its status and the
    /// body it refused with, which every viewer of the class, those who
    /// waited for the computation included, is refused with in turn.
    Refused {
        status: u16,
        body: Option<Arc<serde_json::Value>>,
    },
}

impl Answer {
    /// The shared answer of `status` and `body`, tagged by its content. It
    /// compresses and hashes the body: run it off the async workers.
    pub fn shared(status: u16, body: Vec<u8>) -> Self {
        let digest = Sha256::digest(&body);
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        std::io::Write::write_all(&mut gzip, &body).expect("gzip into memory");
        Self::Shared {
            status,
            gzip: gzip.finish().expect("gzip into memory").into(),
            etag: format!("\"{}\"", hex::encode(&digest[..16])).into(),
            body: body.into(),
        }
    }

    /// The listed answer of `status` and `listed`.
    pub fn listed(status: u16, listed: crate::services::listed_rows::Listed) -> Self {
        Self::Listed {
            status,
            listed: Arc::new(listed),
        }
    }
}

/// An answer the cache keeps: what it costs to keep, beside its slot.
pub trait Kept: Clone {
    /// The memory it holds.
    fn bytes(&self) -> usize;
}

impl Kept for Answer {
    fn bytes(&self) -> usize {
        ENTRY_OVERHEAD
            + match self {
                Answer::Shared { body, gzip, .. } => body.len() + gzip.len(),
                // Parsed JSON takes a few times its text's size.
                Answer::Listed { listed, .. } => listed.size() * 4,
                Answer::PerViewer => 0,
                Answer::Refused { body, .. } => body.as_ref().map_or(0, |b| b.to_string().len()),
            }
    }
}

/// The entity tag of an answer's gzip encoding: the answer's own tag with a
/// suffix, so a cache never takes one encoding's bytes for the other's.
pub fn gzip_etag(etag: &str) -> String {
    match etag.strip_suffix('"') {
        Some(open) => format!("{open}-gzip\""),
        None => format!("{etag}-gzip"),
    }
}

/// Why a shared read gave no answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Unserved<E> {
    /// This request's own computation failed.
    Failed(E),
    /// The computation this request waited for failed: it is answered the
    /// same "busy, retry" instead of computing again behind the others.
    /// `busy` tells whether that computation failed only because the server
    /// was busy ([`Failure::busy`]).
    LeaderFailed { busy: bool },
    /// The computation this request waited for ran past [`WAIT_CAP`].
    Waited,
}

/// Whether a read serves its answer aged while a request computes its
/// successor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aged {
    /// Served, for up to [`AGED_GRACE`] past its age, so requests do not
    /// queue behind the computation.
    Served,
    /// Never: requests wait for the successor, so no answer older than its
    /// `max_age` is served. For a read whose age bounds how late a change
    /// shows on another replica.
    Never,
}

/// What a failed computation says about the server's load.
pub trait Failure {
    /// Whether the computation failed only because the server was busy (it
    /// missed its deadline, or the database was busy or unreachable), never
    /// because of the work it was asked to do.
    fn busy(&self) -> bool;
}

struct Cached<A> {
    answer: A,
    /// When its computation began: it shows the plugin's data as of then.
    computed: Instant,
    /// How long it is served fresh after it was stored.
    max_age: Duration,
    /// When it stops being served fresh.
    until: Instant,
    /// The plugin config cache generation it was computed in.
    generation: u64,
    /// Its plugin's write epoch when the computation began.
    epoch: u64,
}

impl<A> Cached<A> {
    /// Whether it still shows what the plugin's config and writes left, aged
    /// or not, as of a request that read the owners' epoch `epoch`: its
    /// computation began after every forget that request saw. Epochs only
    /// grow, so one of a computation that began later is as current.
    fn current(&self, generation: u64, epoch: u64) -> bool {
        self.generation == generation && self.epoch >= epoch
    }

    /// Whether it is past even [`AGED_GRACE`]: never served again.
    fn expired(&self, now: Instant) -> bool {
        now >= self.until + AGED_GRACE
    }
}

/// One key's answer, the lock its one computation at a time holds, and how
/// its computations went.
struct SlotState<A> {
    answer: std::sync::Mutex<Option<Cached<A>>>,
    computing: tokio::sync::Mutex<()>,
    /// Computations finished, and whether the last of them failed
    /// (`Some`), only because the server was busy (`Some(true)`).
    outcome: std::sync::Mutex<(u64, Option<bool>)>,
    /// When it was last asked for, on the cache's clock of requests.
    last_used: AtomicU64,
}

impl<A> Default for SlotState<A> {
    fn default() -> Self {
        Self {
            answer: Default::default(),
            computing: Default::default(),
            outcome: Default::default(),
            last_used: Default::default(),
        }
    }
}

impl<A: Kept> SlotState<A> {
    /// The held answer if it is `current` and younger than its age or, when
    /// `aged` is allowed, than its age plus [`AGED_GRACE`].
    fn held(&self, generation: u64, epoch: u64, aged: bool) -> Option<A> {
        let now = Instant::now();
        let held = self
            .answer
            .lock()
            .expect("a shared read slot is never poisoned");
        held.as_ref()
            .filter(|c| {
                c.current(generation, epoch) && (now < c.until || (aged && !c.expired(now)))
            })
            .map(|c| c.answer.clone())
    }

    /// The bytes its answer holds.
    fn bytes(&self) -> usize {
        self.answer
            .lock()
            .expect("a shared read slot is never poisoned")
            .as_ref()
            .map_or(0, |c| c.answer.bytes())
    }

    /// Whether it holds nothing that may be served again.
    fn expired(&self, now: Instant) -> bool {
        self.answer
            .lock()
            .expect("a shared read slot is never poisoned")
            .as_ref()
            .is_none_or(|c| c.expired(now))
    }

    /// When the computation of its answer of generation `generation` began,
    /// whatever the epoch.
    fn began(&self, generation: u64) -> Option<Instant> {
        self.answer
            .lock()
            .expect("a shared read slot is never poisoned")
            .as_ref()
            .filter(|c| c.generation == generation)
            .map(|c| c.computed)
    }

    fn finished(&self) -> u64 {
        self.outcome
            .lock()
            .expect("a shared read slot is never poisoned")
            .0
    }

    /// Count a finished computation: `failed` is `None` when it succeeded,
    /// else whether it failed only because the server was busy.
    fn finish(&self, failed: Option<bool>) {
        let mut outcome = self
            .outcome
            .lock()
            .expect("a shared read slot is never poisoned");
        *outcome = (outcome.0 + 1, failed);
    }

    /// When a computation finished after `seen` of them had and the last one
    /// failed: whether it failed only because the server was busy.
    fn failed_since(&self, seen: u64) -> Option<bool> {
        let (finished, failed) = *self
            .outcome
            .lock()
            .expect("a shared read slot is never poisoned");
        failed.filter(|_| finished > seen)
    }
}

type Slot<A> = Arc<SlotState<A>>;

/// Every key's slot, the bytes their answers hold, and the clock of
/// requests that orders them by use.
struct Slots<A> {
    slots: HashMap<[u8; 32], Slot<A>>,
    bytes: usize,
    clock: u64,
}

impl<A> Default for Slots<A> {
    fn default() -> Self {
        Self {
            slots: HashMap::new(),
            bytes: 0,
            clock: 0,
        }
    }
}

impl<A: Kept> Slots<A> {
    /// Drop the slot of `key`, unless a request holds it.
    fn drop_idle(&mut self, key: &[u8; 32]) -> bool {
        let idle = self
            .slots
            .get(key)
            .is_some_and(|slot| Arc::strong_count(slot) == 1);
        if idle && let Some(slot) = self.slots.remove(key) {
            self.bytes -= slot.bytes();
        }
        idle
    }

    /// The least recently used slot no request holds, other than `keep`.
    fn least_recently_used(&self, keep: Option<&[u8; 32]>) -> Option<[u8; 32]> {
        self.slots
            .iter()
            .filter(|(key, slot)| Some(*key) != keep && Arc::strong_count(slot) == 1)
            .min_by_key(|(_, slot)| slot.last_used.load(Ordering::Relaxed))
            .map(|(key, _)| *key)
    }
}

/// The bounds a cache keeps to.
#[derive(Clone, Copy)]
struct Limits {
    bytes: usize,
    keys: usize,
}

/// See the module docs. Cheap to clone; clones share entries. The answers
/// it keeps are plugin routes' ([`Answer`]) unless it is made for another
/// shared read of the host's.
pub struct SharedReads<A = Answer> {
    slots: Arc<std::sync::Mutex<Slots<A>>>,
    /// Per owner of answers (a plugin, for a plugin's routes), how many
    /// writes here changed what its answers show.
    epochs: Arc<std::sync::Mutex<HashMap<String, u64>>>,
    limits: Limits,
}

impl<A> Clone for SharedReads<A> {
    fn clone(&self) -> Self {
        Self {
            slots: self.slots.clone(),
            epochs: self.epochs.clone(),
            limits: self.limits,
        }
    }
}

impl<A: Kept> Default for SharedReads<A> {
    fn default() -> Self {
        Self::with_limits(MAX_BYTES, MAX_KEYS)
    }
}

impl<A: Kept> SharedReads<A> {
    fn with_limits(bytes: usize, keys: usize) -> Self {
        Self {
            slots: Default::default(),
            epochs: Default::default(),
            limits: Limits { bytes, keys },
        }
    }

    /// The answer of `handler` of `plugin` to `request` (built by
    /// [`shared_request`]): the cached one while it is younger than
    /// `max_age` and from config generation `generation`, else what
    /// `compute` answers, cached unless it is an error. Concurrent callers
    /// of one key wait for one `compute`, at most [`WAIT_CAP`]; if it fails,
    /// each of them is answered [`Unserved::LeaderFailed`] instead of
    /// computing again in turn. A server that hears of no config changes
    /// (`generation` is `None`) caches nothing.
    pub async fn get_or_compute<E: Failure, F>(
        &self,
        plugin: &str,
        handler: &str,
        request: &PluginHttpRequest,
        max_age: Duration,
        generation: Option<u64>,
        compute: F,
    ) -> Result<A, Unserved<E>>
    where
        F: AsyncFnOnce() -> Result<A, E>,
    {
        let Some(generation) = generation else {
            return compute().await.map_err(Unserved::Failed);
        };
        // Only a broadcast key's reads are retired by live events: every
        // other class keeps its one computation per `max_age`, whatever the
        // rate of events, and a key's reads are few.
        let live = request
            .contest
            .as_ref()
            .filter(|c| c.broadcast.is_some())
            .map(|c| live_owner(plugin, c.id));
        let owners: Vec<&str> = std::iter::once(plugin).chain(live.as_deref()).collect();
        let floor = if live.is_some() {
            LIVE_FLOOR
        } else {
            Duration::ZERO
        };
        self.compute_keyed(
            &owners,
            key(plugin, handler, request),
            max_age,
            generation,
            Aged::Served,
            floor,
            compute,
        )
        .await
    }

    /// The answer kept under `key`, owned by each of `owners` (whose
    /// [`Self::forget`] retires it): the cached one while it is younger
    /// than `max_age` and from generation `generation`, else what `compute`
    /// answers, cached unless it is an error, with the same one computation
    /// for concurrent callers as [`Self::get_or_compute`]. `aged` says
    /// whether those callers are served the aged answer meanwhile.
    pub async fn get_or_compute_keyed<E: Failure, F>(
        &self,
        owners: &[&str],
        key: [u8; 32],
        max_age: Duration,
        generation: u64,
        aged: Aged,
        compute: F,
    ) -> Result<A, Unserved<E>>
    where
        F: AsyncFnOnce() -> Result<A, E>,
    {
        self.compute_keyed(
            owners,
            key,
            max_age,
            generation,
            aged,
            Duration::ZERO,
            compute,
        )
        .await
    }

    /// [`Self::get_or_compute_keyed`], with no computation beginning sooner
    /// than `floor` after the one before it of the same generation: a
    /// request that finds the answer retired sooner waits for the end of the
    /// floor, then reads it as any other.
    #[allow(clippy::too_many_arguments)]
    async fn compute_keyed<E: Failure, F>(
        &self,
        owners: &[&str],
        key: [u8; 32],
        max_age: Duration,
        generation: u64,
        aged: Aged,
        floor: Duration,
        compute: F,
    ) -> Result<A, Unserved<E>>
    where
        F: AsyncFnOnce() -> Result<A, E>,
    {
        let slot = self.slot(key);
        // Every owner's count only grows, so their sum grows exactly when
        // one of them is forgotten.
        let epoch = owners.iter().map(|owner| self.write_epoch(owner)).sum();
        if let Some(fresh) = slot.held(generation, epoch, false) {
            return Ok(fresh);
        }
        if let Some(began) = slot.began(generation)
            && began + floor > Instant::now()
        {
            tokio::time::sleep_until(began + floor).await;
            if let Some(fresh) = slot.held(generation, epoch, false) {
                return Ok(fresh);
            }
        }
        let computing = match slot.computing.try_lock() {
            Ok(computing) => computing,
            // Another request computes the successor: an answer that has
            // only aged out is served meanwhile where `aged` allows it, else
            // this one waits for it.
            Err(_) => {
                if aged == Aged::Served
                    && let Some(aged) = slot.held(generation, epoch, true)
                {
                    return Ok(aged);
                }
                let seen = slot.finished();
                let computing = tokio::time::timeout(WAIT_CAP, slot.computing.lock())
                    .await
                    .map_err(|_| Unserved::Waited)?;
                if let Some(busy) = slot.failed_since(seen) {
                    return Err(Unserved::LeaderFailed { busy });
                }
                computing
            }
        };
        // What a computation that held the lock before this one left.
        if let Some(fresh) = slot.held(generation, epoch, false) {
            return Ok(fresh);
        }
        let started = Instant::now();
        let outcome = compute().await;
        slot.finish(outcome.as_ref().err().map(Failure::busy));
        let answer = outcome.map_err(Unserved::Failed)?;
        self.store(
            &key,
            &slot,
            Cached {
                answer: answer.clone(),
                computed: started,
                max_age,
                until: Instant::now() + max_age,
                generation,
                epoch,
            },
        );
        drop(computing);
        Ok(answer)
    }

    /// Forget `owner`'s answers: for a plugin, a route of it accepted a
    /// write, or a timer of it ran, which may change what they show. A
    /// computation already running when it is forgotten is not served
    /// afterwards either.
    pub fn forget(&self, owner: &str) {
        *self
            .epochs
            .lock()
            .expect("shared read epochs are never poisoned")
            .entry(owner.to_owned())
            .or_default() += 1;
    }

    /// How many times `owner`'s answers were forgotten here; what else is
    /// computed from a plugin's data (its visibility answers,
    /// [`crate::visibility::PluginAnswers`]) is filed under it, so one
    /// forget retires both.
    pub fn write_epoch(&self, owner: &str) -> u64 {
        self.epochs
            .lock()
            .expect("shared read epochs are never poisoned")
            .get(owner)
            .copied()
            .unwrap_or(0)
    }

    /// Forget every answer: each key is computed again on its next request.
    pub fn clear(&self) {
        let mut slots = self.lock();
        slots.slots.clear();
        slots.bytes = 0;
    }

    /// The bytes the kept answers hold.
    pub fn bytes(&self) -> usize {
        self.lock().bytes
    }

    /// How many keys are kept.
    pub fn keys(&self) -> usize {
        self.lock().slots.len()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Slots<A>> {
        self.slots
            .lock()
            .expect("shared read slots are never poisoned")
    }

    /// The slot of `key`, made if it is new. A new key first drops the
    /// entries past [`AGED_GRACE`], then the least recently used while the
    /// keys are at their bound.
    fn slot(&self, key: [u8; 32]) -> Slot<A> {
        let mut slots = self.lock();
        slots.clock += 1;
        let now = slots.clock;
        if !slots.slots.contains_key(&key) {
            let clock = Instant::now();
            let expired: Vec<[u8; 32]> = slots
                .slots
                .iter()
                .filter(|(_, slot)| slot.expired(clock))
                .map(|(key, _)| *key)
                .collect();
            for old in expired {
                slots.drop_idle(&old);
            }
            while slots.slots.len() >= self.limits.keys {
                let Some(old) = slots.least_recently_used(None) else {
                    break;
                };
                slots.drop_idle(&old);
            }
        }
        let slot = slots.slots.entry(key).or_default().clone();
        slot.last_used.store(now, Ordering::Relaxed);
        slot
    }

    /// Keep `entry` in `slot` (the slot of `key`), then drop the least
    /// recently used answers while the cache holds more than its bytes. A
    /// slot dropped while it was computed keeps nothing: its answer went to
    /// the requests that waited for it.
    fn store(&self, key: &[u8; 32], slot: &Slot<A>, entry: Cached<A>) {
        let mut slots = self.lock();
        if !slots
            .slots
            .get(key)
            .is_some_and(|kept| Arc::ptr_eq(kept, slot))
        {
            return;
        }
        let before = slot.bytes();
        let bytes = entry.answer.bytes();
        *slot
            .answer
            .lock()
            .expect("a shared read slot is never poisoned") = Some(entry);
        slots.bytes = slots.bytes - before + bytes;
        while slots.bytes > self.limits.bytes {
            let Some(old) = slots.least_recently_used(Some(key)) else {
                break;
            };
            slots.drop_idle(&old);
        }
        if slots.bytes > self.limits.bytes {
            // Larger than the whole cache: served, never kept.
            *slot
                .answer
                .lock()
                .expect("a shared read slot is never poisoned") = None;
            slots.bytes -= bytes;
        }
    }
}

impl SharedReads<Answer> {
    /// The last shared answer of `handler` of `plugin` to `request` computed
    /// in config generation `generation`, and its age (from when its
    /// computation began), while that age is within [`AGED_GRACE`] past its
    /// `max_age`, whatever writes came since: what a
    /// request whose computation failed or ran out of time is served, marked
    /// stale, in place of "busy, retry". The key is the viewer's class, so
    /// it is what that class was shown, only older; an answer of another
    /// config generation (a board made private) is never served so.
    pub fn last_good(
        &self,
        plugin: &str,
        handler: &str,
        request: &PluginHttpRequest,
        generation: Option<u64>,
    ) -> Option<(Answer, Duration)> {
        let generation = generation?;
        let slot = self
            .lock()
            .slots
            .get(&key(plugin, handler, request))
            .cloned()?;
        let now = Instant::now();
        let held = slot
            .answer
            .lock()
            .expect("a shared read slot is never poisoned");
        held.as_ref()
            .filter(|c| {
                c.generation == generation
                    && now.saturating_duration_since(c.computed) < c.max_age + AGED_GRACE
                    && matches!(c.answer, Answer::Shared { .. })
            })
            .map(|c| (c.answer.clone(), now.saturating_duration_since(c.computed)))
    }
}

/// What a plugin's live event in contest `contest_id` retires
/// ([`SharedReads::forget`]): the plugin's shared answers about that contest
/// to a broadcast key, and nothing else of the plugin's (its answers to
/// every other class of viewer, about other contests, its visibility
/// answers). A plugin announces an event when what its pages show has
/// changed, so an overlay that hears it reads the change at once, never a
/// copy made before it, at most one computation per [`LIVE_FLOOR`]. Every
/// replica hears every event ([`forget_on_live_signal`]).
pub fn live_owner(plugin: &str, contest_id: i32) -> String {
    format!("{plugin}#live:{contest_id}")
}

/// Forget the shared answers a live signal retires ([`live_owner`]):
/// `<plugin>.<name>` in a contest retires the plugin's broadcast answers
/// about that contest on this replica; a reset, after which events may have
/// been missed, retires every answer. Called as each signal is read, before
/// any stream is sent it ([`crate::services::live_events::LiveEvents::observe`]),
/// so a page that hears an event never reads a copy made before it.
pub fn forget_on_live_signal(reads: &SharedReads, signal: &crate::services::live_events::Signal) {
    use crate::services::live_events::Signal;
    match signal {
        Signal::Event(delivered) => {
            if let (Some((plugin, _)), Some(contest_id)) = (
                delivered.event.topic.split_once('.'),
                delivered.event.contest_id,
            ) {
                reads.forget(&live_owner(plugin, contest_id));
            }
        }
        Signal::Reset => reads.clear(),
        _ => {}
    }
}

/// The cache key of a shared read: the plugin, its handler and the request
/// the handler sees, whole.
fn key(plugin: &str, handler: &str, request: &PluginHttpRequest) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for part in [plugin.as_bytes(), handler.as_bytes()] {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part);
    }
    // Serialized with sorted maps, so equal requests hash alike.
    let canonical = serde_json::to_value(request).expect("a request serializes");
    hasher.update(canonical.to_string().as_bytes());
    hasher.finalize().into()
}

/// The request a shared read's handler is called with: the caller's full
/// `request` without anything that tells viewers of one class apart, and
/// with only the query parameters the route declares (`query`). Its
/// `auth`, headers and body are dropped and `viewer` names the class. The
/// proxy has already put the resolved contest and problem ids in its path
/// parameters, so two spellings of one id are one request.
pub fn shared_request(request: &PluginHttpRequest, query: &[String]) -> PluginHttpRequest {
    let mut permissions = request
        .auth
        .as_ref()
        .map(|auth| auth.permissions.clone())
        .unwrap_or_default();
    permissions.sort();
    permissions.dedup();
    PluginHttpRequest {
        method: request.method.clone(),
        path: request.path.clone(),
        params: request.params.clone(),
        query: request
            .query
            .iter()
            .filter(|(name, _)| query.contains(name))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect(),
        headers: HashMap::new(),
        body: None,
        auth: None,
        contest: request.contest.clone(),
        problem_id: request.problem_id,
        viewer: Some(SharedViewer {
            signed_in: request.auth.is_some(),
            permissions,
        }),
    }
}

/// Whether `accept_encoding` (the request's `Accept-Encoding`) accepts gzip:
/// it names `gzip` (or `*`) without `q=0`.
pub fn accepts_gzip(accept_encoding: Option<&str>) -> bool {
    accept_encoding.is_some_and(|header| {
        header.split(',').any(|coding| {
            let mut parts = coding.split(';').map(str::trim);
            let name = parts.next().unwrap_or_default();
            let refused = parts.any(|p| {
                p.strip_prefix("q=")
                    .and_then(|q| q.parse::<f32>().ok())
                    .is_some_and(|q| q == 0.0)
            });
            (name.eq_ignore_ascii_case("gzip") || name == "*") && !refused
        })
    })
}

/// Whether `if_none_match` (the request's `If-None-Match`) names `etag`:
/// the client already holds the answer.
pub fn matches(if_none_match: Option<&str>, etag: &str) -> bool {
    // `If-None-Match` compares weakly: a weak tag matches its strong twin.
    let etag = etag.trim_start_matches("W/");
    if_none_match.is_some_and(|header| {
        header
            .split(',')
            .map(|tag| tag.trim().trim_start_matches("W/"))
            .any(|tag| tag == etag || tag == "*")
    })
}

#[cfg(test)]
impl Failure for () {
    fn busy(&self) -> bool {
        false
    }
}

/// A test computation's failure: `"busy"` is the server's load, any other
/// text a failure of the work.
#[cfg(test)]
impl Failure for &str {
    fn busy(&self) -> bool {
        *self == "busy"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extractors::auth::AuthUser;
    use plugin_core::http::PluginHttpAuth;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    fn user(id: i32, permissions: &[&str]) -> AuthUser {
        AuthUser {
            user_id: id,
            session_id: 0,
            username: format!("u{id}"),
            roles: vec![],
            permissions: permissions.iter().map(|p| p.to_string()).collect(),
        }
    }

    fn full_request(caller: Option<&AuthUser>) -> PluginHttpRequest {
        PluginHttpRequest {
            method: "GET".into(),
            path: "/board/7".into(),
            params: HashMap::from([("contest_id".into(), "7".into())]),
            query: HashMap::new(),
            headers: HashMap::from([(
                "x-viewer".into(),
                format!("{:?}", caller.map(|c| c.user_id)),
            )]),
            body: None,
            auth: caller.map(|c| PluginHttpAuth {
                user_id: c.user_id,
                username: c.username.clone(),
                roles: c.roles.clone(),
                permissions: c.permissions.clone(),
            }),
            contest: None,
            problem_id: None,
            viewer: None,
        }
    }

    /// The handler of a shared read cannot tell two viewers of one class
    /// apart: the request it gets names neither, so viewers holding the same
    /// permissions get one request, and one key; a viewer of another class
    /// (signed out, or holding other permissions) gets another.
    #[test]
    fn a_shared_read_names_no_viewer_and_keys_by_the_class_alone() {
        let alice = user(1, &["submission:submit"]);
        let bob = user(2, &["submission:submit"]);
        let staff = user(3, &["contest:manage", "submission:submit"]);
        let of = |caller: Option<&AuthUser>| shared_request(&full_request(caller), &[]);

        let for_alice = of(Some(&alice));
        assert!(
            for_alice.auth.is_none() && for_alice.headers.is_empty() && for_alice.body.is_none()
        );
        assert_eq!(for_alice.user_id(), None);
        assert!(for_alice.is_signed_in() && !for_alice.is_staff());
        assert!(of(Some(&staff)).is_staff());

        let k = |r: &PluginHttpRequest| key("plugin-a", "board", r);
        assert_eq!(k(&for_alice), k(&of(Some(&bob))));
        assert_ne!(k(&for_alice), k(&of(Some(&staff))));
        assert_ne!(k(&for_alice), k(&of(None)));
        assert_ne!(k(&for_alice), key("plugin-a", "other", &for_alice));
        assert_ne!(k(&for_alice), key("plugin-b", "board", &for_alice));
        // A permission list's order is not a class of its own.
        let reordered = user(4, &["submission:submit", "contest:manage"]);
        assert_eq!(k(&of(Some(&staff))), k(&of(Some(&reordered))));
    }

    /// Equal requests key alike, however their maps happen to iterate: the
    /// key serializes them sorted. (A `serde_json` built with
    /// `preserve_order` would key them by insertion order and fail this.)
    #[test]
    fn equal_requests_key_alike_whatever_order_their_maps_were_built_in() {
        let request = |order: &mut dyn Iterator<Item = usize>| {
            let mut r = shared_request(&full_request(None), &[]);
            r.query = order.map(|i| (format!("k{i}"), i.to_string())).collect();
            r
        };
        let forward = request(&mut (0..64));
        let backward = request(&mut (0..64).rev());
        assert_eq!(key("p", "h", &forward), key("p", "h", &backward));
    }

    /// One computation serves every request of a key until it is
    /// `max_age` old, or until a config change moves the generation.
    #[tokio::test(start_paused = true)]
    async fn an_answer_is_served_until_it_is_old_or_a_config_changes() {
        let reads: SharedReads = SharedReads::default();
        let request = shared_request(&full_request(None), &[]);
        let calls = AtomicUsize::new(0);
        let read = |generation: Option<u64>| {
            let (reads, request, calls) = (&reads, &request, &calls);
            async move {
                reads
                    .get_or_compute::<(), _>(
                        "p",
                        "h",
                        request,
                        Duration::from_secs(2),
                        generation,
                        async || {
                            let n = calls.fetch_add(1, Ordering::SeqCst);
                            Ok(Answer::shared(200, format!("{n}").into_bytes()))
                        },
                    )
                    .await
                    .unwrap()
            }
        };
        let first = read(Some(0)).await;
        assert_eq!(read(Some(0)).await, first);
        tokio::time::advance(Duration::from_millis(1999)).await;
        assert_eq!(read(Some(0)).await, first);
        tokio::time::advance(Duration::from_millis(1)).await;
        let second = read(Some(0)).await;
        assert_ne!(second, first);
        assert_ne!(read(Some(1)).await, second, "a config change clears it");
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    /// A write a plugin's route accepted forgets that plugin's answers and
    /// no other's.
    #[tokio::test(start_paused = true)]
    async fn a_plugins_write_forgets_its_answers_alone() {
        let reads: SharedReads = SharedReads::default();
        let request = shared_request(&full_request(None), &[]);
        let calls = AtomicUsize::new(0);
        let read = |plugin: &'static str| {
            let (reads, request, calls) = (&reads, &request, &calls);
            async move {
                reads
                    .get_or_compute::<(), _>(
                        plugin,
                        "h",
                        request,
                        Duration::from_secs(60),
                        Some(0),
                        async || {
                            Ok(Answer::shared(
                                200,
                                format!("{}", calls.fetch_add(1, Ordering::SeqCst)).into_bytes(),
                            ))
                        },
                    )
                    .await
                    .unwrap()
            }
        };
        let (a, b) = (read("plugin-a").await, read("plugin-b").await);
        reads.forget("plugin-a");
        assert_ne!(read("plugin-a").await, a);
        assert_eq!(read("plugin-b").await, b);
    }

    fn in_contest(id: i32, broadcast: bool) -> PluginHttpRequest {
        let mut request = full_request(None);
        request.contest = Some(broccoli_server_sdk::types::RouteContest {
            id,
            contest_type: None,
            is_public: true,
            phase: broccoli_server_sdk::types::ContestPhase::Running,
            participant: false,
            broadcast: broadcast.then_some(broccoli_server_sdk::types::BroadcastScope::Overlay),
            results_held: None,
            results_hold: None,
        });
        shared_request(&request, &[])
    }

    fn board_event(contest_id: i32) -> crate::services::live_events::Signal {
        crate::services::live_events::Signal::Event(std::sync::Arc::new(
            crate::services::live_events::Delivered {
                id: crate::services::live_events::EntryId::parse("1-0").unwrap(),
                event: crate::services::live_events::LiveEvent {
                    topic: "plugin-a.board".into(),
                    contest_id: Some(contest_id),
                    audience: crate::services::live_events::Audience::Contest,
                    subject: None,
                },
            },
        ))
    }

    /// Reads of `reads` that answer how many computations ran before them.
    fn counting(
        reads: &SharedReads,
        calls: &std::sync::Arc<AtomicUsize>,
    ) -> impl Fn(&'static str, PluginHttpRequest) -> std::pin::Pin<Box<dyn Future<Output = Answer>>>
    {
        let (reads, calls) = (reads.clone(), calls.clone());
        move |plugin, request| {
            let (reads, calls) = (reads.clone(), calls.clone());
            Box::pin(async move {
                reads
                    .get_or_compute::<(), _>(
                        plugin,
                        "h",
                        &request,
                        Duration::from_secs(60),
                        Some(0),
                        async || {
                            Ok(Answer::shared(
                                200,
                                format!("{}", calls.fetch_add(1, Ordering::SeqCst)).into_bytes(),
                            ))
                        },
                    )
                    .await
                    .unwrap()
            })
        }
    }

    /// A plugin's live event in a contest retires the plugin's answers about
    /// that contest to a broadcast key, and none to another class of viewer
    /// (they keep one computation per `max_age`), about another contest, or
    /// of another plugin.
    #[tokio::test]
    async fn a_live_event_forgets_the_plugins_broadcast_answers_about_its_contest_alone() {
        let reads: SharedReads = SharedReads::default();
        let calls = std::sync::Arc::new(AtomicUsize::new(0));
        let read = counting(&reads, &calls);
        let (air7, air8, page7) = (
            in_contest(7, true),
            in_contest(8, true),
            in_contest(7, false),
        );
        let a7 = read("plugin-a", air7.clone()).await;
        let a8 = read("plugin-a", air8.clone()).await;
        let page = read("plugin-a", page7.clone()).await;
        let b7 = read("plugin-b", air7.clone()).await;

        forget_on_live_signal(&reads, &board_event(7));

        assert_ne!(read("plugin-a", air7.clone()).await, a7);
        assert_eq!(read("plugin-a", air8).await, a8);
        assert_eq!(read("plugin-a", page7).await, page);
        assert_eq!(read("plugin-b", air7).await, b7);
    }

    /// A burst of events costs a broadcast key one computation per
    /// `LIVE_FLOOR`: a read in between waits for the floor's end and then
    /// reads the change, never the copy from before the event.
    #[tokio::test(start_paused = true)]
    async fn a_burst_of_events_recomputes_a_broadcast_answer_once_per_floor() {
        let reads: SharedReads = SharedReads::default();
        let calls = std::sync::Arc::new(AtomicUsize::new(0));
        let read = counting(&reads, &calls);
        let air = in_contest(7, true);
        let first = read("plugin-a", air.clone()).await;
        let began = tokio::time::Instant::now();
        for _ in 0..10 {
            forget_on_live_signal(&reads, &board_event(7));
        }
        let (one, two) = tokio::join!(read("plugin-a", air.clone()), read("plugin-a", air.clone()));
        assert!(began.elapsed() >= LIVE_FLOOR, "{:?}", began.elapsed());
        assert_ne!(one, first);
        assert_eq!(one, two, "the reads in one floor share one computation");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    /// Events reach the shared answers before any stream: a page that hears
    /// an event reads after its answers were retired.
    #[tokio::test]
    async fn an_event_retires_answers_before_any_stream_hears_it() {
        let reads: SharedReads = SharedReads::default();
        let live = crate::services::live_events::LiveEvents::disabled();
        let observed = reads.clone();
        live.observe(move |signal| forget_on_live_signal(&observed, signal));
        let before = reads.write_epoch(&live_owner("plugin-a", 7));
        let mut stream = live.subscribe();
        let watched = reads.clone();
        let hearing = tokio::spawn(async move {
            let _ = stream.recv().await;
            watched.write_epoch(&live_owner("plugin-a", 7))
        });
        live.deliver_for_tests(board_event(7));
        assert_eq!(hearing.await.unwrap(), before + 1);
    }

    /// While an answer that has only aged out is recomputed, every other
    /// request gets it as it was, at once; an answer a config change made
    /// out of date is never served so: requests wait for the new one.
    #[tokio::test(start_paused = true)]
    async fn an_aged_answer_is_served_while_its_successor_is_computed() {
        let reads: SharedReads = SharedReads::default();
        let request = shared_request(&full_request(None), &[]);
        let answer = |n: &str| Answer::shared(200, n.as_bytes().to_vec());
        let read = |generation: u64,
                    body: &'static str,
                    release: Option<tokio::sync::watch::Receiver<bool>>| {
            let (reads, request) = (reads.clone(), request.clone());
            tokio::spawn(async move {
                reads
                    .get_or_compute::<(), _>(
                        "p",
                        "h",
                        &request,
                        Duration::from_secs(2),
                        Some(generation),
                        async move || {
                            if let Some(mut release) = release {
                                release.wait_for(|r| *r).await.unwrap();
                            }
                            Ok(Answer::shared(200, body.as_bytes().to_vec()))
                        },
                    )
                    .await
                    .unwrap()
            })
        };
        assert_eq!(read(0, "first", None).await.unwrap(), answer("first"));
        tokio::time::advance(Duration::from_secs(3)).await;

        // The successor's computation holds; a request meanwhile gets the
        // aged answer without waiting.
        let (release, released) = tokio::sync::watch::channel(false);
        let computing = read(0, "second", Some(released));
        tokio::task::yield_now().await;
        assert_eq!(read(0, "unused", None).await.unwrap(), answer("first"));
        release.send_replace(true);
        assert_eq!(computing.await.unwrap(), answer("second"));
        assert_eq!(read(0, "unused", None).await.unwrap(), answer("second"));

        // A config change: the held answer is out of date, so a request
        // waits for the computation that is under way.
        let (release, released) = tokio::sync::watch::channel(false);
        let computing = read(1, "third", Some(released));
        tokio::task::yield_now().await;
        let waiting = read(1, "unused", None);
        tokio::task::yield_now().await;
        assert!(
            !waiting.is_finished(),
            "an out-of-date answer is not served"
        );
        release.send_replace(true);
        assert_eq!(computing.await.unwrap(), answer("third"));
        assert_eq!(waiting.await.unwrap(), answer("third"));
    }

    /// A read that never serves its answer aged makes the requests that
    /// come while its successor is computed wait for that successor, so no
    /// request is served an answer older than its age.
    #[tokio::test(start_paused = true)]
    async fn a_read_without_grace_waits_for_its_successor() {
        let reads: SharedReads = SharedReads::default();
        let answer = |n: &str| Answer::shared(200, n.as_bytes().to_vec());
        let read = |body: &'static str, release: Option<tokio::sync::watch::Receiver<bool>>| {
            let reads = reads.clone();
            tokio::spawn(async move {
                reads
                    .get_or_compute_keyed::<(), _>(
                        &["owner"],
                        [7; 32],
                        Duration::from_secs(2),
                        0,
                        Aged::Never,
                        async move || {
                            if let Some(mut release) = release {
                                release.wait_for(|r| *r).await.unwrap();
                            }
                            Ok(Answer::shared(200, body.as_bytes().to_vec()))
                        },
                    )
                    .await
                    .unwrap()
            })
        };
        assert_eq!(read("first", None).await.unwrap(), answer("first"));
        tokio::time::advance(Duration::from_secs(3)).await;

        let (release, released) = tokio::sync::watch::channel(false);
        let computing = read("second", Some(released));
        tokio::task::yield_now().await;
        let waiting = read("unused", None);
        tokio::task::yield_now().await;
        assert!(!waiting.is_finished(), "an aged answer is not served");
        release.send_replace(true);
        assert_eq!(computing.await.unwrap(), answer("second"));
        assert_eq!(waiting.await.unwrap(), answer("second"));
    }

    /// Requests that arrive while an answer is computed wait for it.
    #[tokio::test(start_paused = true)]
    async fn concurrent_requests_of_one_key_share_one_computation() {
        let reads: SharedReads = SharedReads::default();
        let request = shared_request(&full_request(None), &[]);
        let calls = Arc::new(AtomicUsize::new(0));
        let (release, released) = tokio::sync::watch::channel(false);
        let reads_of = (0..8).map(|_| {
            let (reads, request, calls, mut released) = (
                reads.clone(),
                request.clone(),
                calls.clone(),
                released.clone(),
            );
            tokio::spawn(async move {
                reads
                    .get_or_compute::<(), _>(
                        "p",
                        "h",
                        &request,
                        Duration::from_secs(2),
                        Some(0),
                        async move || {
                            calls.fetch_add(1, Ordering::SeqCst);
                            released.wait_for(|r| *r).await.unwrap();
                            Ok(Answer::shared(200, b"board".to_vec()))
                        },
                    )
                    .await
                    .unwrap()
            })
        });
        let tasks: Vec<_> = reads_of.collect();
        tokio::task::yield_now().await;
        release.send_replace(true);
        for task in tasks {
            assert_eq!(task.await.unwrap(), Answer::shared(200, b"board".to_vec()));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    /// A failed computation is not cached: the next request computes again.
    #[tokio::test(start_paused = true)]
    async fn an_error_is_not_served_to_the_next_request() {
        let reads: SharedReads = SharedReads::default();
        let request = shared_request(&full_request(None), &[]);
        let failed = reads
            .get_or_compute(
                "p",
                "h",
                &request,
                Duration::from_secs(2),
                Some(0),
                async || Err("busy"),
            )
            .await;
        assert_eq!(failed, Err(Unserved::Failed("busy")));
        let served = reads
            .get_or_compute::<&str, _>(
                "p",
                "h",
                &request,
                Duration::from_secs(2),
                Some(0),
                async || Ok(Answer::PerViewer),
            )
            .await;
        assert_eq!(served, Ok(Answer::PerViewer));
    }

    /// A shared read keys on the query parameters its route declares and no
    /// others: a client adding `?_=1`, `?_=2`, ... reaches one answer, not
    /// a computation and an entry each.
    #[test]
    fn only_declared_query_parameters_reach_the_key() {
        let with_query = |pairs: &[(&str, &str)]| {
            let mut r = full_request(None);
            r.query = pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            r
        };
        let declared = ["page".to_string()];
        let k = |r: &PluginHttpRequest| key("p", "h", &shared_request(r, &declared));
        let plain = k(&with_query(&[]));
        assert_eq!(k(&with_query(&[("_", "1")])), plain);
        assert_eq!(k(&with_query(&[("_", "2"), ("x", "y")])), plain);
        assert_ne!(k(&with_query(&[("page", "2")])), plain);
        assert_eq!(
            shared_request(&with_query(&[("page", "2"), ("_", "1")]), &declared).query,
            HashMap::from([("page".to_string(), "2".to_string())])
        );
        assert!(
            shared_request(&with_query(&[("page", "2")]), &[])
                .query
                .is_empty()
        );
    }

    /// Store an answer of `size` bytes under `n` (a distinct key each).
    async fn put(reads: &SharedReads, n: usize, size: usize, max_age: Duration) {
        let mut request = shared_request(&full_request(None), &[]);
        request.params.insert("n".into(), n.to_string());
        reads
            .get_or_compute::<(), _>("p", "h", &request, max_age, Some(0), async || {
                Ok(Answer::shared(200, vec![b'x'; size]))
            })
            .await
            .unwrap();
    }

    /// However many distinct keys clients reach, the cache holds at most its
    /// bytes, dropping the least recently used: a key still asked for stays.
    #[tokio::test(start_paused = true)]
    async fn distinct_keys_keep_the_cache_within_its_bytes() {
        let limit = 64 << 10;
        let reads: SharedReads = SharedReads::with_limits(limit, usize::MAX);
        let hour = Duration::from_secs(3600);
        for n in 0..1000 {
            put(&reads, n, 4 << 10, hour).await;
            // Key 0 stays in use.
            put(&reads, 0, 4 << 10, hour).await;
            assert!(reads.bytes() <= limit, "{} bytes kept", reads.bytes());
        }
        assert!(reads.keys() < 20, "{} keys kept", reads.keys());
        let calls = AtomicUsize::new(0);
        let request = {
            let mut r = shared_request(&full_request(None), &[]);
            r.params.insert("n".into(), "0".into());
            r
        };
        reads
            .get_or_compute::<(), _>("p", "h", &request, hour, Some(0), async || {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(Answer::PerViewer)
            })
            .await
            .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 0, "the key in use was kept");
    }

    /// The keys are bounded too, whatever their answers weigh.
    #[tokio::test(start_paused = true)]
    async fn distinct_keys_keep_the_cache_within_its_keys() {
        let reads: SharedReads = SharedReads::with_limits(usize::MAX, 16);
        for n in 0..1000 {
            put(&reads, n, 1, Duration::from_secs(3600)).await;
            assert!(reads.keys() <= 16, "{} keys kept", reads.keys());
        }
    }

    /// An answer larger than the whole cache is served and not kept.
    #[tokio::test(start_paused = true)]
    async fn an_answer_larger_than_the_cache_is_not_kept() {
        let reads: SharedReads = SharedReads::with_limits(1 << 10, usize::MAX);
        put(&reads, 0, 4 << 10, Duration::from_secs(60)).await;
        assert_eq!(reads.bytes(), 0);
    }

    /// An entry past its age and [`AGED_GRACE`] is dropped when a new key
    /// comes, not kept until the bounds force it out.
    #[tokio::test(start_paused = true)]
    async fn an_expired_entry_is_dropped() {
        let reads: SharedReads = SharedReads::default();
        put(&reads, 0, 1, Duration::from_secs(1)).await;
        tokio::time::advance(Duration::from_secs(1) + AGED_GRACE).await;
        put(&reads, 1, 1, Duration::from_secs(60)).await;
        assert_eq!(reads.keys(), 1);
        assert_eq!(reads.bytes(), Answer::shared(200, vec![b'x'; 1]).bytes());
    }

    /// When the computation many requests wait for fails, each of them is
    /// answered at once: none computes again behind the others.
    #[tokio::test(start_paused = true)]
    async fn a_failed_computation_answers_every_request_that_waited_for_it() {
        let reads: SharedReads = SharedReads::default();
        let request = shared_request(&full_request(None), &[]);
        let calls = Arc::new(AtomicUsize::new(0));
        let (release, released) = tokio::sync::watch::channel(false);
        let tasks: Vec<_> = (0..64)
            .map(|_| {
                let (reads, request, calls, mut released) = (
                    reads.clone(),
                    request.clone(),
                    calls.clone(),
                    released.clone(),
                );
                tokio::spawn(async move {
                    reads
                        .get_or_compute::<&str, _>(
                            "p",
                            "h",
                            &request,
                            Duration::from_secs(2),
                            Some(0),
                            async move || {
                                calls.fetch_add(1, Ordering::SeqCst);
                                released.wait_for(|r| *r).await.unwrap();
                                tokio::time::sleep(Duration::from_secs(1)).await;
                                Err("busy")
                            },
                        )
                        .await
                })
            })
            .collect();
        tokio::task::yield_now().await;
        let started = Instant::now();
        release.send_replace(true);
        let mut outcomes = Vec::new();
        for task in tasks {
            outcomes.push(task.await.unwrap());
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(outcomes[0], Err(Unserved::Failed("busy")));
        assert!(
            outcomes[1..]
                .iter()
                .all(|o| *o == Err(Unserved::LeaderFailed { busy: true }))
        );
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    /// A refusal is the class's answer like any other: the requests that
    /// waited for its computation get it, not "busy, retry", and it is
    /// served until it is old instead of computed on every request.
    #[tokio::test(start_paused = true)]
    async fn a_refusal_is_shared_with_the_requests_that_waited_for_it() {
        let reads: SharedReads = SharedReads::default();
        let request = shared_request(&full_request(None), &[]);
        let calls = Arc::new(AtomicUsize::new(0));
        let refused = Answer::Refused {
            status: 403,
            body: Some(Arc::new(serde_json::json!({ "code": "HIDDEN" }))),
        };
        let (release, released) = tokio::sync::watch::channel(false);
        let tasks: Vec<_> = (0..8)
            .map(|_| {
                let (reads, request, calls, mut released, refused) = (
                    reads.clone(),
                    request.clone(),
                    calls.clone(),
                    released.clone(),
                    refused.clone(),
                );
                tokio::spawn(async move {
                    reads
                        .get_or_compute::<(), _>(
                            "p",
                            "h",
                            &request,
                            Duration::from_secs(2),
                            Some(0),
                            async move || {
                                calls.fetch_add(1, Ordering::SeqCst);
                                released.wait_for(|r| *r).await.unwrap();
                                Ok(refused)
                            },
                        )
                        .await
                })
            })
            .collect();
        tokio::task::yield_now().await;
        release.send_replace(true);
        for task in tasks {
            assert_eq!(task.await.unwrap(), Ok(refused.clone()));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    /// A request waits for another's computation at most [`WAIT_CAP`].
    #[tokio::test(start_paused = true)]
    async fn a_request_waits_for_another_computation_at_most_the_cap() {
        let reads: SharedReads = SharedReads::default();
        let request = shared_request(&full_request(None), &[]);
        let leader = {
            let (reads, request) = (reads.clone(), request.clone());
            tokio::spawn(async move {
                reads
                    .get_or_compute::<(), _>(
                        "p",
                        "h",
                        &request,
                        Duration::from_secs(2),
                        Some(0),
                        async || {
                            std::future::pending::<()>().await;
                            unreachable!()
                        },
                    )
                    .await
            })
        };
        tokio::task::yield_now().await;
        let started = Instant::now();
        let waited = reads
            .get_or_compute::<(), _>(
                "p",
                "h",
                &request,
                Duration::from_secs(2),
                Some(0),
                async || Ok(Answer::PerViewer),
            )
            .await;
        assert_eq!(waited, Err(Unserved::Waited));
        assert_eq!(started.elapsed(), WAIT_CAP);
        leader.abort();
    }

    /// An aged answer is served while its successor is computed only for
    /// [`AGED_GRACE`] past its age: past it requests wait, so a computation
    /// that keeps failing never leaves an old answer served without end.
    #[tokio::test(start_paused = true)]
    async fn an_aged_answer_is_served_for_the_grace_alone() {
        let reads: SharedReads = SharedReads::default();
        let request = shared_request(&full_request(None), &[]);
        let max_age = Duration::from_secs(2);
        reads
            .get_or_compute::<(), _>("p", "h", &request, max_age, Some(0), async || {
                Ok(Answer::shared(200, b"old".to_vec()))
            })
            .await
            .unwrap();
        tokio::time::advance(max_age + AGED_GRACE).await;
        let leader = {
            let (reads, request) = (reads.clone(), request.clone());
            tokio::spawn(async move {
                reads
                    .get_or_compute::<(), _>("p", "h", &request, max_age, Some(0), async || {
                        std::future::pending::<()>().await;
                        unreachable!()
                    })
                    .await
            })
        };
        tokio::task::yield_now().await;
        let served = reads
            .get_or_compute::<(), _>("p", "h", &request, max_age, Some(0), async || {
                Ok(Answer::PerViewer)
            })
            .await;
        assert_eq!(served, Err(Unserved::Waited));
        leader.abort();
    }

    #[test]
    fn the_gzip_encoding_has_its_own_entity_tag() {
        assert_eq!(gzip_etag("\"abc\""), "\"abc-gzip\"");
        assert_ne!(gzip_etag("\"abc\""), "\"abc\"");
    }

    #[test]
    fn a_shared_answer_is_gzipped_once_and_unzips_to_its_body() {
        let body = br#"{"rows":[1,2,3]}"#.repeat(100);
        let Answer::Shared {
            body: plain, gzip, ..
        } = Answer::shared(200, body.clone())
        else {
            unreachable!()
        };
        let mut unzipped = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&gzip[..]), &mut unzipped)
            .unwrap();
        assert_eq!(unzipped, body);
        assert_eq!(&plain[..], &body[..]);
        assert!(gzip.len() < body.len());
    }

    #[test]
    fn gzip_is_accepted_unless_refused() {
        assert!(accepts_gzip(Some("gzip, deflate, br")));
        assert!(accepts_gzip(Some("br;q=1.0, GZIP;q=0.5")));
        assert!(accepts_gzip(Some("*")));
        assert!(!accepts_gzip(Some("gzip;q=0, br")));
        assert!(!accepts_gzip(Some("identity")));
        assert!(!accepts_gzip(None));
    }

    #[test]
    fn if_none_match_names_the_entity_tag() {
        let Answer::Shared { etag, .. } = Answer::shared(200, b"x".to_vec()) else {
            unreachable!()
        };
        assert!(matches(Some(&etag), &etag));
        assert!(matches(Some(&format!("\"other\", W/{etag}")), &etag));
        assert!(matches(Some("*"), &etag));
        assert!(!matches(Some("\"other\""), &etag));
        assert!(!matches(None, &etag));
        // A weak tag the server sends matches as the client echoes it.
        let weak = format!("W/{etag}");
        assert!(matches(Some(&weak), &weak));
        assert!(matches(Some(&etag), &weak));
        assert!(!matches(Some("W/\"other\""), &weak));
    }
}
