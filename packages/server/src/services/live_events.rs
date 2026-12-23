//! Live updates: one stream per page that says when what the page shows has
//! changed, so the page reads it again then instead of polling.
//!
//! # What an event is
//!
//! A [`LiveEvent`] names a topic (`clarifications`, `contest`, `submission`,
//! `submissions`, or a plugin's own as `<plugin_id>.<name>`), where it
//! happened (a contest, or the site outside any contest) and who may hear of
//! it ([`Audience`]). It carries no content: a page that
//! hears it reads the change through the same route, with the same
//! visibility, as its poll would. So an event can never show a viewer
//! anything the read would not, a frozen board included; at most it tells
//! the audience that something changed. The only id an event may carry
//! (`subject`) is one its audience can already read, such as a viewer's own
//! submission.
//!
//! An event is a hint that saves a poll. Every live view still polls at a
//! slow safety pace, so a lost event (a full buffer, a Redis outage, a write
//! path that publishes none) delays a change, never hides it.
//!
//! # Fan-out
//!
//! [`LiveEvents::publish`] appends the event to one Redis stream,
//! `<queue namespace>:live` ([`stream_key`]), capped at about [`STREAM_LEN`] entries. Every server reads
//! that stream from its own cursor ([`run`]) and hands each entry to the
//! streams open on it through a broadcast channel, so a write on any replica
//! reaches every page on every replica. The stream's entry id is the event's
//! SSE id: a page that reconnects sends it as `Last-Event-ID` and is replayed
//! what it missed from the stream, or told to read everything again
//! (`reset`) when that is no longer there.
//!
//! # The switch
//!
//! Live updates are on until an admin turns them off (`platform_setting`,
//! `live_updates`), fleet-wide and at runtime. While they are off nothing is
//! published, the stream route answers `LIVE_UPDATES_OFF`, and pages poll at
//! their usual paces. Turning them off ends the open streams of the server
//! that took the change at once, and of the others once their readers see
//! it (within about two [`SETTING_REFRESH`]s).

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use broccoli_server_sdk::types::host_io::LiveAudience;
use redis::streams::{StreamId, StreamRangeReply, StreamReadReply};
use sea_orm::sea_query::OnConflict;
use sea_orm::{ConnectionTrait, DbErr, EntityTrait, QuerySelect, Set};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use tokio::time::Instant;

use crate::entity::platform_setting;

/// The Redis stream every server of a deployment appends to and reads: under
/// the deployment's queue namespace, as its queues are.
pub fn stream_key(namespace: &str) -> String {
    format!("{namespace}:live")
}

/// About how many events the stream keeps for replay (`MAXLEN ~`). At a
/// contest's peak (a few judgements a second, each a board and a submission
/// event) that is minutes of history, more than a reconnect needs.
pub const STREAM_LEN: usize = 20_000;

/// How many events one stream replays to a page that reconnects; a page that
/// missed more reads everything again instead.
pub const MAX_REPLAY: usize = 1_000;

/// How long one read of the stream blocks: with [`SETTING_REFRESH`], how
/// late a server sees the switch turned off.
const READ_BLOCK: Duration = Duration::from_secs(5);

/// How often a server reads the switch.
pub const SETTING_REFRESH: Duration = Duration::from_secs(5);

/// How many events the broadcast channel holds for the slowest stream on a
/// server before that stream is told to read everything again.
const CHANNEL_CAPACITY: usize = 4_096;

/// The shortest gap between two identical events (same topic, contest and
/// audience) one server publishes: a plugin that announces its board after
/// every judgement sends one event per burst, not one per judgement. A
/// repeat inside the gap is sent when the gap ends, so the last change of a
/// burst is always heard.
pub const COALESCE: Duration = Duration::from_millis(250);

/// The topics the host publishes. A plugin's are `<plugin_id>.<name>`.
/// The web SDK lists them too (`HOST_TOPICS`), pinned by `reads.test.ts`.
pub mod topics {
    /// A contest's clarification threads (questions, answers, announcements).
    pub const CLARIFICATIONS: &str = "clarifications";
    /// The contest itself or its problem list.
    pub const CONTEST: &str = "contest";
    /// A viewer's own submission's result (`subject` is its id), in its
    /// contest or, outside any contest, on the site.
    pub const SUBMISSION: &str = "submission";
    /// Some submission was made or its result changed, in a contest (told
    /// in that contest) or anywhere (told on the site); only viewers who may
    /// read every submission hear it.
    pub const SUBMISSIONS: &str = "submissions";
    /// The dead letter queue changed: a letter arrived, was retried or was
    /// resolved. Site only.
    pub const DLQ: &str = "dlq";
    /// A contestant reported an issue, or one was resolved. Site only.
    pub const OPS_ISSUES: &str = "ops.issues";
    /// A plugin was enabled, disabled, uploaded or reloaded, or a server's
    /// report of what it has loaded changed. Site only.
    pub const PLUGINS: &str = "plugins";
    /// What the servers can judge changed (a server loaded or dropped a
    /// language or a problem type). Site only.
    pub const REGISTRIES: &str = "registries";
}

/// The Postgres channel the database announces host site topics on, from
/// triggers on the tables whose every writer cannot reach [`LiveEvents`]
/// (the dead letter queue, written while judging, by hooks and by the
/// queue's consumer). Every server listens on it ([`hear_database`]) and
/// publishes what it hears, so a page may hear a change once per server;
/// its own pace lets it read once.
pub const DB_CHANNEL: &str = "broccoli_live";

/// The topics the database announces. Any role may notify, a plugin's
/// included, so only these are taken.
const DB_TOPICS: [&str; 1] = [topics::DLQ];

/// Publish the site topics announced through [`DB_CHANNEL`], for as long as
/// the server runs. A notification sent while this is not listening is
/// lost: the pages' slow poll still reads that change.
pub async fn hear_database(live: LiveEvents, url: String) {
    const RETRY_MIN: Duration = Duration::from_millis(500);
    const RETRY_MAX: Duration = Duration::from_secs(30);
    let mut retry = RETRY_MIN;
    while !live.0.stopping.load(Ordering::Relaxed) {
        let started = Instant::now();
        let Err(error) = hear_session(&live, &url).await;
        live.0.hearing_database.send_replace(false);
        tracing::warn!(%error, "Not hearing live site topics from the database; retrying");
        tokio::time::sleep(retry).await;
        retry = if started.elapsed() > RETRY_MAX {
            RETRY_MIN
        } else {
            std::cmp::min(retry * 2, RETRY_MAX)
        };
    }
}

async fn hear_session(
    live: &LiveEvents,
    url: &str,
) -> Result<std::convert::Infallible, sea_orm::sqlx::Error> {
    let mut listener = sea_orm::sqlx::postgres::PgListener::connect(url).await?;
    listener.listen(DB_CHANNEL).await?;
    live.0.hearing_database.send_replace(true);
    loop {
        // `None`: reconnected after a lost connection.
        if let Some(notification) = listener.try_recv().await?
            && DB_TOPICS.contains(&notification.payload())
        {
            live.site_changed(notification.payload());
        }
    }
}

/// Who hears a site topic of the host's own ([`LiveEvents::site_changed`]):
/// whoever may read what it names, by the same permission its route needs.
pub fn site_audience(topic: &str) -> Option<Audience> {
    use broccoli_server_sdk::permissions as perm;
    let permission = match topic {
        topics::DLQ => perm::DLQ_MANAGE,
        topics::OPS_ISSUES => perm::SYSTEM_VIEW,
        topics::PLUGINS => perm::PLUGIN_MANAGE,
        topics::SUBMISSIONS => perm::SUBMISSION_VIEW_ALL,
        // Every signed-in viewer reads which languages they can submit in.
        topics::REGISTRIES => return Some(Audience::Contest),
        _ => return None,
    };
    Some(Audience::Permission {
        permission: permission.into(),
    })
}

/// Who may hear of an event, inside the event's scope: a contest's event
/// reaches only streams that joined that contest, by viewers it admits, and
/// a site event only streams of a signed-in viewer.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Audience {
    /// Everyone the scope admits: a contest's viewers, or for a site event
    /// every signed-in viewer.
    Contest,
    /// Contest staff only (`permissions::is_staff`).
    Staff,
    /// One user.
    User { user_id: i32 },
    /// Viewers whose token holds `permission`. A broadcast key holds none.
    Permission { permission: String },
}

impl From<LiveAudience> for Audience {
    fn from(audience: LiveAudience) -> Self {
        match audience {
            LiveAudience::Contest => Self::Contest,
            LiveAudience::Staff => Self::Staff,
            LiveAudience::User { user_id } => Self::User { user_id },
            LiveAudience::Permission { permission } => Self::Permission { permission },
        }
    }
}

/// Something a page may want to read again; see the module docs.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LiveEvent {
    pub topic: String,
    /// The contest it happened in, or `None` for the site outside any
    /// contest (an admin list, a submission outside a contest).
    pub contest_id: Option<i32>,
    pub audience: Audience,
    /// An id the audience can already read (a viewer's own submission).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<i64>,
}

/// What one stream's viewer may hear.
#[derive(Debug, Clone, Default)]
pub struct Listener {
    /// The contests the stream joined, each one the viewer may read.
    pub contests: Vec<i32>,
    /// Whether the stream hears site events: only a signed-in viewer's.
    pub site: bool,
    /// The viewer; `None` for a broadcast key, which is no user and hears
    /// only what the whole contest hears.
    pub user_id: Option<i32>,
    pub staff: bool,
    /// The permissions the viewer's token holds; none for a broadcast key.
    pub permissions: Vec<String>,
}

impl Listener {
    /// Whether this viewer may hear of `event`.
    pub fn hears(&self, event: &LiveEvent) -> bool {
        let in_scope = match event.contest_id {
            Some(contest_id) => self.contests.contains(&contest_id),
            None => self.site,
        };
        in_scope
            && match &event.audience {
                Audience::Contest => true,
                Audience::Staff => self.staff,
                Audience::User { user_id } => self.user_id == Some(*user_id),
                Audience::Permission { permission } => {
                    self.permissions.iter().any(|held| held == permission)
                }
            }
    }
}

/// An entry of the stream as a server read it.
#[derive(Debug, Clone)]
pub struct Delivered {
    pub id: EntryId,
    pub event: LiveEvent,
}

/// Has `state`'s caches of what a live signal changes hear each signal before
/// any stream does: the shared reads
/// ([`crate::services::shared_reads::forget_on_live_signal`]) and the results
/// hold rules ([`crate::services::results_hold::HoldRules::on_live_signal`]).
pub fn retire_on_live_signals(state: &crate::state::AppState) {
    let reads = state.shared_reads.clone();
    state.live.observe(move |signal| {
        crate::services::shared_reads::forget_on_live_signal(&reads, signal)
    });
    let rules = state.hold_rules.clone();
    state
        .live
        .observe(move |signal| rules.on_live_signal(signal));
}

/// What a server hands its open streams.
#[derive(Debug, Clone)]
pub enum Signal {
    Event(Arc<Delivered>),
    /// Events may have been lost (the server's read failed, the stream was
    /// recreated): every page reads everything again.
    Reset,
    /// The switch was turned off: every stream ends.
    Off,
    /// This server cannot read the stream: every stream on it ends, so its
    /// pages poll at their usual paces and ask again.
    Down,
    /// This server is shutting down: every stream on it ends, and its pages
    /// reconnect (to another server) at once.
    ShuttingDown,
}

/// A stream entry id, ordered as Redis orders them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntryId {
    pub ms: u64,
    pub seq: u64,
}

impl EntryId {
    /// Parses `<ms>-<seq>`, the form Redis writes and a page echoes back.
    pub fn parse(id: &str) -> Option<Self> {
        let (ms, seq) = id.trim().split_once('-')?;
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        if !digits(ms) || !digits(seq) {
            return None;
        }
        Some(Self {
            ms: ms.parse().ok()?,
            seq: seq.parse().ok()?,
        })
    }
}

impl std::fmt::Display for EntryId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}-{}", self.ms, self.seq)
    }
}

/// The live updates of one server: what it publishes and what its streams
/// hear. Cloning shares it.
#[derive(Clone)]
pub struct LiveEvents(Arc<Inner>);

#[derive(Debug, Clone, Copy)]
struct Recent {
    sent: Instant,
    pending: bool,
}

/// When [`LiveEvents::publish`] sends an event.
#[derive(Debug, PartialEq, Eq)]
enum Admit {
    Now,
    /// At the end of the gap since the identical event before it.
    After(Duration),
    /// With the repeat already waiting for that.
    Pending,
}

struct Inner {
    redis: Option<redis::Client>,
    /// [`stream_key`].
    key: String,
    /// A connection for appends, separate from the blocking reads.
    publisher: Option<common::redis_conn::Conn>,
    tx: broadcast::Sender<Signal>,
    /// The switch as this server last read (or wrote) it.
    switch: AtomicBool,
    /// Whether [`Self::switch`] holds a value read or written, not the
    /// placeholder a server starts with before its first read.
    known: AtomicBool,
    /// Set as the server shuts down: its reader stops and never attaches
    /// again.
    stopping: AtomicBool,
    /// Whether this server's reader holds a cursor into the stream, so every
    /// event appended from now on reaches its streams.
    attached: tokio::sync::watch::Sender<bool>,
    /// Wakes the reader when this server turns the switch on.
    wake: tokio::sync::Notify,
    /// Whether this server listens on [`DB_CHANNEL`] ([`hear_database`]).
    hearing_database: tokio::sync::watch::Sender<bool>,
    /// When this server last published each event, and whether a repeat
    /// waits for the end of its [`COALESCE`] gap.
    recent: std::sync::Mutex<HashMap<LiveEvent, Recent>>,
    /// What is told of each signal before any stream hears it
    /// ([`LiveEvents::observe`]).
    observers: std::sync::RwLock<Vec<Observer>>,
    /// When this server appended each event to the stream, for tests.
    #[cfg(test)]
    appended: std::sync::Mutex<Vec<tokio::time::Instant>>,
}

type Observer = Box<dyn Fn(&Signal) + Send + Sync>;

impl LiveEvents {
    pub fn new(redis: Option<redis::Client>, key: String) -> Self {
        let (tx, _) = broadcast::channel(CHANNEL_CAPACITY);
        let no_redis = redis.is_none();
        let publisher = redis.clone().map(|client| {
            common::redis_conn::Conn::new(client, common::redis_conn::COMMAND_TIMEOUT)
        });
        Self(Arc::new(Inner {
            redis,
            key,
            publisher,
            tx,
            switch: AtomicBool::new(false),
            // With no Redis, live updates are off for good: there is nothing
            // to read.
            known: AtomicBool::new(no_redis),
            stopping: AtomicBool::new(false),
            attached: tokio::sync::watch::Sender::new(false),
            hearing_database: tokio::sync::watch::Sender::new(false),
            wake: tokio::sync::Notify::new(),
            recent: Default::default(),
            observers: Default::default(),
            #[cfg(test)]
            appended: Default::default(),
        }))
    }

    /// Tell `observer` of every signal this server reads, before any of its
    /// streams is sent it: what a page reads after it hears an event must
    /// already know of the event. `observer` runs on the reader, so it must
    /// be quick and never block.
    pub fn observe(&self, observer: impl Fn(&Signal) + Send + Sync + 'static) {
        self.0
            .observers
            .write()
            .expect("live observers are never poisoned")
            .push(Box::new(observer));
    }

    /// Send `signal` as this server's reader would, observers first.
    #[cfg(test)]
    pub(crate) fn deliver_for_tests(&self, signal: Signal) {
        self.send(signal);
    }

    /// Send `signal` to every stream, its observers told first.
    fn send(&self, signal: Signal) {
        for observer in self
            .0
            .observers
            .read()
            .expect("live observers are never poisoned")
            .iter()
        {
            observer(&signal);
        }
        let _ = self.0.tx.send(signal);
    }

    /// Live updates with no Redis: always off. For states built without one.
    pub fn disabled() -> Self {
        Self::new(None, String::new())
    }

    /// Whether this server serves live updates now: the switch is on and its
    /// reader is attached to the stream. A stream opened then hears every
    /// event published after it opened, on any server.
    pub fn is_on(&self) -> bool {
        self.0.switch.load(Ordering::Relaxed) && *self.0.attached.borrow()
    }

    /// Whether the switch is on, as this server last read it, whether or not
    /// its reader is attached.
    pub fn switched_on(&self) -> bool {
        self.0.switch.load(Ordering::Relaxed)
    }

    /// Whether this server has read the switch yet. Until it has, it does
    /// not know whether live updates are on.
    pub fn switch_known(&self) -> bool {
        self.0.known.load(Ordering::Relaxed)
    }

    /// Record the switch as read (or just written) on this server. Turning
    /// it on wakes the reader; turning it off ends this server's streams at
    /// once.
    pub fn set_on(&self, on: bool) {
        let was = self.0.switch.swap(on, Ordering::Relaxed);
        self.0.known.store(true, Ordering::Relaxed);
        if on && !was {
            self.0.wake.notify_one();
        }
        if was && !on {
            self.0.attached.send_replace(false);
            self.send(Signal::Off);
        }
    }

    /// End every stream on this server, as it shuts down: its pages
    /// reconnect to another.
    pub fn shut_down(&self) {
        self.0.stopping.store(true, Ordering::Relaxed);
        self.0.attached.send_replace(false);
        self.send(Signal::ShuttingDown);
    }

    /// Where the stream ends now: the id of its last event (`0-0` while it
    /// is empty), or `None` when Redis does not answer.
    pub async fn last_id(&self) -> Option<EntryId> {
        let publisher = self.0.publisher.as_ref()?;
        let key = &self.0.key;
        let bounds: Option<String> = publisher
            .run(|mut c| async move {
                redis::cmd("EVAL")
                    .arg(FIRST_AND_LAST)
                    .arg(1)
                    .arg(key)
                    .query_async(&mut c)
                    .await
            })
            .await
            .ok()?;
        parse_bounds(bounds.as_deref()).map(|(_, last)| last)
    }

    /// Resolves once this server serves live updates ([`Self::is_on`]).
    pub async fn serving(&self) {
        let mut attached = self.0.attached.subscribe();
        loop {
            if self.is_on() {
                return;
            }
            if attached.changed().await.is_err() {
                return;
            }
        }
    }

    /// Resolves once this server listens on [`DB_CHANNEL`], so a change the
    /// database announces from now on is heard.
    pub async fn hearing_database(&self) {
        let mut hearing = self.0.hearing_database.subscribe();
        // An error: the sender is gone with the server.
        let _ = hearing.wait_for(|hearing| *hearing).await;
    }

    /// Hear what this server reads from the stream from now on.
    pub fn subscribe(&self) -> broadcast::Receiver<Signal> {
        self.0.tx.subscribe()
    }

    /// Publish `event` to every server, in the background: the caller has
    /// committed the change and does not wait for Redis. Nothing is sent
    /// while live updates are off, and an identical event this server sent
    /// within [`COALESCE`] waits for the gap to end. A failure is logged and
    /// dropped; pages still poll (see the module docs).
    pub fn publish(&self, event: LiveEvent) {
        // The switch alone decides: a page on another server hears this
        // even while this server's own reader is catching up.
        if !self.switched_on() {
            return;
        }
        let wait = match self.admit(&event) {
            Admit::Now => None,
            Admit::After(wait) => Some(wait),
            Admit::Pending => return,
        };
        let this = self.clone();
        tokio::spawn(async move {
            if let Some(wait) = wait {
                tokio::time::sleep(wait).await;
                this.sent_later(&event);
                if !this.switched_on() {
                    return;
                }
            }
            if let Err(error) = this.append(&event).await {
                tracing::warn!(%error, topic = event.topic, "Could not publish a live event");
            }
        });
    }

    /// Tell whoever may read a clarification thread that it changed: every
    /// contestant when it is public, otherwise the staff, its author and its
    /// recipient.
    pub fn clarification_changed(
        &self,
        contest_id: i32,
        public: bool,
        author_id: i32,
        recipient_id: Option<i32>,
    ) {
        let audiences: Vec<Audience> = if public {
            vec![Audience::Contest]
        } else {
            std::iter::once(Audience::Staff)
                .chain(
                    std::iter::once(author_id)
                        .chain(recipient_id)
                        .map(|user_id| Audience::User { user_id }),
                )
                .collect()
        };
        for audience in audiences {
            self.publish(LiveEvent {
                topic: topics::CLARIFICATIONS.into(),
                contest_id: Some(contest_id),
                audience,
                subject: None,
            });
        }
    }

    /// Tell the staff of a contest that who answers which of its questions
    /// changed: each judge's desk lists the questions again.
    pub fn clarification_judges_changed(&self, contest_id: i32) {
        self.publish(LiveEvent {
            topic: topics::CLARIFICATIONS.into(),
            contest_id: Some(contest_id),
            audience: Audience::Staff,
            subject: None,
        });
    }

    /// Tell a contest's pages that the contest or its problem list changed.
    pub fn contest_changed(&self, contest_id: i32) {
        self.publish(LiveEvent {
            topic: topics::CONTEST.into(),
            contest_id: Some(contest_id),
            audience: Audience::Contest,
            subject: None,
        });
    }

    /// Tell a submission's author that its result changed: in its contest,
    /// or on the site for one outside any contest.
    pub fn submission_changed(&self, contest_id: Option<i32>, user_id: i32, submission_id: i32) {
        self.publish(LiveEvent {
            topic: topics::SUBMISSION.into(),
            contest_id,
            audience: Audience::User { user_id },
            subject: Some(submission_id.into()),
        });
    }

    /// Tell whoever may read every submission that one was made or its
    /// result changed: in its contest, and on the site, where the list of
    /// every submission shows it whichever contest it is in. A contestant
    /// never hears it: their own submissions are told by
    /// [`Self::submission_changed`].
    pub fn submissions_changed(&self, contest_id: Option<i32>) {
        for scope in contest_id.into_iter().map(Some).chain([None]) {
            self.publish(LiveEvent {
                topic: topics::SUBMISSIONS.into(),
                contest_id: scope,
                audience: Audience::Permission {
                    permission: broccoli_server_sdk::permissions::SUBMISSION_VIEW_ALL.into(),
                },
                subject: None,
            });
        }
    }

    /// Tell the site that a host topic changed, to its [`site_audience`].
    /// A topic with none is not the host's, and nothing is sent.
    pub fn site_changed(&self, topic: &str) {
        if let Some(audience) = site_audience(topic) {
            self.publish(LiveEvent {
                topic: topic.into(),
                contest_id: None,
                audience,
                subject: None,
            });
        }
    }

    /// When to send `event`, recording it as sent now when that is now.
    fn admit(&self, event: &LiveEvent) -> Admit {
        let now = Instant::now();
        let mut recent = self.recent();
        if recent.len() > 4_096 {
            recent.retain(|_, r| r.pending || now.duration_since(r.sent) < COALESCE);
        }
        match recent.get_mut(event) {
            Some(r) if r.pending => Admit::Pending,
            Some(r) if now.duration_since(r.sent) < COALESCE => {
                r.pending = true;
                Admit::After(COALESCE - now.duration_since(r.sent))
            }
            _ => {
                recent.insert(
                    event.clone(),
                    Recent {
                        sent: now,
                        pending: false,
                    },
                );
                Admit::Now
            }
        }
    }

    /// Record a repeat that waited for its gap as sent now.
    fn sent_later(&self, event: &LiveEvent) {
        self.recent().insert(
            event.clone(),
            Recent {
                sent: Instant::now(),
                pending: false,
            },
        );
    }

    fn recent(&self) -> std::sync::MutexGuard<'_, HashMap<LiveEvent, Recent>> {
        self.0
            .recent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    async fn append(&self, event: &LiveEvent) -> Result<(), redis::RedisError> {
        #[cfg(test)]
        self.0
            .appended
            .lock()
            .unwrap()
            .push(tokio::time::Instant::now());
        let Some(publisher) = &self.0.publisher else {
            return Ok(());
        };
        let payload = serde_json::to_string(event).expect("a live event serializes");
        let key = &self.0.key;
        publisher
            .run(|mut c| async move {
                redis::cmd("XADD")
                    .arg(key)
                    .arg("MAXLEN")
                    .arg("~")
                    .arg(STREAM_LEN)
                    .arg("*")
                    .arg("e")
                    .arg(payload)
                    .query_async::<String>(&mut c)
                    .await
            })
            .await
            .map(|_| ())
    }

    /// The events after `after` that the stream still holds, at most
    /// [`MAX_REPLAY`] of them, oldest first; `None` when some of them are
    /// gone (trimmed, or the stream was recreated behind `after`), so the
    /// page must read everything again.
    pub async fn replay(&self, after: EntryId) -> Option<Vec<Delivered>> {
        let publisher = self.0.publisher.as_ref()?;
        let key = &self.0.key;
        let bounds: Result<Option<String>, _> = publisher
            .run(|mut c| async move {
                redis::cmd("EVAL")
                    .arg(FIRST_AND_LAST)
                    .arg(1)
                    .arg(key)
                    .query_async(&mut c)
                    .await
            })
            .await;
        let bounds = match bounds {
            Ok(bounds) => bounds,
            Err(error) => {
                tracing::warn!(%error, "Could not replay live events");
                return None;
            }
        };
        let (first, last) = parse_bounds(bounds.as_deref())?;
        // `after` must still be in the stream's range: not before its first
        // entry (what followed `after` may have been trimmed) and not past
        // its last (the stream was recreated behind it). The bounds are
        // checked first, so a page that missed too much costs no range read.
        if after > last || first.is_some_and(|first| after < first) {
            return None;
        }
        if after == last {
            return Some(Vec::new());
        }
        let from = format!("({after}");
        let result: Result<(StreamRangeReply, Option<String>), _> = publisher
            .run(|mut c| async move {
                redis::pipe()
                    .cmd("XRANGE")
                    .arg(key)
                    .arg(&from)
                    .arg("+")
                    .arg("COUNT")
                    .arg(MAX_REPLAY + 1)
                    .cmd("EVAL")
                    .arg(FIRST_AND_LAST)
                    .arg(1)
                    .arg(key)
                    .query_async(&mut c)
                    .await
            })
            .await;
        let (entries, bounds) = match result {
            Ok(answer) => answer,
            Err(error) => {
                tracing::warn!(%error, "Could not replay live events");
                return None;
            }
        };
        // Checked again after the range read: a trim in between may have
        // taken what followed `after`.
        let (first, last) = parse_bounds(bounds.as_deref())?;
        if after > last || first.is_some_and(|first| after < first) {
            return None;
        }
        if entries.ids.len() > MAX_REPLAY {
            return None;
        }
        Some(entries.ids.iter().filter_map(decode).collect())
    }
}

/// The stream's first entry id and its last generated id, as
/// `"<first>|<last>"`; `<first>` is empty for an empty stream, and the whole
/// answer nil for a missing one.
const FIRST_AND_LAST: &str = r#"
if redis.call('EXISTS', KEYS[1]) == 0 then
  return false
end
local info = redis.call('XINFO', 'STREAM', KEYS[1])
local first, last = '', ''
for i = 1, #info, 2 do
  if info[i] == 'last-generated-id' then last = info[i + 1] end
  if info[i] == 'first-entry' and info[i + 1] then first = info[i + 1][1] end
end
return first .. '|' .. last
"#;

/// `(first entry, last generated id)` from [`FIRST_AND_LAST`]'s answer; a
/// missing stream reads as never written (`0-0`), so only `0-0` is in range.
fn parse_bounds(answer: Option<&str>) -> Option<(Option<EntryId>, EntryId)> {
    let Some(answer) = answer else {
        return Some((None, EntryId { ms: 0, seq: 0 }));
    };
    let (first, last) = answer.split_once('|')?;
    Some((EntryId::parse(first), EntryId::parse(last)?))
}

/// The event in a stream entry, or `None` (logged) for one that does not
/// decode.
fn decode(entry: &StreamId) -> Option<Delivered> {
    let id = EntryId::parse(&entry.id)?;
    let payload: Option<String> = entry.get("e");
    match serde_json::from_str(payload.as_deref()?) {
        Ok(event) => Some(Delivered { id, event }),
        Err(error) => {
            tracing::warn!(%error, %id, "A live event did not decode");
            None
        }
    }
}

/// Whether live updates are on fleet-wide. On when never written.
pub async fn read_switch<C: ConnectionTrait>(db: &C) -> Result<bool, DbErr> {
    // Reads the one column, so the reread every `SETTING_REFRESH` is a
    // statement of its own.
    Ok(
        platform_setting::Entity::find_by_id(platform_setting::ROW_ID)
            .select_only()
            .column(platform_setting::Column::LiveUpdates)
            .into_tuple::<bool>()
            .one(db)
            .await?
            .unwrap_or(true),
    )
}

/// Turn live updates on or off for every replica.
pub async fn write_switch<C: ConnectionTrait>(db: &C, on: bool) -> Result<(), DbErr> {
    platform_setting::Entity::insert(platform_setting::ActiveModel {
        id: Set(platform_setting::ROW_ID),
        registration_open: Set(false),
        live_updates: Set(on),
    })
    .on_conflict(
        OnConflict::column(platform_setting::Column::Id)
            .update_column(platform_setting::Column::LiveUpdates)
            .to_owned(),
    )
    .exec(db)
    .await?;
    Ok(())
}

/// Read the stream into this server's broadcast channel for as long as the
/// server runs, following the switch. It attaches at the stream's end: a
/// server that was not listening has no streams to replay to.
pub async fn run(live: LiveEvents, db: common::db::DatabaseConnection) {
    let Some(client) = live.0.redis.clone() else {
        return;
    };
    let reader =
        common::redis_conn::Conn::new(client, READ_BLOCK + common::redis_conn::COMMAND_TIMEOUT);
    let key = live.0.key.clone();
    let mut cursor: Option<EntryId> = None;
    // Whether events may have been lost since the streams last heard: told
    // to them as `Reset` once the reader is attached again.
    let mut lost = false;
    let mut failures = 0u32;
    let mut switch_read: Option<Instant> = None;
    loop {
        if live.0.stopping.load(Ordering::Relaxed) {
            return;
        }
        if switch_read.is_none_or(|read| read.elapsed() >= SETTING_REFRESH) {
            match read_switch(&db).await {
                Ok(on) => live.set_on(on),
                Err(error) => common::db::log_failure("read the live updates switch", &error),
            }
            switch_read = Some(Instant::now());
        }
        if !live.0.switch.load(Ordering::Relaxed) {
            // Off: drop the cursor, so turning them on attaches at the end.
            cursor = None;
            live.0.attached.send_replace(false);
            tokio::select! {
                () = tokio::time::sleep(SETTING_REFRESH) => {}
                () = live.0.wake.notified() => {}
            }
            continue;
        }
        // Turned off and on again before this loop saw it off: the streams
        // were ended, so attach afresh.
        if cursor.is_some() && !*live.0.attached.borrow() {
            cursor = None;
        }
        let key = &key;
        let step: Result<(), redis::RedisError> = async {
            let Some(from) = cursor else {
                let bounds: Option<String> = reader
                    .run(|mut c| async move {
                        redis::cmd("EVAL")
                            .arg(FIRST_AND_LAST)
                            .arg(1)
                            .arg(key)
                            .query_async(&mut c)
                            .await
                    })
                    .await?;
                cursor = Some(
                    parse_bounds(bounds.as_deref())
                        .map_or(EntryId { ms: 0, seq: 0 }, |(_, last)| last),
                );
                live.0.attached.send_replace(true);
                // Checked after attaching, so a shutdown that lands in
                // between is never undone.
                if live.0.stopping.load(Ordering::Relaxed) {
                    live.0.attached.send_replace(false);
                    return Ok(());
                }
                if std::mem::take(&mut lost) {
                    live.send(Signal::Reset);
                }
                return Ok(());
            };
            let from = from.to_string();
            let (reply, bounds): (Option<StreamReadReply>, Option<String>) = reader
                .run(|mut c| async move {
                    redis::pipe()
                        .cmd("XREAD")
                        .arg("COUNT")
                        .arg(512)
                        .arg("BLOCK")
                        .arg(READ_BLOCK.as_millis() as u64)
                        .arg("STREAMS")
                        .arg(key)
                        .arg(&from)
                        .cmd("EVAL")
                        .arg(FIRST_AND_LAST)
                        .arg(1)
                        .arg(key)
                        .query_async(&mut c)
                        .await
                })
                .await?;
            for stream in reply.map(|r| r.keys).unwrap_or_default() {
                for entry in stream.ids {
                    if let Some(delivered) = decode(&entry) {
                        cursor = Some(delivered.id);
                        live.send(Signal::Event(Arc::new(delivered)));
                    } else if let Some(id) = EntryId::parse(&entry.id) {
                        cursor = Some(id);
                    }
                }
            }
            // A stream recreated behind the cursor (Redis restarted empty)
            // would never answer it: attach at its end again.
            let last = parse_bounds(bounds.as_deref()).map(|(_, last)| last);
            if cursor.zip(last).is_some_and(|(cursor, last)| cursor > last) {
                cursor = None;
                lost = true;
            }
            Ok(())
        }
        .await;
        match step {
            Ok(()) => failures = 0,
            Err(error) => {
                failures += 1;
                if failures == 1 {
                    tracing::warn!(%error, "Could not read live events; pages poll until it is back");
                }
                // The streams end, so their pages poll at their usual paces
                // until this server can read again.
                cursor = None;
                lost = true;
                live.0.attached.send_replace(false);
                live.send(Signal::Down);
                let wait = Duration::from_millis(500 * 2u64.pow(failures.min(6)));
                tokio::time::sleep(wait.min(Duration::from_secs(30))).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(audience: Audience) -> LiveEvent {
        LiveEvent {
            topic: "clarifications".into(),
            contest_id: Some(7),
            audience,
            subject: None,
        }
    }

    #[test]
    fn a_viewer_hears_only_its_contest_and_its_audience() {
        let contestant = Listener {
            contests: vec![7],
            user_id: Some(3),
            ..Listener::default()
        };
        let staff = Listener {
            staff: true,
            user_id: Some(9),
            ..contestant.clone()
        };
        // A broadcast key: no user, not staff.
        let broadcast = Listener {
            user_id: None,
            ..contestant.clone()
        };
        assert!(broadcast.hears(&event(Audience::Contest)));
        assert!(!broadcast.hears(&event(Audience::Staff)));
        assert!(!broadcast.hears(&event(Audience::User { user_id: 3 })));
        assert!(contestant.hears(&event(Audience::Contest)));
        assert!(!contestant.hears(&event(Audience::Staff)));
        assert!(staff.hears(&event(Audience::Staff)));
        assert!(contestant.hears(&event(Audience::User { user_id: 3 })));
        assert!(!contestant.hears(&event(Audience::User { user_id: 4 })));
        // Staff hear another user's event only through an audience that
        // names staff.
        assert!(!staff.hears(&event(Audience::User { user_id: 3 })));
        let elsewhere = LiveEvent {
            contest_id: Some(8),
            ..event(Audience::Contest)
        };
        assert!(!contestant.hears(&elsewhere));
        // A stream that did not join the site hears no site event.
        let site = |audience| LiveEvent {
            contest_id: None,
            ..event(audience)
        };
        assert!(!contestant.hears(&site(Audience::Contest)));
        assert!(!broadcast.hears(&site(Audience::Contest)));
    }

    /// The host's site topics reach whoever holds the permission their
    /// route needs, and never a contestant; what a server can judge reaches
    /// every signed-in viewer, who reads it to submit.
    #[test]
    fn each_host_site_topic_reaches_only_the_readers_of_its_route() {
        use broccoli_server_sdk::permissions as perm;
        let contestant = Listener {
            site: true,
            contests: vec![7],
            user_id: Some(3),
            permissions: vec![perm::SUBMISSION_SUBMIT.into()],
            ..Listener::default()
        };
        let holder = |permission: &str| Listener {
            site: true,
            user_id: Some(1),
            permissions: vec![permission.into()],
            ..Listener::default()
        };
        let sent = |topic: &str| LiveEvent {
            topic: topic.into(),
            contest_id: None,
            audience: site_audience(topic).expect("a host site topic"),
            subject: None,
        };
        for (topic, permission) in [
            (topics::DLQ, perm::DLQ_MANAGE),
            (topics::OPS_ISSUES, perm::SYSTEM_VIEW),
            (topics::PLUGINS, perm::PLUGIN_MANAGE),
            (topics::SUBMISSIONS, perm::SUBMISSION_VIEW_ALL),
        ] {
            assert!(holder(permission).hears(&sent(topic)), "{topic}");
            assert!(!contestant.hears(&sent(topic)), "{topic}");
            assert!(!holder(perm::CONTEST_MANAGE).hears(&sent(topic)), "{topic}");
        }
        assert!(contestant.hears(&sent(topics::REGISTRIES)));
        // Not the host's: nothing is sent.
        assert_eq!(site_audience("print.jobs"), None);
        assert_eq!(site_audience(topics::CLARIFICATIONS), None);
    }

    #[test]
    fn a_site_event_reaches_only_the_viewers_its_audience_names() {
        let site = |audience| LiveEvent {
            topic: "dlq".into(),
            contest_id: None,
            audience,
            subject: None,
        };
        let admins = || Audience::Permission {
            permission: "system:admin".into(),
        };
        let admin = Listener {
            site: true,
            user_id: Some(1),
            permissions: vec!["system:admin".into()],
            ..Listener::default()
        };
        let contestant = Listener {
            site: true,
            contests: vec![7],
            user_id: Some(3),
            permissions: vec!["submission:submit".into()],
            ..Listener::default()
        };
        assert!(admin.hears(&site(admins())));
        assert!(!contestant.hears(&site(admins())));
        assert!(contestant.hears(&site(Audience::User { user_id: 3 })));
        assert!(!admin.hears(&site(Audience::User { user_id: 3 })));
        assert!(admin.hears(&site(Audience::Contest)));
        // A permission names who hears in a contest too, never beyond it.
        let in_contest = |contest_id| LiveEvent {
            contest_id: Some(contest_id),
            ..site(admins())
        };
        assert!(!admin.hears(&in_contest(7)));
        assert!(!contestant.hears(&in_contest(7)));
        let joined = Listener {
            contests: vec![7],
            ..admin.clone()
        };
        assert!(joined.hears(&in_contest(7)));
        assert!(!joined.hears(&in_contest(8)));
    }

    #[test]
    fn entry_ids_order_as_redis_orders_them() {
        let id = |s| EntryId::parse(s).unwrap();
        assert!(id("5-0") < id("5-1"));
        assert!(id("5-9") < id("10-0"));
        assert_eq!(id("5-1").to_string(), "5-1");
        assert_eq!(EntryId::parse("five"), None);
        assert_eq!(EntryId::parse("5"), None);
    }

    #[test]
    fn stream_bounds_read_empty_and_missing_streams() {
        assert_eq!(
            parse_bounds(Some("3-0|9-2")),
            Some((EntryId::parse("3-0"), EntryId::parse("9-2").unwrap()))
        );
        assert_eq!(
            parse_bounds(Some("|9-2")),
            Some((None, EntryId::parse("9-2").unwrap()))
        );
        assert_eq!(parse_bounds(None), Some((None, EntryId { ms: 0, seq: 0 })));
    }

    #[test]
    fn a_server_that_has_not_read_the_switch_does_not_call_it_off() {
        let client = redis::Client::open("redis://127.0.0.1:1").unwrap();
        let live = LiveEvents::new(Some(client), "live".into());
        assert!(!live.switch_known());
        live.set_on(false);
        assert!(live.switch_known());
        // With no Redis there is nothing to read: off, and known to be.
        assert!(LiveEvents::disabled().switch_known());
    }

    #[tokio::test(start_paused = true)]
    async fn an_identical_event_within_the_coalescing_window_is_sent_once_at_its_end() {
        let live = LiveEvents::disabled();
        let first = event(Audience::Contest);
        assert_eq!(live.admit(&first), Admit::Now);
        tokio::time::advance(Duration::from_millis(100)).await;
        // A change after the page read the first one is still heard, once the
        // window closes, and the changes in between ride along with it.
        assert_eq!(live.admit(&first), Admit::After(Duration::from_millis(150)));
        assert_eq!(live.admit(&first), Admit::Pending);
        assert_eq!(live.admit(&event(Audience::Staff)), Admit::Now);
        tokio::time::advance(Duration::from_millis(150)).await;
        live.sent_later(&first);
        assert_eq!(live.admit(&first), Admit::After(COALESCE));
    }

    /// The events a burst of `changes` dead letters, spread evenly over
    /// `span`, sends to the pages, and whether the last was sent after the
    /// last letter, so the page reads what the burst left.
    async fn burst_of_dead_letters(changes: u32, span: Duration) -> (usize, bool) {
        let live = LiveEvents::disabled();
        live.set_on(true);
        let gap = span / changes;
        let mut last_change = tokio::time::Instant::now();
        for _ in 0..changes {
            last_change = tokio::time::Instant::now();
            live.site_changed(topics::DLQ);
            tokio::time::advance(gap).await;
        }
        // Long enough for the repeat held for the window to go out.
        tokio::time::sleep(COALESCE * 2).await;
        let appended = live.0.appended.lock().unwrap();
        let told_last = appended.last().is_some_and(|at| *at >= last_change);
        (appended.len(), told_last)
    }

    #[tokio::test(start_paused = true)]
    async fn a_burst_of_dead_letters_reaches_the_pages_as_a_bounded_number_of_events() {
        let span = Duration::from_secs(10);
        // One event per coalescing window, and the one the last window held.
        let bound = (span.as_millis() / COALESCE.as_millis()) as usize + 1;
        for changes in [100, 1_000, 10_000] {
            let (sent, told_last) = burst_of_dead_letters(changes, span).await;
            assert!(
                sent <= bound,
                "{changes} dead letters over {span:?} sent {sent} events, more than {bound}"
            );
            assert!(
                told_last,
                "the last of {changes} dead letters was never told"
            );
        }
        // A burst inside one window is one event now and one at its end.
        assert_eq!(burst_of_dead_letters(1_000, COALESCE / 2).await, (2, true));
    }
}
