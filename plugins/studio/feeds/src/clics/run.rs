//! The bridge's loops: each view reads the contest every [`READ_EVERY`] and
//! logs what changed, the API serves from them, and a heartbeat tells
//! Broccoli how the bridge stands, until stopped. A read that fails leaves
//! the last export served and is tried again with backoff, so the bridge
//! rides out a server restart or a lost network on its own. The frozen view
//! reads with the broadcast key; the full view reads as the staff member
//! signed in to the bridge, and answers why it cannot while no one is.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Context;
use broccoli_cli_core::client::{Client, ClientError};
use broccoli_cli_core::credentials::{CredentialsFile, StoredTokens};
use broccoli_cli_core::server::ServerUrl;
use broccoli_cli_core::session::{Session, SessionError};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use super::accounts::{Accounts, View};
use super::journal::Journal;
use super::model::{Reading, export};
use super::serve::{Bridge, UseLog, ViewState, router};
use super::source::{NotStaff, Reader, SignedOut, Source};
use crate::operations::{Conditions, Operations};

/// How often the contest is read.
pub const READ_EVERY: Duration = Duration::from_secs(2);

/// The waits after each failed read in a row, then the last, repeated.
const BACKOFF: [Duration; 4] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(20),
];

/// Why the full view answers nothing while no staff member has signed in.
pub const NO_STAFF: &str = "the full view needs a staff member signed in to the bridge \
     (`broccoli-feeds clics login`); the frozen view works without";

/// Why the full view answers nothing once its staff sign-in ended.
pub const SIGNED_OUT: &str = "the staff sign-in has ended; sign in again with \
     `broccoli-feeds clics login`; the frozen view works without";

/// Why the full view answers nothing while the account signed in sees no
/// more than a spectator.
pub const NOT_STAFF: &str = "the account signed in to the bridge does not see the whole \
     board through the freeze, so it is not staff of this contest; sign in with a staff account";

/// The file in the bridge's directory that keeps its staff session.
pub const STAFF_FILE: &str = "staff.json";

/// How the bridge stands, as its heartbeat tells Broccoli.
#[derive(Default)]
pub struct Health {
    /// When the frozen view last read the contest.
    pub frozen_read: Option<Instant>,
    /// Who the full view reads as, while it does.
    pub staff: Option<String>,
    /// Whether the account signed in sees less than the whole contest, so
    /// the full view does not serve.
    pub not_staff: bool,
    /// The latest read that failed, cleared by the next that works.
    pub last_error: Option<String>,
}

pub struct ClicsOptions {
    /// The server's address, such as `http://10.0.0.2:3000`.
    pub server: String,
    pub contest_id: i32,
    /// A broadcast key of the contest: the frozen view reads with it, and
    /// the bridge reports to Broccoli with it.
    pub key: String,
    /// Where the accounts, the staff session and each view's log are kept.
    pub dir: PathBuf,
    /// Where the API listens.
    pub bind: SocketAddr,
}

/// Runs the bridge until `stop`, listening on `options.bind`.
pub async fn run(options: ClicsOptions, stop: CancellationToken) -> anyhow::Result<()> {
    let listener = tokio::net::TcpListener::bind(options.bind)
        .await
        .with_context(|| format!("listening on {}", options.bind))?;
    run_on(options, listener, stop).await
}

/// Runs the bridge until `stop`, serving on `listener`.
pub async fn run_on(
    options: ClicsOptions,
    listener: tokio::net::TcpListener,
    stop: CancellationToken,
) -> anyhow::Result<()> {
    super::accounts::private_dir(&options.dir)?;
    let (accounts, made) = Accounts::load_or_make(&options.dir)?;
    if made {
        info!(
            "made the frozen and full accounts; `broccoli-feeds clics accounts` shows their passwords"
        );
    }
    let mut views = HashMap::new();
    for view in View::ALL {
        let journal = Journal::open(&options.dir.join(view.name()))?;
        let unavailable = (view == View::Full).then(|| NO_STAFF.to_owned());
        views.insert(view, ViewState::new(journal, unavailable));
    }
    let bridge = Arc::new(Bridge {
        accounts,
        contest_id: options.contest_id.to_string(),
        views,
        full_reads: UseLog::default(),
    });
    let address = listener
        .local_addr()
        .context("reading the listening address")?;
    info!("serving the CLICS API at http://{address}/api");
    let serving = {
        let stop = stop.clone();
        let app = router(bridge.clone());
        tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async move { stop.cancelled().await })
                .await
        })
    };

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .context("building the HTTP client")?;
    let health = Arc::new(Mutex::new(Health::default()));
    let options = Arc::new(options);
    let frozen = tokio::spawn(follow_frozen(
        Source::new(
            client.clone(),
            &options.server,
            options.contest_id,
            Reader::Key(options.key.clone()),
        ),
        bridge.views[&View::Frozen].clone(),
        health.clone(),
        stop.clone(),
    ));
    let full = tokio::spawn(follow_full(
        client.clone(),
        options.clone(),
        bridge.views[&View::Full].clone(),
        health.clone(),
        stop.clone(),
    ));
    let beat = tokio::spawn(beat(client, options, bridge, health, stop));
    frozen.await.context("the frozen view's reader stopped")?;
    full.await.context("the full view's reader stopped")?;
    beat.await.context("the heartbeat stopped")?;
    serving
        .await
        .context("the API server stopped")?
        .context("serving the API")?;
    Ok(())
}

/// Records `reading` in `state`'s log and export.
fn record(state: &ViewState, view: View, reading: &Reading) {
    let recorded = state.update(|live| -> anyhow::Result<usize> {
        let milestones = live.journal.milestones().after(reading);
        let out = export(reading, &milestones);
        let events = live.journal.record(&out)?;
        live.journal.keep_milestones(milestones)?;
        live.export = Some(out);
        Ok(events)
    });
    match recorded {
        Ok(0) => {}
        Ok(events) => info!("{}: {events} change(s) logged", view.name()),
        Err(e) => warn!("the {} view's log could not be written: {e:#}", view.name()),
    }
}

/// The wait after `failures` failed reads in a row.
fn backoff(failures: usize) -> Duration {
    BACKOFF[failures.saturating_sub(1).min(BACKOFF.len() - 1)]
}

/// Waits `wait`; false once `stop` is cancelled.
async fn pause(stop: &CancellationToken, wait: Duration) -> bool {
    tokio::select! {
        () = stop.cancelled() => false,
        () = tokio::time::sleep(wait) => true,
    }
}

fn note_error(health: &Mutex<Health>, error: Option<String>) {
    health.lock().unwrap_or_else(|e| e.into_inner()).last_error = error;
}

/// Reads with the broadcast key into the frozen view until `stop`.
async fn follow_frozen(
    mut source: Source,
    state: Arc<ViewState>,
    health: Arc<Mutex<Health>>,
    stop: CancellationToken,
) {
    let mut failures = 0usize;
    loop {
        let wait = match source.read(Instant::now()).await {
            Ok(reading) => {
                failures = 0;
                record(&state, View::Frozen, &reading);
                let mut health = health.lock().unwrap_or_else(|e| e.into_inner());
                health.frozen_read = Some(Instant::now());
                health.last_error = None;
                READ_EVERY
            }
            Err(e) => {
                failures += 1;
                let wait = backoff(failures);
                warn!("reading the contest failed (trying again in {wait:?}): {e:#}");
                note_error(&health, Some(format!("{e:#}")));
                wait
            }
        };
        if !pause(&stop, wait).await {
            return;
        }
    }
}

/// The staff session saved in `store` for `server`, if one is, with who it
/// signs in as.
async fn staff_session(
    store: &CredentialsFile,
    server: &ServerUrl,
) -> Option<anyhow::Result<(Arc<Client>, String)>> {
    let tokens = store.read(server)?;
    let client = Arc::new(Client::new(Session::stored(
        server.clone(),
        tokens.clone(),
        store.clone(),
    )));
    let asking = client.clone();
    let me = tokio::task::spawn_blocking(move || asking.me()).await;
    Some(match me {
        Ok(Ok(me)) => Ok((client, me.username)),
        Ok(Err(ClientError::Session(SessionError::Rejected))) => Err(anyhow::anyhow!(SignedOut)),
        Ok(Err(e)) => Err(anyhow::anyhow!("asking who is signed in: {e}")),
        Err(e) => Err(anyhow::anyhow!("asking who is signed in: {e}")),
    })
}

/// Reads as the staff member signed in (`STAFF_FILE`) into the full view
/// until `stop`. With no one signed in, or once the sign-in ends, the view
/// answers why and the file is looked at again on each read, so a new
/// `clics login` takes effect without a restart.
async fn follow_full(
    client: reqwest::Client,
    options: Arc<ClicsOptions>,
    state: Arc<ViewState>,
    health: Arc<Mutex<Health>>,
    stop: CancellationToken,
) {
    let store = CredentialsFile::at(options.dir.join(STAFF_FILE));
    let server: ServerUrl = match options.server.parse() {
        Ok(server) => server,
        Err(e) => {
            warn!("the full view cannot read: the server address: {e}");
            return;
        }
    };
    // The session that ended, so the same spent pair is not tried again.
    let mut ended: Option<StoredTokens> = None;
    let mut reading: Option<(Source, Arc<Client>)> = None;
    let mut failures = 0usize;
    loop {
        if reading.is_none() {
            let fresh = store.read(&server).filter(|t| ended.as_ref() != Some(t));
            if fresh.is_none() {
                state.set_unavailable(Some(if ended.is_some() {
                    SIGNED_OUT
                } else {
                    NO_STAFF
                }));
                if !pause(&stop, READ_EVERY).await {
                    return;
                }
                continue;
            }
            match staff_session(&store, &server).await {
                Some(Ok((staff, name))) => {
                    info!("the full view reads as {name}");
                    health.lock().unwrap_or_else(|e| e.into_inner()).staff = Some(name);
                    let source = Source::new(
                        client.clone(),
                        &options.server,
                        options.contest_id,
                        Reader::Staff(staff.clone()),
                    );
                    reading = Some((source, staff));
                }
                Some(Err(e)) if e.is::<SignedOut>() => {
                    warn!("the full view: {SIGNED_OUT}");
                    ended = store.read(&server);
                    continue;
                }
                Some(Err(e)) => {
                    failures += 1;
                    warn!("the full view cannot start: {e:#}");
                    note_error(&health, Some(format!("{e:#}")));
                    if !pause(&stop, backoff(failures)).await {
                        return;
                    }
                    continue;
                }
                None => continue,
            }
        }
        let Some((source, staff)) = reading.as_mut() else {
            continue;
        };
        // `clics logout` removed the session, or `clics login` saved
        // another: follow the file. A refresh saves its new pair there too,
        // so only a pair this session does not hold is another's.
        match store.read(&server) {
            None => {
                info!("the staff member signed out; the full view stops");
                state.set_unavailable(Some(NO_STAFF));
                let mut health = health.lock().unwrap_or_else(|e| e.into_inner());
                health.staff = None;
                health.not_staff = false;
                drop(health);
                reading = None;
                continue;
            }
            Some(saved) if staff.session().bearer().ok().as_ref() != Some(&saved.token) => {
                reading = None;
                continue;
            }
            Some(_) => {}
        }
        let wait = match source.read(Instant::now()).await {
            Ok(read) => {
                failures = 0;
                record(&state, View::Full, &read);
                state.set_unavailable(None);
                health.lock().unwrap_or_else(|e| e.into_inner()).not_staff = false;
                READ_EVERY
            }
            // What a spectator sees must not pass for the whole truth.
            Err(e) if e.is::<NotStaff>() => {
                state.set_unavailable(Some(NOT_STAFF));
                health.lock().unwrap_or_else(|e| e.into_inner()).not_staff = true;
                READ_EVERY
            }
            Err(e) if e.is::<SignedOut>() => {
                warn!("the full view: {SIGNED_OUT}");
                state.set_unavailable(Some(SIGNED_OUT));
                ended = store.read(&server);
                reading = None;
                let mut held = health.lock().unwrap_or_else(|e| e.into_inner());
                held.staff = None;
                held.not_staff = false;
                drop(held);
                note_error(&health, Some(SIGNED_OUT.to_owned()));
                READ_EVERY
            }
            Err(e) => {
                failures += 1;
                let wait = backoff(failures);
                warn!("the full view's read failed (trying again in {wait:?}): {e:#}");
                note_error(&health, Some(format!("{e:#}")));
                wait
            }
        };
        if !pause(&stop, wait).await {
            return;
        }
    }
}

/// How often the bridge tells Broccoli it is up.
pub const BEAT_EVERY: Duration = Duration::from_secs(2);

/// Tells Broccoli how the bridge stands every [`BEAT_EVERY`], as a broadcast
/// source of kind `clics` that Operations watches (30 seconds of silence
/// alerts), degraded while a read fails, and reports each new failure as an
/// issue.
async fn beat(
    client: reqwest::Client,
    options: Arc<ClicsOptions>,
    bridge: Arc<Bridge>,
    health: Arc<Mutex<Health>>,
    stop: CancellationToken,
) {
    let source = format!("clics:{}", options.bind.port());
    let ops = Operations::new(
        client,
        &options.server,
        options.contest_id,
        &options.key,
        &source,
    );
    let mut raised = Conditions::default();
    loop {
        let (showing, degraded, age, error, not_staff) = {
            let health = health.lock().unwrap_or_else(|e| e.into_inner());
            let clients: usize = bridge.views.values().map(|v| v.open_feeds()).sum();
            let views = match &health.staff {
                Some(name) if health.not_staff => {
                    format!("frozen only ({name} does not see the whole contest)")
                }
                Some(name) => format!("frozen and full (as {name})"),
                None => "frozen only".to_owned(),
            };
            (
                format!("{views}, {clients} feed(s) open"),
                health.last_error.is_some() || health.not_staff,
                health.frozen_read.map(|at| at.elapsed()),
                health.last_error.clone(),
                health.not_staff,
            )
        };
        ops.heartbeat("clics", &showing, degraded, age).await;
        if let Some(error) = &error {
            let condition = if error == SIGNED_OUT {
                "signed-out"
            } else {
                "read"
            };
            if raised.due(condition, Instant::now()) {
                ops.issue(condition, error).await;
            }
        }
        if not_staff && raised.due("not-staff", Instant::now()) {
            ops.issue("not-staff", NOT_STAFF).await;
        }
        if !pause(&stop, BEAT_EVERY).await {
            return;
        }
    }
}
