//! The bridge's loop: read the contest every [`READ_EVERY`], log what
//! changed, and serve the API from it until stopped. A read that fails
//! leaves the last export served and is tried again with backoff, so the
//! bridge rides out a server restart or a lost network on its own.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Context;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use super::accounts::{Accounts, View};
use super::journal::Journal;
use super::model::export;
use super::serve::{Bridge, ViewState, router};
use super::source::{Reader, Source};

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
pub const NO_STAFF: &str =
    "the full view needs a staff member signed in to the bridge; the frozen view works without";

pub struct ClicsOptions {
    /// The server's address, such as `http://10.0.0.2:3000`.
    pub server: String,
    pub contest_id: i32,
    /// A broadcast key of the contest: the frozen view reads with it.
    pub key: String,
    /// Where the accounts and each view's log are kept.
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
    let mut frozen = Source::new(
        client,
        &options.server,
        options.contest_id,
        Reader::Key(options.key),
    );
    let state = bridge.views[&View::Frozen].clone();
    let mut failures = 0usize;
    loop {
        let wait = match frozen.read(Instant::now()).await {
            Ok(reading) => {
                failures = 0;
                let recorded = state.update(|live| -> anyhow::Result<usize> {
                    let milestones = live.journal.milestones().after(&reading);
                    let out = export(&reading, &milestones);
                    let events = live.journal.record(&out)?;
                    live.journal.keep_milestones(milestones)?;
                    live.export = Some(out);
                    Ok(events)
                });
                match recorded {
                    Ok(0) => {}
                    Ok(events) => info!("{events} change(s) logged"),
                    Err(e) => warn!("the frozen view's log could not be written: {e:#}"),
                }
                READ_EVERY
            }
            Err(e) => {
                let wait = BACKOFF[failures.min(BACKOFF.len() - 1)];
                failures += 1;
                warn!("reading the contest failed (trying again in {wait:?}): {e:#}");
                wait
            }
        };
        tokio::select! {
            () = stop.cancelled() => break,
            () = tokio::time::sleep(wait) => {}
        }
    }
    serving
        .await
        .context("the API server stopped")?
        .context("serving the API")?;
    Ok(())
}
