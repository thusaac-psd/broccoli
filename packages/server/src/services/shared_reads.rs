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
//! here (an organizer revealing a frozen board) forgets that plugin's
//! answers on this replica ([`SharedReads::forget_plugin`]); other replicas
//! serve theirs until they are `max_age_ms` old.
//!
//! Concurrent requests for one key wait for one computation instead of each
//! running the handler: a poll burst at an expiry costs one call. An answer
//! that has only aged out is served to every request but the one that
//! computes its successor, so no viewer waits on the recomputation; an answer
//! is so served at most `max_age_ms` plus one computation late. An answer of
//! an older config generation or plugin write epoch is never served: requests
//! wait for the new one. The answer
//! is compressed once too, when it is computed, and served compressed to
//! every client that accepts gzip, so a burst of thousands of viewers
//! reloading a large board costs no compression per request.
//!
//! [`PluginConfigCache`]: crate::services::plugin_config_cache::PluginConfigCache

use std::collections::HashMap;
use std::sync::Arc;

use plugin_core::http::{PluginHttpRequest, SharedViewer};
use sha2::{Digest, Sha256};
use tokio::time::Instant;

/// Keys kept at most. A key is a route, its parameters and query, and a
/// viewer class, so a contest's boards make a handful; the bound only stops a
/// client that varies the query from growing the map.
const MAX_KEYS: usize = 4096;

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
    /// The answer depends on who asks: call the handler with the caller's
    /// full request.
    PerViewer,
}

impl Answer {
    /// The shared answer of `status` and `body`, tagged by its content.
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
}

struct Cached {
    answer: Answer,
    /// When it stops being served.
    until: Instant,
    /// The plugin config cache generation it was computed in.
    generation: u64,
    /// Its plugin's write epoch when the computation began.
    epoch: u64,
}

impl Cached {
    /// Whether it still shows what the plugin's config and writes left, aged
    /// or not.
    fn current(&self, generation: u64, epoch: u64) -> bool {
        self.generation == generation && self.epoch == epoch
    }
}

/// One key's answer, and the lock its one computation at a time holds.
#[derive(Default)]
struct SlotState {
    answer: std::sync::Mutex<Option<Cached>>,
    computing: tokio::sync::Mutex<()>,
}

impl SlotState {
    /// The held answer if it is `current` and, unless `aged` is allowed,
    /// younger than its age.
    fn held(&self, generation: u64, epoch: u64, aged: bool) -> Option<Answer> {
        let held = self
            .answer
            .lock()
            .expect("a shared read slot is never poisoned");
        held.as_ref()
            .filter(|c| c.current(generation, epoch) && (aged || Instant::now() < c.until))
            .map(|c| c.answer.clone())
    }

    fn store(&self, answer: &Answer, max_age: std::time::Duration, generation: u64, epoch: u64) {
        *self
            .answer
            .lock()
            .expect("a shared read slot is never poisoned") = Some(Cached {
            answer: answer.clone(),
            until: Instant::now() + max_age,
            generation,
            epoch,
        });
    }
}

type Slot = Arc<SlotState>;

/// See the module docs. Cheap to clone; clones share entries.
#[derive(Clone, Default)]
pub struct SharedReads {
    slots: Arc<std::sync::Mutex<HashMap<[u8; 32], Slot>>>,
    /// Per plugin, how many writes its routes accepted here.
    epochs: Arc<std::sync::Mutex<HashMap<String, u64>>>,
}

impl SharedReads {
    /// The answer of `handler` of `plugin` to `request` (built by
    /// [`shared_request`]): the cached one while it is younger than
    /// `max_age` and from config generation `generation`, else what
    /// `compute` answers, cached unless it is an error. Concurrent callers
    /// of one key wait for one `compute`. A server that hears of no config
    /// changes (`generation` is `None`) caches nothing.
    pub async fn get_or_compute<E, F>(
        &self,
        plugin: &str,
        handler: &str,
        request: &PluginHttpRequest,
        max_age: std::time::Duration,
        generation: Option<u64>,
        compute: F,
    ) -> Result<Answer, E>
    where
        F: AsyncFnOnce() -> Result<Answer, E>,
    {
        let Some(generation) = generation else {
            return compute().await;
        };
        let slot = self.slot(key(plugin, handler, request));
        let epoch = self.epoch(plugin);
        if let Some(fresh) = slot.held(generation, epoch, false) {
            return Ok(fresh);
        }
        let computing = match slot.computing.try_lock() {
            Ok(computing) => computing,
            // Another request computes the successor: an answer that has
            // only aged out is served meanwhile.
            Err(_) => match slot.held(generation, epoch, true) {
                Some(aged) => return Ok(aged),
                None => slot.computing.lock().await,
            },
        };
        // What a computation that held the lock before this one left.
        if let Some(fresh) = slot.held(generation, epoch, false) {
            return Ok(fresh);
        }
        let answer = compute().await?;
        slot.store(&answer, max_age, generation, epoch);
        drop(computing);
        Ok(answer)
    }

    /// Forget `plugin`'s answers: a route of it accepted a write, which may
    /// change what they show. A computation already running when it is
    /// forgotten is not served afterwards either.
    pub fn forget_plugin(&self, plugin: &str) {
        *self
            .epochs
            .lock()
            .expect("shared read epochs are never poisoned")
            .entry(plugin.to_owned())
            .or_default() += 1;
    }

    fn epoch(&self, plugin: &str) -> u64 {
        self.epochs
            .lock()
            .expect("shared read epochs are never poisoned")
            .get(plugin)
            .copied()
            .unwrap_or(0)
    }

    /// Forget every answer: each key is computed again on its next request.
    pub fn clear(&self) {
        self.slots
            .lock()
            .expect("shared read slots are never poisoned")
            .clear();
    }

    fn slot(&self, key: [u8; 32]) -> Slot {
        let mut slots = self
            .slots
            .lock()
            .expect("shared read slots are never poisoned");
        if slots.len() >= MAX_KEYS && !slots.contains_key(&key) {
            // Keep the slots a request is computing or waiting on; the rest
            // are answers, which are recomputed on their next request.
            slots.retain(|_, slot| Arc::strong_count(slot) > 1);
        }
        slots.entry(key).or_default().clone()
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
/// `request` without anything that tells viewers of one class apart. Its
/// `auth`, headers and body are dropped and `viewer` names the class.
pub fn shared_request(request: &PluginHttpRequest) -> PluginHttpRequest {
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
        query: request.query.clone(),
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
    if_none_match.is_some_and(|header| {
        header
            .split(',')
            .map(|tag| tag.trim().trim_start_matches("W/"))
            .any(|tag| tag == etag || tag == "*")
    })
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
        let of = |caller: Option<&AuthUser>| shared_request(&full_request(caller));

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
            let mut r = shared_request(&full_request(None));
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
        let reads = SharedReads::default();
        let request = shared_request(&full_request(None));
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
        let reads = SharedReads::default();
        let request = shared_request(&full_request(None));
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
        reads.forget_plugin("plugin-a");
        assert_ne!(read("plugin-a").await, a);
        assert_eq!(read("plugin-b").await, b);
    }

    /// While an answer that has only aged out is recomputed, every other
    /// request gets it as it was, at once; an answer a config change made
    /// out of date is never served so: requests wait for the new one.
    #[tokio::test(start_paused = true)]
    async fn an_aged_answer_is_served_while_its_successor_is_computed() {
        let reads = SharedReads::default();
        let request = shared_request(&full_request(None));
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

    /// Requests that arrive while an answer is computed wait for it.
    #[tokio::test(start_paused = true)]
    async fn concurrent_requests_of_one_key_share_one_computation() {
        let reads = SharedReads::default();
        let request = shared_request(&full_request(None));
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
        let reads = SharedReads::default();
        let request = shared_request(&full_request(None));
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
        assert_eq!(failed, Err("busy"));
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
    }
}
