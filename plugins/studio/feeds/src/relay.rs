//! The media relay for one contest: MediaMTX, run with the config studio
//! generates, and the reports that tell Broccoli how it stands.
//!
//! Nothing here is configured by hand. The relay key names the contest's
//! relay. Studio answers with the MediaMTX config, the address MediaMTX asks
//! before every read and publish, and the address the relay reports to.
//! Those addresses carry a secret that studio rotates on each config
//! fetch. While one relay of a contest reports, studio refuses a second
//! one unless that one takes over. A relay that was taken over learns it
//! from its next report and stops.

use std::net::IpAddr;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::Context;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio_util::sync::CancellationToken;
use tracing::{Level, debug, error, info, warn};

use crate::hub::{ClipReport, Hub};
use crate::operations::{Conditions, Operations};
use crate::recording::{self, DiskReport, RecordAnswer};

/// How often the relay reports.
pub const REPORT_EVERY: Duration = Duration::from_secs(2);

/// Where MediaMTX's API listens: loopback only, as studio's config sets it.
pub const MEDIAMTX_API: &str = "http://127.0.0.1:9997";

/// The waits before each retry of a config fetch the server could not
/// answer, then the last one, repeated.
const RETRY: [Duration; 4] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
];

/// The most paths MediaMTX lists on one page.
const PAGE: usize = 1_000;

/// How long MediaMTX must run after it was started again before the relay
/// says it is well: one that keeps exiting comes up for a moment each time.
const STEADY_AFTER: Duration = Duration::from_secs(15);

/// How often the order hub tries its port again while another program holds
/// it.
const HUB_RETRY: Duration = Duration::from_secs(5);

/// The wait before MediaMTX is started again after it exits.
const RESTART_AFTER: Duration = Duration::from_secs(1);

/// How often the relay measures its disk: walking the recordings takes a
/// while once there are many.
const DISK_EVERY: Duration = Duration::from_secs(30);

/// The most time one request to the server or to MediaMTX may take.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// What to run, and for which contest.
#[derive(Debug, Clone)]
pub struct RelayOptions {
    /// The server's address, such as `http://10.0.0.2:3000`.
    pub server: String,
    pub contest: i32,
    /// The contest's relay key.
    pub key: String,
    /// The MediaMTX executable.
    pub mediamtx: PathBuf,
    /// Where the config is written.
    pub dir: PathBuf,
    /// Replace a relay of the contest that is still running.
    pub take_over: bool,
    /// The name this relay reports under.
    pub source: String,
    /// The file a director key of the contest is kept in: while it holds
    /// one, the relay runs the director beside it ([`crate::director`]).
    pub director: Option<PathBuf>,
    /// The command MediaMTX runs when someone reads a cold feed; none runs
    /// this program's `relay demand`. A test, which is not this program,
    /// gives its own.
    pub demand: Option<String>,
}

/// The exit code of a relay whose key the server refused: no restart
/// helps until someone fixes the key, the server address or the contest.
pub const REFUSED_EXIT: u8 = 4;

/// The server refused this relay's key or contest.
#[derive(Debug)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// The exit code of a relay another relay took over: whatever restarts it
/// must not, or the two would take the contest from each other.
pub const REPLACED_EXIT: u8 = 3;

/// Why the relay stopped.
#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    /// It was asked to stop.
    Stopped,
    /// Another relay took over the contest.
    Replaced,
}

/// What studio answers a config fetch with.
#[derive(Debug, Deserialize)]
struct RelayConfig {
    mediamtx: String,
    auth_path: String,
    report_path: String,
    /// Where the relay reads the warm set (`crate::hub`).
    warm_path: String,
    /// The port the order hub listens on.
    hub_port: u16,
}

/// A refusal's body, as the server sends it.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Refusal {
    pub(crate) code: String,
    pub(crate) message: String,
}

/// One feed as the relay reports it to studio.
#[derive(Debug, Serialize, PartialEq)]
pub struct FeedReport {
    pub path: String,
    pub ready: bool,
    pub readers: u32,
    pub bytes_received: u64,
    /// How long it has been up without a break, in seconds by the relay's
    /// clock, while it is: a replay plays only a stretch a feed covered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ready_secs: Option<f64>,
    /// Who publishes it, for dropping them; kept on the relay.
    #[serde(skip)]
    pub source: Option<Source>,
}

/// A feed's publisher, as MediaMTX names it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Source {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
}

impl Source {
    /// MediaMTX's API route that drops this publisher, for the kinds the
    /// relay's config serves.
    pub fn kick_path(&self) -> Option<String> {
        let kind = match self.kind.as_str() {
            "rtspSession" => "rtspsessions",
            "rtspsSession" => "rtspssessions",
            "webRTCSession" => "webrtcsessions",
            _ => return None,
        };
        Some(format!("/v3/{kind}/kick/{}", self.id))
    }
}

/// MediaMTX's list of paths (`GET /v3/paths/list`).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PathList {
    #[serde(default)]
    page_count: usize,
    items: Vec<PathItem>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PathItem {
    name: String,
    #[serde(default)]
    ready: bool,
    #[serde(default)]
    readers: Vec<serde_json::Value>,
    #[serde(default)]
    bytes_received: u64,
    #[serde(default)]
    ready_time: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(default)]
    source: Option<Source>,
}

/// Whether `path` is a team feed of contest `contest`
/// (`c{contest}/u{user}/{kind}`): the relay reports those alone.
fn is_feed_of(contest: i32, path: &str) -> bool {
    path.strip_prefix(&format!("c{contest}/u"))
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(user, _)| !user.is_empty() && user.bytes().all(|b| b.is_ascii_digit()))
}

/// Contest `contest`'s feeds on one page of MediaMTX's path list, `body`,
/// read at `now` on the relay's clock, and how many pages the list has.
pub fn feeds_of(
    contest: i32,
    body: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> anyhow::Result<(Vec<FeedReport>, usize)> {
    let list: PathList = serde_json::from_str(body).context("MediaMTX's path list")?;
    let feeds = list
        .items
        .into_iter()
        .filter(|item| is_feed_of(contest, &item.name))
        .map(|item| FeedReport {
            path: item.name,
            ready: item.ready,
            readers: u32::try_from(item.readers.len()).unwrap_or(u32::MAX),
            bytes_received: item.bytes_received,
            ready_secs: item
                .ready_time
                .filter(|_| item.ready)
                .map(|at| (now - at).num_milliseconds().max(0) as f64 / 1000.0),
            source: item.source,
        })
        .collect();
    Ok((feeds, list.page_count))
}

/// `feeds` with every path in `seen` that MediaMTX no longer lists added
/// back as down. MediaMTX drops a feed's path once its publisher leaves and
/// no one reads it, so a team whose machine stopped sending would otherwise
/// read as never seen, and count for nothing in the relay's health. `seen`
/// gains the paths listed now.
pub fn with_dropped(
    mut feeds: Vec<FeedReport>,
    seen: &mut std::collections::BTreeSet<String>,
) -> Vec<FeedReport> {
    let listed: std::collections::BTreeSet<String> =
        feeds.iter().map(|feed| feed.path.clone()).collect();
    feeds.extend(seen.difference(&listed).map(|path| FeedReport {
        path: path.clone(),
        ready: false,
        readers: 0,
        bytes_received: 0,
        ready_secs: None,
        source: None,
    }));
    seen.extend(listed);
    feeds
}

/// Drops the publishers of `paths` among `feeds`, as studio asks: their
/// machines may no longer publish.
async fn drop_publishers(client: &reqwest::Client, feeds: &[FeedReport], paths: &[String]) {
    for feed in feeds.iter().filter(|feed| paths.contains(&feed.path)) {
        let Some(kick) = feed.source.as_ref().and_then(Source::kick_path) else {
            continue;
        };
        info!(
            path = feed.path,
            "dropping a publisher studio no longer allows"
        );
        match client.post(format!("{MEDIAMTX_API}{kick}")).send().await {
            Ok(res) if res.status().is_success() => {}
            Ok(res) => warn!(
                path = feed.path,
                "MediaMTX answered {} to a drop",
                res.status()
            ),
            Err(e) => warn!(
                path = feed.path,
                "dropping a publisher: {}",
                e.without_url()
            ),
        }
    }
}

/// What the relay shows in the sources list: how many feeds are up.
pub fn showing(feeds: &[FeedReport]) -> String {
    let up = feeds.iter().filter(|feed| feed.ready).count();
    format!("{up} feeds up")
}

/// The wait before retry `attempt` (0 for the first).
fn retry_delay(attempt: usize) -> Duration {
    RETRY[attempt.min(RETRY.len() - 1)]
}

/// Runs the relay until `stop` is cancelled or another relay takes over.
/// Fails only on what no retry fixes: a key the server refuses, or a
/// MediaMTX that cannot be started at all.
pub async fn run(options: RelayOptions, stop: CancellationToken) -> anyhow::Result<Ended> {
    let client = reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .build()
        .context("the HTTP client")?;
    let server = options.server.trim_end_matches('/').to_string();
    let Some(config) = fetch_config(&client, &server, &options, &stop).await? else {
        return Ok(Ended::Stopped);
    };
    std::fs::create_dir_all(&options.dir)
        .with_context(|| format!("creating {}", options.dir.display()))?;
    let config_file = options.dir.join("mediamtx.yml");
    std::fs::write(&config_file, &config.mediamtx)
        .with_context(|| format!("writing {}", config_file.display()))?;
    let auth = format!("{server}{}", config.auth_path);
    let report = format!("{server}{}", config.report_path);
    let warm = format!("{server}{}", config.warm_path);

    // The order hub, the event stream that tells it to read the warm set
    // again, and the reads. They stop with the relay.
    let hub = Hub::new(options.contest).with_auth(&auth);
    let hub_stop = stop.child_token();
    let _hub = hub_stop.clone().drop_guard();
    let ops = Operations::new(
        client.clone(),
        &server,
        options.contest,
        &options.key,
        &options.source,
    );
    tokio::spawn(serve_hub(
        hub.clone(),
        config.hub_port,
        ops.clone(),
        hub_stop.clone(),
    ));
    let wake = std::sync::Arc::new(tokio::sync::Notify::new());
    tokio::spawn(crate::hub::listen(
        server.clone(),
        options.contest,
        options.key.clone(),
        wake.clone(),
        hub_stop.clone(),
    ));
    tokio::spawn(crate::hub::follow(
        client.clone(),
        warm,
        hub.clone(),
        wake,
        hub_stop.clone(),
    ));

    let demand = match &options.demand {
        Some(demand) => demand.clone(),
        None => demand_command(config.hub_port)?,
    };
    let (errors, mut error_lines) = unbounded_channel();
    let mut child = start(&options, &config_file, &auth, &errors)?;
    info!(contest = options.contest, "the relay is running");
    let mut tick = tokio::time::interval(REPORT_EVERY);
    let mut last_read = Instant::now();
    let mut answer = None;
    let mut raised = Conditions::default();
    // The director stops with the relay, whichever way the relay ends.
    let director_stop = stop.child_token();
    let _director = director_stop.clone().drop_guard();
    if let Some(file) = options.director.clone() {
        tokio::spawn(crate::director::run_from_file(
            file,
            server.clone(),
            options.contest,
            director_stop,
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    // Whether MediaMTX's API port answers for the one this relay started.
    let mut ours = false;
    let mut trouble = Trouble::default();
    let mut recorder = Recorder::default();
    let mut demand_paths = DemandPaths::default();
    loop {
        tokio::select! {
            () = stop.cancelled() => {
                let _ = child.kill().await;
                return Ok(Ended::Stopped);
            }
            status = child.wait() => {
                warn!(?status, "MediaMTX exited; starting it again");
                ours = false;
                if raised.due("media-restart", Instant::now()) {
                    let summary = match &status {
                        Ok(status) => format!("MediaMTX exited ({status}); the relay started it again"),
                        Err(e) => format!("MediaMTX could not be waited on ({e}); the relay started it again"),
                    };
                    let ops = ops.clone();
                    tokio::spawn(async move { ops.issue("media-restart", &summary).await });
                }
                tokio::time::sleep(RESTART_AFTER).await;
                child = start(&options, &config_file, &auth, &errors)?;
                match status {
                    Ok(status) => trouble.exited(&status.to_string(), Instant::now()),
                    Err(e) => trouble.exited(&e.to_string(), Instant::now()),
                }
                recorder.applied = None;
                demand_paths = DemandPaths::default();
            }
            Some(line) = error_lines.recv() => {
                if raised.due("media", Instant::now()) {
                    let ops = ops.clone();
                    tokio::spawn(async move { ops.issue("media", &line).await });
                }
            }
            _ = tick.tick() => {
                // Never another relay's MediaMTX: its feeds are another
                // contest's, and its settings are not this one's to change.
                if !ours {
                    match is_ours(&client, &auth).await {
                        Ok(true) => ours = true,
                        Ok(false) => {
                            error!("another relay's MediaMTX runs on this machine and holds the ports");
                            trouble.occupied();
                        }
                        // It is still starting, or exited.
                        Err(e) => debug!("asking MediaMTX whose it is: {e:#}"),
                    }
                }
                let read = if ours {
                    read_feeds(&client, options.contest).await
                } else {
                    Err(anyhow::anyhow!("this relay's MediaMTX does not answer"))
                };
                let feeds = match read {
                    Ok(feeds) => {
                        last_read = Instant::now();
                        trouble.answered(last_read);
                        Some(with_dropped(feeds, &mut seen))
                    }
                    Err(e) => {
                        warn!("reading MediaMTX: {e:#}");
                        None
                    }
                };
                recorder.measure(&options.dir).await;
                if let Some(off) = recorder.past_window(Instant::now()) {
                    warn!("the recording window closed without word from studio; stopping recording");
                    recorder.set(&client, options.contest, off).await;
                }
                if let Some(disk) = recorder.disk.filter(|disk| disk.free_percent() < recording::WARN_FREE_PERCENT)
                    && raised.due("disk", Instant::now())
                {
                    let summary = format!(
                        "The relay's disk has {:.1}% free; recording stops below 2%",
                        disk.free_percent()
                    );
                    let ops = ops.clone();
                    tokio::spawn(async move { ops.issue("disk", &summary).await });
                }
                if let Some(feeds) = &feeds {
                    let deleted = recorder.deleted.clone();
                    match report_feeds(&client, &report, feeds, recorder.disk.as_ref(), deleted.as_deref(), &hub.clip_reports()).await {
                        Reported::Done(new) => {
                            trouble.report = None;
                            if deleted.is_some() {
                                recorder.deleted = None;
                            }
                            if let Some(new) = &new {
                                let on = follow_warm(&hub, new.warm.clone());
                                demand_paths.set(&client, options.contest, &demand, on).await;
                                drop_publishers(&client, feeds, &new.drop).await;
                                if let Some(record) = &new.record {
                                    recorder.follow(&client, &options, record).await;
                                }
                            }
                            answer = new;
                        }
                        Reported::Failed(why) => trouble.report = Some(why),
                        Reported::Replaced => {
                            error!(
                                "another relay took over this contest, so this one stops; \
                                 start it with --take-over to take the contest back"
                            );
                            let _ = child.kill().await;
                            return Ok(Ended::Replaced);
                        }
                    }
                }
                heartbeat(&ops, feeds.as_deref(), answer.as_ref(), trouble.now(), &hub, last_read).await;
            }
        }
    }
}

/// Serves the order hub on `port` until `stop`, trying again while another
/// program holds the port, which Operations hears of once.
async fn serve_hub(hub: Hub, port: u16, ops: Operations, stop: CancellationToken) {
    let mut told = false;
    loop {
        match tokio::net::TcpListener::bind(("0.0.0.0", port)).await {
            Ok(listener) => {
                if let Err(e) = crate::hub::serve(hub, listener, stop).await {
                    error!("the order hub stopped: {e:#}");
                }
                return;
            }
            Err(e) if !told => {
                let summary = format!(
                    "The order hub cannot listen on port {port}: {e}. Machines send every feed at full rate"
                );
                error!("{summary}");
                ops.issue("hub", &summary).await;
                told = true;
            }
            Err(_) => {}
        }
        tokio::select! {
            () = stop.cancelled() => return,
            () = tokio::time::sleep(HUB_RETRY) => {}
        }
    }
}

/// Fetches the relay's config, retrying while the server cannot answer or
/// another relay is running. `None` once `stop` is cancelled.
async fn fetch_config(
    client: &reqwest::Client,
    server: &str,
    options: &RelayOptions,
    stop: &CancellationToken,
) -> anyhow::Result<Option<RelayConfig>> {
    let mut url = format!(
        "{server}/api/v1/p/studio/api/plugins/studio/contests/{}/relay/config",
        options.contest
    );
    url.push_str(&format!("?instance={}", instance_id(&options.dir)?));
    if options.take_over {
        url.push_str("&take_over=1");
    }
    let mut attempt = 0;
    loop {
        let wait = match client
            .get(&url)
            .header("X-Broadcast-Key", &options.key)
            .send()
            .await
        {
            Ok(res) if res.status().is_success() => {
                return Ok(Some(res.json().await.context("the relay config")?));
            }
            Ok(res) if res.status() == reqwest::StatusCode::CONFLICT => {
                warn!(
                    "another relay is running for contest {}; waiting for it to stop. \
                     Start this one with --take-over to replace it",
                    options.contest
                );
                retry_delay(RETRY.len())
            }
            Ok(res) if res.status().is_client_error() => {
                let status = res.status();
                let refusal: Refusal = res.json().await.unwrap_or_default();
                return Err(Refused(format!(
                    "the server refused this relay ({status} {}): {}. \
                     Check the server address, the contest and the relay key",
                    refusal.code, refusal.message
                ))
                .into());
            }
            Ok(res) => {
                warn!("the server answered {} to the config fetch", res.status());
                retry_delay(attempt)
            }
            Err(e) => {
                warn!("reaching the server: {}", e.without_url());
                retry_delay(attempt)
            }
        };
        attempt += 1;
        tokio::select! {
            () = stop.cancelled() => return Ok(None),
            () = tokio::time::sleep(wait) => {}
        }
    }
}

/// This relay's instance id, kept in `dir`, so the same relay restarted on
/// the same machine gets its contest back at once instead of waiting out
/// the old one's reports. Made on first use.
fn instance_id(dir: &std::path::Path) -> anyhow::Result<String> {
    let file = dir.join("instance");
    if let Ok(kept) = std::fs::read_to_string(&file) {
        let kept = kept.trim();
        if kept.len() == 32
            && kept
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        {
            return Ok(kept.to_string());
        }
    }
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let id = new_instance_id();
    std::fs::write(&file, &id).with_context(|| format!("writing {}", file.display()))?;
    Ok(id)
}

/// 128 bits from the standard library's per-process random hash keys: an
/// id, not a secret.
fn new_instance_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let half = || {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u32(std::process::id());
        hasher.finish()
    };
    format!("{:016x}{:016x}", half(), half())
}

/// What MediaMTX runs for a path someone reads while nobody publishes it:
/// this program, holding a demand on the order hub, so a reader of a cold
/// feed warms it (`crate::hub`). MediaMTX names the path in `MTX_PATH`.
fn demand_command(hub_port: u16) -> anyhow::Result<String> {
    let exe = std::env::current_exe().context("finding this program")?;
    let exe = exe.to_str().context("this program's path is not UTF-8")?;
    anyhow::ensure!(
        !exe.contains([' ', '"', '\'']),
        "this program's path {exe} has a space or a quote; install it where it has none"
    );
    Ok(format!("{exe} relay demand --port {hub_port}"))
}

/// Starts MediaMTX on `config`, asking `auth` before every read and
/// publish. Its error lines go to `errors` as well as the log.
fn start(
    options: &RelayOptions,
    config: &PathBuf,
    auth: &str,
    errors: &UnboundedSender<String>,
) -> anyhow::Result<Child> {
    let dir = std::path::absolute(&options.dir)
        .with_context(|| format!("resolving {}", options.dir.display()))?;
    // A recordings directory that cannot be made fails the recorder alone,
    // never the live feeds.
    if let Err(e) = recording::prepare(&dir) {
        warn!("making the recordings directory: {e}");
    }
    let mut command = Command::new(&options.mediamtx);
    // The recordings are footage of people: MediaMTX writes them for this
    // user alone.
    #[cfg(unix)]
    // SAFETY: `umask` is async-signal-safe and touches nothing else.
    unsafe {
        command.pre_exec(|| {
            libc::umask(0o077);
            Ok(())
        });
    }
    let mut child = command
        .arg(config)
        .env("MTX_AUTHHTTPADDRESS", auth)
        .env("MTX_PATHDEFAULTS_RECORDPATH", recording::record_path(&dir))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("starting MediaMTX ({})", options.mediamtx.display()))?;
    if let Some(out) = child.stdout.take() {
        tokio::spawn(relay_log(out, Level::INFO, errors.clone()));
    }
    if let Some(err) = child.stderr.take() {
        tokio::spawn(relay_log(err, Level::ERROR, errors.clone()));
    }
    Ok(child)
}

/// Passes MediaMTX's output, line by line, into this program's log at the
/// level MediaMTX gave it, or `unmarked` for a line with none (such as a
/// crash on stderr), with the relay secret taken out. Error lines also go
/// to `errors`, for Operations.
async fn relay_log(
    output: impl tokio::io::AsyncRead + Unpin,
    unmarked: Level,
    errors: UnboundedSender<String>,
) {
    let mut lines = BufReader::new(output).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let line = redact(&line);
        match mediamtx_level(&line).unwrap_or(unmarked) {
            Level::ERROR => {
                error!(target: "mediamtx", "{line}");
                let _ = errors.send(line);
            }
            Level::WARN => warn!(target: "mediamtx", "{line}"),
            Level::DEBUG => debug!(target: "mediamtx", "{line}"),
            _ => info!(target: "mediamtx", "{line}"),
        }
    }
}

/// The level of a MediaMTX log line: `2026/12/14 23:25:10 WAR [WebRTC] …`.
fn mediamtx_level(line: &str) -> Option<Level> {
    match line.split_whitespace().nth(2)? {
        "ERR" => Some(Level::ERROR),
        "WAR" => Some(Level::WARN),
        "INF" => Some(Level::INFO),
        "DEB" => Some(Level::DEBUG),
        _ => None,
    }
}

/// `text` with every relay secret and token in an address (`secret=…`,
/// `token=…`) replaced, so an error that quotes the sign-in check's address
/// or a playback request never logs them.
pub fn redact(text: &str) -> String {
    const MARKS: [&str; 2] = ["secret=", "token="];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((at, mark)) = MARKS
        .iter()
        .filter_map(|mark| rest.find(mark).map(|at| (at, mark)))
        .min()
    {
        let value = at + mark.len();
        out.push_str(&rest[..value]);
        out.push('…');
        let end = rest[value..]
            .find(|c: char| !c.is_ascii_alphanumeric())
            .map_or(rest.len(), |n| value + n);
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Contest `contest`'s feeds as MediaMTX lists them, every page of them.
async fn read_feeds(client: &reqwest::Client, contest: i32) -> anyhow::Result<Vec<FeedReport>> {
    // By path: one that moves to the next page between two reads is listed
    // twice.
    let mut feeds = std::collections::BTreeMap::new();
    let mut page = 0;
    loop {
        let (listed, pages) = read_page(client, contest, page).await?;
        feeds.extend(listed.into_iter().map(|feed| (feed.path.clone(), feed)));
        page += 1;
        if page >= pages {
            return Ok(feeds.into_values().collect());
        }
    }
}

async fn read_page(
    client: &reqwest::Client,
    contest: i32,
    page: usize,
) -> anyhow::Result<(Vec<FeedReport>, usize)> {
    let body = client
        .get(format!(
            "{MEDIAMTX_API}/v3/paths/list?itemsPerPage={PAGE}&page={page}"
        ))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    // MediaMTX stamps when a feed came up on this machine's clock, so how
    // long it has been up is read against the same clock; only that
    // duration leaves the relay.
    #[allow(clippy::disallowed_methods)]
    let now = chrono::Utc::now();
    feeds_of(contest, &body, now)
}

/// MediaMTX's own settings (`GET /v3/config/global/get`), as far as they
/// tell whose it is.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GlobalConfig {
    #[serde(default, rename = "authHTTPAddress")]
    auth_http_address: String,
}

/// Whether the MediaMTX on this machine's API port asks `auth`, the sign-in
/// check only this relay's run knows, so it is the one this relay started:
/// another contest's relay left running here holds the port, and its feeds
/// are not this contest's.
async fn is_ours(client: &reqwest::Client, auth: &str) -> anyhow::Result<bool> {
    let config: GlobalConfig = client
        .get(format!("{MEDIAMTX_API}/v3/config/global/get"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(config.auth_http_address == auth)
}

/// What keeps this relay from serving its contest while its process runs,
/// for its heartbeat to say: a relay whose reports are refused or whose
/// MediaMTX keeps exiting must not read as healthy.
#[derive(Debug, Default)]
struct Trouble {
    /// Why MediaMTX is not serving, and since when it runs again.
    media: Option<String>,
    started: Option<Instant>,
    /// Why studio did not take the last report.
    report: Option<String>,
}

impl Trouble {
    fn exited(&mut self, status: &str, now: Instant) {
        self.media = Some(format!(
            "MediaMTX keeps stopping ({status}); see this relay's log"
        ));
        self.started = Some(now);
    }

    /// MediaMTX's API port answers for another program.
    fn occupied(&mut self) {
        self.media = Some(
            "another relay on this machine holds its ports; stop that one: \
             sudo broccoli-feeds relay uninstall --contest ID"
                .into(),
        );
    }

    /// MediaMTX answered: it is well once it has run a while.
    fn answered(&mut self, now: Instant) {
        if self
            .started
            .is_none_or(|at| now.duration_since(at) >= STEADY_AFTER)
        {
            self.media = None;
        }
    }

    fn now(&self) -> Option<&str> {
        self.media.as_deref().or(self.report.as_deref())
    }
}

/// What studio answers a report: how the feeds stand against the teams
/// registered.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ReportAnswer {
    pub up: usize,
    pub expected: usize,
    /// Too many feeds dropped, by studio's rule.
    pub degraded: bool,
    /// Feeds whose publishers studio no longer allows.
    #[serde(default)]
    pub drop: Vec<String>,
    /// What to record now, and what to delete.
    #[serde(default)]
    pub record: Option<RecordAnswer>,
    /// Which feeds each machine sends at full rate, for the order hub.
    #[serde(default)]
    pub warm: Option<crate::hub::WarmSet>,
}

#[derive(Debug, PartialEq, Eq)]
enum Reported {
    /// Recorded, with studio's answer when it could be read.
    Done(Option<ReportAnswer>),
    /// Not recorded, and why.
    Failed(String),
    Replaced,
}

async fn report_feeds(
    client: &reqwest::Client,
    url: &str,
    feeds: &[FeedReport],
    disk: Option<&DiskReport>,
    deleted: Option<&str>,
    clips: &[ClipReport],
) -> Reported {
    // MediaMTX stamps what it records on this machine's clock, so studio
    // hears that clock to name a moment on it. Studio keeps only how far it
    // runs ahead of its own.
    #[allow(clippy::disallowed_methods)]
    let now_ms = chrono::Utc::now().timestamp_millis();
    match client
        .post(url)
        .json(&json!({
            "now_ms": now_ms,
            "feeds": feeds,
            "addresses": own_addresses(),
            "hostname": crate::capture::hostname(),
            "disk": disk,
            "deleted": deleted,
            "clips": clips,
        }))
        .send()
        .await
    {
        Ok(res) if res.status().is_success() => Reported::Done(res.json().await.ok()),
        Ok(res) if res.status() == reqwest::StatusCode::FORBIDDEN => {
            let refusal: Refusal = res.json().await.unwrap_or_default();
            if refusal.code.ends_with("RELAY_REPLACED") {
                Reported::Replaced
            } else {
                warn!("studio refused the report: {}", refusal.code);
                Reported::Failed(format!("the server refuses its reports ({})", refusal.code))
            }
        }
        Ok(res) => {
            warn!("studio answered {} to the report", res.status());
            Reported::Failed(format!("the server refuses its reports ({})", res.status()))
        }
        Err(e) => {
            let why = e.without_url();
            warn!("reporting to studio: {why}");
            Reported::Failed(format!("its reports do not reach the server ({why})"))
        }
    }
}

/// Takes studio's answer to a report into the hub, and says whether
/// on-demand is on. An answer without a set (studio could not tell) changes
/// nothing: the hub keeps its set, so no machine's orders move and the
/// feed paths are not patched.
pub(crate) fn follow_warm(hub: &Hub, warm: Option<crate::hub::WarmSet>) -> bool {
    if let Some(set) = warm {
        hub.set_warm(set);
    }
    hub.warm().is_some_and(|set| set.on)
}

/// What Operations is told of on-demand feeds: how many go at full rate, how
/// many machines hear the hub, and how many do not, which send everything
/// once their wait and spread pass. None while on-demand is off.
pub fn on_demand_line(hub: &Hub) -> Option<String> {
    if !hub.warm().is_some_and(|set| set.on) {
        return None;
    }
    let (full, all) = hub.full_count()?;
    let machines = all / 2;
    let hearing = hub.listening().min(machines);
    let deaf = machines - hearing;
    let deaf = if deaf > 0 {
        format!(", {deaf} off it send everything")
    } else {
        String::new()
    };
    let unkept = match hub.warm().and_then(|set| set.unkept) {
        Some(unkept) if unkept > 0 => {
            format!(", {unkept} send their webcam full until they keep enough of it for replays")
        }
        _ => String::new(),
    };
    let stale = if hub.stale() {
        "; studio's warm set could not be read for a while, so machines fall back to sending everything"
    } else {
        ""
    };
    Some(format!(
        "{full} of {all} feeds full, {hearing} of {machines} machines on the hub{deaf}{unkept}{stale}"
    ))
}

/// Interfaces that are never the lab network: containers and VM bridges.
const VIRTUAL_INTERFACES: [&str; 6] = ["docker", "br-", "veth", "virbr", "cni", "flannel"];

/// The machine's IPv4 addresses that teams and overlays can reach: not
/// loopback, link-local or a container bridge's, sorted.
pub fn lan_addresses(interfaces: Vec<(String, IpAddr)>) -> Vec<String> {
    let mut addresses: Vec<String> = interfaces
        .into_iter()
        .filter(|(name, _)| !VIRTUAL_INTERFACES.iter().any(|v| name.starts_with(v)))
        .filter_map(|(_, ip)| match ip {
            IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() => {
                Some(ip.to_string())
            }
            _ => None,
        })
        .collect();
    addresses.sort();
    addresses.dedup();
    addresses
}

/// This machine's addresses, read again for every report, so a changed
/// lease shows on the setup page.
fn own_addresses() -> Vec<String> {
    match local_ip_address::list_afinet_netifas() {
        Ok(interfaces) => lan_addresses(interfaces),
        Err(e) => {
            warn!("listing this machine's addresses: {e}");
            Vec::new()
        }
    }
}

/// What the relay records, and the delete it is carrying out.
#[derive(Debug, Default)]
struct Recorder {
    /// What MediaMTX was last told: webcams, screens, minutes kept. None
    /// after MediaMTX starts, so it is told again.
    applied: Option<(bool, bool, i64)>,
    disk: Option<DiskReport>,
    /// When the disk was last measured, and the walk running, if any: a
    /// report never waits on it.
    measured: Option<Instant>,
    measuring: Option<tokio::task::JoinHandle<Option<DiskReport>>>,
    /// When the window closes by studio's last answer.
    stop_at: Option<Instant>,
    /// The delete running, by studio's id.
    deleting: Option<(String, tokio::task::JoinHandle<std::io::Result<()>>)>,
    /// A delete done, to report.
    deleted: Option<String>,
    /// The last delete carried out, so a repeated answer is not deleted
    /// twice.
    done: Option<String>,
}

impl Recorder {
    /// Measures the disk every [`DISK_EVERY`], and right after a delete, in
    /// the background: this keeps the last measure and starts the next.
    async fn measure(&mut self, dir: &std::path::Path) {
        let dir = dir.to_path_buf();
        self.measure_with(move || recording::disk(&dir)).await;
    }

    async fn measure_with(&mut self, walk: impl FnOnce() -> Option<DiskReport> + Send + 'static) {
        if let Some((id, handle)) = self.deleting.take_if(|(_, handle)| handle.is_finished()) {
            match handle.await {
                Ok(Ok(())) => {
                    info!("deleted every recording, as staff asked");
                    self.deleted = Some(id.clone());
                    self.done = Some(id);
                }
                Ok(Err(e)) => warn!("deleting the recordings: {e}"),
                Err(e) => warn!("deleting the recordings: {e}"),
            }
            // A walk started before the delete counts what is gone.
            if let Some(walk) = self.measuring.take() {
                walk.abort();
            }
            self.measured = None;
        }
        if let Some(walk) = self.measuring.take_if(|walk| walk.is_finished()) {
            match walk.await {
                Ok(disk) => self.disk = disk,
                Err(e) => warn!("measuring the disk: {e}"),
            }
        }
        if self.measuring.is_some() || self.measured.is_some_and(|at| at.elapsed() < DISK_EVERY) {
            return;
        }
        self.measuring = Some(tokio::task::spawn_blocking(walk));
        self.measured = Some(Instant::now());
    }

    /// What to set once the window has closed by studio's last answer while
    /// something still records: nothing records past it, even when studio
    /// cannot be reached to say so.
    fn past_window(&self, now: Instant) -> Option<(bool, bool, i64)> {
        let (webcams, screens, keep) = self.applied?;
        (self.stop_at.is_some_and(|at| now >= at) && (webcams || screens))
            .then_some((false, false, keep))
    }

    /// Turns recording on or off as studio answers, and starts a delete it
    /// asks for. Nothing records while a delete runs.
    async fn follow(
        &mut self,
        client: &reqwest::Client,
        options: &RelayOptions,
        record: &RecordAnswer,
    ) {
        self.stop_at = Some(Instant::now() + Duration::from_secs(record.stop_in_secs));
        if let Some(id) = &record.delete
            && self.deleting.is_none()
            && self.done.as_ref() != Some(id)
        {
            self.set(
                client,
                options.contest,
                (false, false, record.keep_minutes()),
            )
            .await;
            let dir = options.dir.clone();
            self.deleting = Some((
                id.clone(),
                tokio::task::spawn_blocking(move || recording::delete_all(&dir)),
            ));
        }
        let wanted = if self.deleting.is_some() {
            (false, false, record.keep_minutes())
        } else {
            (record.webcams, record.screens, record.keep_minutes())
        };
        self.set(client, options.contest, wanted).await;
    }

    async fn set(&mut self, client: &reqwest::Client, contest: i32, wanted: (bool, bool, i64)) {
        if self.applied == Some(wanted) {
            return;
        }
        let (webcams, screens, keep_minutes) = wanted;
        let mut ok = true;
        for (kind, on) in [("cam", webcams), ("screen", screens)] {
            let route = recording::patch_route(&recording::path_name(contest, kind));
            match client
                .patch(format!("{MEDIAMTX_API}{route}"))
                .json(&recording::patch_body(on, keep_minutes))
                .send()
                .await
            {
                Ok(res) if res.status().is_success() => {}
                Ok(res) => {
                    warn!(
                        kind,
                        "MediaMTX answered {} to a recording change",
                        res.status()
                    );
                    ok = false;
                }
                Err(e) => {
                    warn!(kind, "changing the recording: {}", e.without_url());
                    ok = false;
                }
            }
        }
        if ok {
            info!(webcams, screens, keep_minutes, "recording set");
            self.applied = Some(wanted);
        }
    }
}

/// Whether a read of a full feed nobody publishes runs [`demand_command`].
/// With on-demand feeds on, a reader of a cold feed waits for it while its
/// machine warms it, rather than being refused, and a feed whose machine is
/// down fails the read after the wait. With them off every feed is full
/// already, so a read of a missing feed is refused at once.
///
/// MediaMTX starts with it off, as its config file says, and a change
/// restarts the feeds' paths, so every feed reconnects once when the switch
/// is turned.
#[derive(Default)]
struct DemandPaths {
    on: bool,
}

/// How long a demanded read waits for its feed to come up.
const DEMAND_WAIT: &str = "4s";
/// How long a demand holds after its last reader leaves.
const DEMAND_CLOSE_AFTER: &str = "10s";

impl DemandPaths {
    /// Whether turning on-demand reads `on` changes the paths.
    fn changes(&self, on: bool) -> bool {
        self.on != on
    }

    async fn set(&mut self, client: &reqwest::Client, contest: i32, demand: &str, on: bool) {
        if !self.changes(on) {
            return;
        }
        let body = demand_patch(demand, on);
        let mut ok = true;
        for kind in ["cam", "screen"] {
            let route = recording::patch_route(&recording::path_name(contest, kind));
            match client
                .patch(format!("{MEDIAMTX_API}{route}"))
                .json(&body)
                .send()
                .await
            {
                Ok(res) if res.status().is_success() => {}
                Ok(res) => {
                    warn!(
                        kind,
                        "MediaMTX answered {} to an on-demand change",
                        res.status()
                    );
                    ok = false;
                }
                Err(e) => {
                    warn!(kind, "changing on-demand reads: {}", e.without_url());
                    ok = false;
                }
            }
        }
        if ok {
            info!(on, "on-demand reads set");
            self.on = on;
        }
    }
}

/// The patch that turns on-demand reads of one path entry on or off.
fn demand_patch(demand: &str, on: bool) -> serde_json::Value {
    serde_json::json!({
        "runOnDemand": if on { demand } else { "" },
        "runOnDemandStartTimeout": DEMAND_WAIT,
        "runOnDemandCloseAfter": DEMAND_CLOSE_AFTER,
    })
}

/// Tells Broccoli the relay is up, as a broadcast source of kind `relay`
/// that Operations watches, degraded while `trouble` keeps it from serving
/// or when studio says too many feeds are down.
/// Its data age is the time since MediaMTX last answered, so a MediaMTX
/// that stopped answering shows as behind.
async fn heartbeat(
    ops: &Operations,
    feeds: Option<&[FeedReport]>,
    answer: Option<&ReportAnswer>,
    trouble: Option<&str>,
    hub: &Hub,
    last_read: Instant,
) {
    let mut showing = match (answer, feeds) {
        _ if trouble.is_some() => trouble.unwrap_or_default().to_string(),
        (Some(answer), _) => format!("{} of {} feeds up", answer.up, answer.expected),
        (None, Some(feeds)) => showing(feeds),
        (None, None) => String::new(),
    };
    if let Some(warm) = on_demand_line(hub) {
        showing.push_str(", ");
        showing.push_str(&warm);
    }
    // Watched by Operations: its silence, or too many feeds down, alerts.
    ops.heartbeat(
        "relay",
        &showing,
        trouble.is_some() || answer.is_some_and(|answer| answer.degraded),
        Some(last_read.elapsed()),
    )
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_feeds_come_from_mediamtx_path_list() {
        let body = r#"{"itemCount":2,"pageCount":1,"items":[
            {"name":"c7/u3/cam","confName":"~^c7/u[1-9][0-9]*/(cam|screen)$",
             "source":{"type":"webRTCSession","id":"x"},"ready":true,
             "readyTime":"2026-12-14T10:00:00Z","tracks":["H264"],
             "bytesReceived":123456,"bytesSent":0,
             "readers":[{"type":"webRTCSession","id":"a"},{"type":"webRTCSession","id":"b"}]},
            {"name":"c7/u4/screen","ready":false,"readers":[],"bytesReceived":0}
        ]}"#;
        let now = "2026-12-14T10:00:42.5Z".parse().unwrap();
        let (feeds, pages) = feeds_of(7, body, now).unwrap();
        assert_eq!(pages, 1);
        assert_eq!(
            feeds,
            vec![
                FeedReport {
                    path: "c7/u3/cam".into(),
                    ready: true,
                    readers: 2,
                    bytes_received: 123456,
                    ready_secs: Some(42.5),
                    source: Some(Source {
                        kind: "webRTCSession".into(),
                        id: "x".into()
                    }),
                },
                FeedReport {
                    path: "c7/u4/screen".into(),
                    ready: false,
                    readers: 0,
                    bytes_received: 0,
                    ready_secs: None,
                    source: None,
                },
            ]
        );
        assert_eq!(
            feeds[0]
                .source
                .as_ref()
                .and_then(Source::kick_path)
                .as_deref(),
            Some("/v3/webrtcsessions/kick/x")
        );
        let rtsp = Source {
            kind: "rtspSession".into(),
            id: "a1".into(),
        };
        assert_eq!(
            rtsp.kick_path().as_deref(),
            Some("/v3/rtspsessions/kick/a1")
        );
        // What studio receives leaves the publisher out.
        let sent = serde_json::to_value(&feeds[0]).unwrap();
        assert!(sent.get("source").is_none(), "{sent}");
        assert_eq!(showing(&feeds), "1 feeds up");
        assert_eq!(showing(&[]), "0 feeds up");
    }

    #[test]
    fn a_feed_mediamtx_dropped_stays_down() {
        let feed = |path: &str, ready: bool| FeedReport {
            path: path.into(),
            ready,
            readers: 0,
            bytes_received: 0,
            ready_secs: None,
            source: None,
        };
        let mut seen = std::collections::BTreeSet::new();
        let first = with_dropped(
            vec![feed("c7/u3/cam", true), feed("c7/u3/screen", true)],
            &mut seen,
        );
        assert_eq!(first.len(), 2);
        // The machine stops sending: MediaMTX lists neither path now.
        let next = with_dropped(Vec::new(), &mut seen);
        assert_eq!(
            next,
            vec![feed("c7/u3/cam", false), feed("c7/u3/screen", false)]
        );
        // Back up, it is listed as MediaMTX lists it, once.
        let back = with_dropped(vec![feed("c7/u3/cam", true)], &mut seen);
        assert_eq!(
            back,
            vec![feed("c7/u3/cam", true), feed("c7/u3/screen", false)]
        );
    }

    #[test]
    fn an_empty_relay_reports_no_feeds() {
        let now = "2026-12-14T10:00:00Z".parse().unwrap();
        let (feeds, _) = feeds_of(7, r#"{"itemCount":0,"pageCount":0,"items":[]}"#, now).unwrap();
        assert!(feeds.is_empty());
        assert!(feeds_of(7, "not json", now).is_err());
    }

    #[test]
    fn only_this_contests_feeds_are_reported() {
        let now = "2026-12-14T10:00:00Z".parse().unwrap();
        let body = r#"{"itemCount":2400,"pageCount":3,"items":[
            {"name":"c7/u3/cam-thumb"},{"name":"c70/u3/cam"},{"name":"c7/x"},
            {"name":"c7/u/cam"},{"name":"c4/u3/cam"},{"name":"probe"}]}"#;
        let (feeds, pages) = feeds_of(7, body, now).unwrap();
        assert_eq!(pages, 3);
        let paths: Vec<_> = feeds.iter().map(|feed| feed.path.as_str()).collect();
        assert_eq!(paths, ["c7/u3/cam-thumb"]);
    }

    #[test]
    fn a_relay_that_cannot_serve_says_why_until_it_has_run_a_while() {
        let start = Instant::now();
        let at = |secs: u64| start + Duration::from_secs(secs);
        let mut trouble = Trouble::default();
        trouble.answered(at(0));
        assert_eq!(trouble.now(), None);
        // MediaMTX exits again and again, up for a moment in between.
        trouble.exited("exit status: 1", at(10));
        trouble.answered(at(12));
        assert!(trouble.now().unwrap().contains("exit status: 1"));
        trouble.exited("exit status: 1", at(20));
        trouble.answered(at(26));
        assert!(trouble.now().is_some());
        trouble.answered(at(20) + STEADY_AFTER);
        assert_eq!(trouble.now(), None);
        // A refused report shows once MediaMTX is well.
        trouble.report = Some("413".into());
        assert_eq!(trouble.now(), Some("413"));
        trouble.occupied();
        assert!(trouble.now().unwrap().contains("another relay"));
    }

    #[tokio::test]
    async fn a_report_never_waits_on_the_disk_walk() {
        let mut recorder = Recorder::default();
        let (release, held) = std::sync::mpsc::channel::<()>();
        let walked = DiskReport {
            free_bytes: 1,
            total_bytes: 2,
            recorded_bytes: 3,
        };
        // The walk is held until released, and measuring returns at once.
        recorder
            .measure_with(move || {
                let _ = held.recv();
                Some(walked)
            })
            .await;
        assert_eq!(recorder.disk, None);
        // Another tick while it runs starts nothing and waits on nothing.
        recorder.measured = None;
        recorder.measure_with(|| panic!("a second walk")).await;
        recorder.measured = Some(Instant::now());
        release.send(()).unwrap();
        while !recorder.measuring.as_ref().unwrap().is_finished() {
            tokio::task::yield_now().await;
        }
        recorder
            .measure_with(|| panic!("a walk before it is due"))
            .await;
        assert_eq!(recorder.disk, Some(walked));
        assert!(recorder.measuring.is_none());
    }

    #[test]
    fn recording_stops_on_its_own_once_the_window_closes() {
        let now = Instant::now();
        let mut recorder = Recorder {
            applied: Some((true, false, 7)),
            stop_at: Some(now + Duration::from_secs(60)),
            ..Recorder::default()
        };
        assert_eq!(recorder.past_window(now), None);
        assert_eq!(
            recorder.past_window(now + Duration::from_secs(60)),
            Some((false, false, 7))
        );
        // Nothing recording, nothing to stop.
        recorder.applied = Some((false, false, 7));
        assert_eq!(recorder.past_window(now + Duration::from_secs(61)), None);
        recorder.applied = None;
        assert_eq!(recorder.past_window(now + Duration::from_secs(61)), None);
    }

    #[test]
    fn the_relay_secret_never_reaches_the_log() {
        assert_eq!(
            redact(
                "ERR [WebRTC] Post \"http://10.0.0.2:3000/api/v1/p/studio/api/plugins/studio/relay/auth?secret=0a1b2c3d\": dial tcp: refused"
            ),
            "ERR [WebRTC] Post \"http://10.0.0.2:3000/api/v1/p/studio/api/plugins/studio/relay/auth?secret=…\": dial tcp: refused"
        );
        assert_eq!(
            redact("a?secret=ab&x=1 b?secret=cd"),
            "a?secret=…&x=1 b?secret=…"
        );
        assert_eq!(redact("secret="), "secret=…");
        assert_eq!(redact("nothing here"), "nothing here");
        assert_eq!(
            redact("GET /get?path=c1/u2/cam&token=f00d&start=x secret=ab"),
            "GET /get?path=c1/u2/cam&token=…&start=x secret=…"
        );
    }

    #[test]
    fn mediamtx_lines_keep_their_level() {
        let level = |line| mediamtx_level(line);
        assert_eq!(
            level("2026/12/14 23:25:10 WAR [WebRTC] x"),
            Some(Level::WARN)
        );
        assert_eq!(
            level("2026/12/14 23:25:10 ERR [RTSP] x"),
            Some(Level::ERROR)
        );
        assert_eq!(level("2026/12/14 23:25:10 INF [API] x"), Some(Level::INFO));
        assert_eq!(level("panic: boom"), None);
    }

    #[test]
    fn a_config_fetch_is_retried_sooner_at_first_then_every_ten_seconds() {
        let waits: Vec<_> = (0..6).map(retry_delay).map(|d| d.as_secs()).collect();
        assert_eq!(waits, [1, 2, 5, 10, 10, 10]);
    }

    #[test]
    fn the_relay_reports_only_its_lab_addresses() {
        let interfaces = vec![
            ("lo".to_string(), IpAddr::from([127, 0, 0, 1])),
            ("eth0".to_string(), IpAddr::from([10, 0, 0, 5])),
            ("docker0".to_string(), IpAddr::from([172, 17, 0, 1])),
            ("wlan0".to_string(), IpAddr::from([169, 254, 3, 4])),
            ("eth1".to_string(), IpAddr::from([192, 168, 1, 9])),
            ("eth0".to_string(), "fe80::1".parse().unwrap()),
        ];
        assert_eq!(lan_addresses(interfaces), ["10.0.0.5", "192.168.1.9"]);
    }

    #[test]
    fn the_instance_id_is_kept_across_restarts() {
        let dir =
            std::env::temp_dir().join(format!("broccoli-feeds-instance-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let first = instance_id(&dir).unwrap();
        assert_eq!(first.len(), 32);
        assert_eq!(instance_id(&dir).unwrap(), first);
        std::fs::write(dir.join("instance"), "not an id").unwrap();
        let fresh = instance_id(&dir).unwrap();
        assert_ne!(fresh, first);
        assert_eq!(instance_id(&dir).unwrap(), fresh);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_missing_feed_waits_for_its_machine_only_with_on_demand_on() {
        let on = demand_patch("/opt/broccoli-feeds relay demand --port 8890", true);
        assert_eq!(
            on["runOnDemand"],
            "/opt/broccoli-feeds relay demand --port 8890"
        );
        assert_eq!(on["runOnDemandStartTimeout"], "4s");
        let off = demand_patch("/opt/broccoli-feeds relay demand --port 8890", false);
        assert_eq!(off["runOnDemand"], "");
    }

    fn warm_set(on: bool, version: i64, cam: bool) -> crate::hub::WarmSet {
        crate::hub::WarmSet {
            version,
            on,
            teams: Vec::new(),
            machines: vec![crate::hub::Machine {
                secret_hash: crate::hub::hash_of("s3cret"),
                user_id: 4,
                full: crate::hub::Full { cam, screen: false },
            }],
            clips: Vec::new(),
            unkept: None,
        }
    }

    #[test]
    fn a_failed_read_between_two_on_sets_moves_no_orders_and_patches_nothing() {
        let hub = Hub::new(7);
        let paths = DemandPaths { on: true };
        let orders = || hub.orders_for(&crate::hub::hash_of("s3cret"));
        assert!(follow_warm(&hub, Some(warm_set(true, 4, true))));
        let before = orders();
        // Studio could not tell: no set in the answer.
        let on = follow_warm(&hub, None);
        assert!(on && !paths.changes(on));
        assert_eq!(orders(), before);
        assert!(follow_warm(&hub, Some(warm_set(true, 5, true))));
        assert_eq!(orders(), before);
    }

    /// Turning the switch off is deliberate: every machine is ordered full
    /// at once, with no spread, and the feed paths are patched, which
    /// restarts them; every feed blinks once, as when it is turned on.
    #[test]
    fn a_real_off_orders_everything_full_at_once_and_patches_the_paths() {
        let hub = Hub::new(7);
        let paths = DemandPaths { on: true };
        assert!(follow_warm(&hub, Some(warm_set(true, 4, false))));
        let on = follow_warm(&hub, Some(warm_set(false, 0, false)));
        assert!(!on && paths.changes(on));
        let orders = hub.orders_for(&crate::hub::hash_of("s3cret")).unwrap();
        assert!(!orders.on && orders.cam && orders.screen);
    }

    #[test]
    fn operations_counts_the_full_feeds_and_the_machines_off_the_hub() {
        let hub = Hub::new(7);
        assert_eq!(on_demand_line(&hub), None);
        follow_warm(&hub, Some(warm_set(false, 0, false)));
        assert_eq!(on_demand_line(&hub), None, "off says nothing");
        follow_warm(&hub, Some(warm_set(true, 1, true)));
        assert_eq!(
            on_demand_line(&hub).unwrap(),
            "1 of 2 feeds full, 0 of 1 machines on the hub, 1 off it send everything"
        );
        let mut set = warm_set(true, 2, true);
        set.unkept = Some(1);
        follow_warm(&hub, Some(set));
        let line = on_demand_line(&hub).unwrap();
        assert!(line.contains(", 1 send their webcam full until"), "{line}");
    }
}
