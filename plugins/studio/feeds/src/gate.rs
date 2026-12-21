//! On-demand feeds on the capture agent: the full feed goes to the relay
//! only while studio says it may be shown soon.
//!
//! With on-demand on, the feed's ffmpeg still encodes the full feed, but
//! sends it as MPEG-TS over a loopback TCP stream to the agent (a stream
//! socket, so a busy machine running ffmpeg at the lowest priority loses
//! nothing), while its small copy goes to the relay as before. The agent
//! keeps the latest group of pictures, everything since the last keyframe.
//! When the feed warms, it starts a publisher, `ffmpeg -c copy` from its
//! standard input to the relay, and gives it the kept group first, so the
//! publisher's probe ends at once and the relay has the feed within a few
//! hundred milliseconds. When the feed cools it stops the publisher.
//!
//! The agent hears which feeds are warm from the relay's order hub
//! ([`crate::hub`]) with a long poll. When the hub cannot be heard for
//! [`FALLBACK_AFTER`] plus a random spread of up to [`SPREAD`], the agent
//! sends every feed full, and when the hub answers again it waits a new
//! spread before it lets a feed cool: a relay restart never moves every
//! machine at once.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::hub::Orders;

/// How long the hub may go unheard before the agent sends everything,
/// before the spread.
pub const FALLBACK_AFTER: Duration = Duration::from_secs(5);

/// The most random wait added to [`FALLBACK_AFTER`], and before cooling
/// again once the hub answers.
pub const SPREAD: Duration = Duration::from_secs(30);

/// What a hub not heard since the agent started says.
pub const NOT_ANSWERED: &str = "not answered yet";

/// What an agent that falls back says in its beat: the hub it asks, and
/// why its last poll failed; none once the hub answers again and the agent
/// waits its spread before it goes back.
pub fn fallback_why(hub: &str, error: Option<&str>) -> String {
    match error {
        Some(error) => format!(
            "the relay's order hub at {hub} cannot be reached ({error}); every feed goes at full rate"
        ),
        None => format!(
            "the relay's order hub at {hub} answers again; every feed stays at full rate \
             until this machine's turn to go back"
        ),
    }
}

/// One MPEG-TS packet's size.
const PACKET: usize = 188;

/// The most kept of one group of pictures: past it the group is dropped
/// and the next keyframe starts a new one.
const KEPT_MAX: usize = 8 * 1024 * 1024 / PACKET;

/// How many packets may wait for a publisher that has not taken them: past
/// it the publisher is behind, and is stopped and started afresh.
const QUEUE_MAX: usize = 4096;

/// The wait before a publisher that stopped on its own starts again.
const REPUBLISH_AFTER: Duration = Duration::from_millis(500);

/// The PID of an MPEG-TS packet.
fn pid(packet: &[u8]) -> u16 {
    (u16::from(packet[1] & 0x1f) << 8) | u16::from(packet[2])
}

/// Whether the packet starts a payload unit.
fn unit_start(packet: &[u8]) -> bool {
    packet[1] & 0x40 != 0
}

/// Whether the packet's adaptation field marks a random access point: the
/// first packet of a keyframe, as ffmpeg's muxer writes it.
fn random_access(packet: &[u8]) -> bool {
    let has_field = packet[3] & 0x20 != 0;
    has_field && packet[4] > 0 && packet[5] & 0x40 != 0
}

/// The PMT's PID from a PAT packet, for its first program.
fn pmt_pid(packet: &[u8]) -> Option<u16> {
    if !unit_start(packet) {
        return None;
    }
    let mut at = 4;
    if packet[3] & 0x20 != 0 {
        at += 1 + usize::from(packet[4]);
    }
    at += 1 + usize::from(*packet.get(at)?);
    // table id, section length, ts id, version, section numbers: 8 bytes.
    let program = at + 8;
    let entry = packet.get(program..program + 4)?;
    let number = (u16::from(entry[0]) << 8) | u16::from(entry[1]);
    (number != 0).then(|| (u16::from(entry[2] & 0x1f) << 8) | u16::from(entry[3]))
}

/// The latest group of pictures of one feed, with the tables a reader needs
/// to start from it.
#[derive(Default)]
pub struct Kept {
    pat: Option<Vec<u8>>,
    pmt_pid: Option<u16>,
    pmt: Option<Vec<u8>>,
    group: Vec<u8>,
    /// A keyframe has been seen, so `group` starts with one.
    keyed: bool,
}

impl Kept {
    /// Takes one packet: tables are kept apart; a keyframe starts a new
    /// group; anything else joins the group.
    pub fn push(&mut self, packet: &[u8]) {
        match pid(packet) {
            0 => {
                if let Some(pmt) = pmt_pid(packet) {
                    self.pmt_pid = Some(pmt);
                }
                self.pat = Some(packet.to_vec());
                return;
            }
            p if Some(p) == self.pmt_pid => {
                self.pmt = Some(packet.to_vec());
                return;
            }
            _ => {}
        }
        if random_access(packet) {
            self.group.clear();
            self.keyed = true;
        }
        if !self.keyed {
            return;
        }
        if self.group.len() / PACKET >= KEPT_MAX {
            self.group.clear();
            self.keyed = false;
            return;
        }
        self.group.extend_from_slice(packet);
    }

    /// What a new publisher starts with: the tables, then the group from its
    /// keyframe. None until a keyframe and both tables came.
    pub fn start(&self) -> Option<Vec<u8>> {
        if !self.keyed {
            return None;
        }
        let mut out = Vec::with_capacity(self.group.len() + 2 * PACKET);
        out.extend_from_slice(self.pat.as_deref()?);
        out.extend_from_slice(self.pmt.as_deref()?);
        out.extend_from_slice(&self.group);
        Some(out)
    }
}

/// Whether the agent follows on-demand orders now, or sends everything
/// because the hub went unheard, with the spread that keeps machines from
/// moving together.
#[derive(Debug, Clone)]
pub struct Fallback {
    spread: Duration,
    /// When the hub was first unheard in the current run of failures.
    failing_since: Option<Instant>,
    /// When the hub last answered after a fallback: cooling waits a spread.
    back_since: Option<Instant>,
    falling: bool,
}

impl Fallback {
    /// A fallback whose waits add `spread`, drawn once per machine, so the
    /// same machine waits the same each time and machines differ.
    pub fn new(spread: Duration) -> Self {
        Self {
            spread,
            failing_since: None,
            back_since: None,
            falling: false,
        }
    }

    /// The hub answered at `now`.
    pub fn heard(&mut self, now: Instant) {
        self.failing_since = None;
        if self.falling && self.back_since.is_none() {
            self.back_since = Some(now);
        }
    }

    /// A poll of the hub failed at `now`.
    pub fn failed(&mut self, now: Instant) {
        self.back_since = None;
        self.failing_since.get_or_insert(now);
    }

    /// Whether every feed goes full at `now`: the hub unheard for
    /// [`FALLBACK_AFTER`] and the spread, or heard again for less than both.
    pub fn sends_everything(&mut self, now: Instant) -> bool {
        let wait = FALLBACK_AFTER + self.spread;
        if let Some(since) = self.failing_since
            && now.saturating_duration_since(since) >= wait
        {
            self.falling = true;
        }
        if let Some(back) = self.back_since
            && now.saturating_duration_since(back) >= wait
        {
            self.falling = false;
            self.back_since = None;
        }
        self.falling
    }
}

/// What the hub client shares with the feeds: which go full now, and how
/// the hub stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Heard {
    pub cam: bool,
    pub screen: bool,
    /// The last poll was answered.
    pub held: bool,
    /// The agent sends everything: the hub is unheard.
    pub fallback: bool,
}

/// Polls the hub at `hub` with the machine's `secret` until `stop`, and
/// keeps on `out` what each feed should do. Everything goes full until the
/// hub first answers.
pub async fn follow_hub(
    hub: String,
    secret: String,
    spread: Duration,
    out: watch::Sender<Heard>,
    error: Arc<std::sync::Mutex<Option<String>>>,
    stop: CancellationToken,
) {
    let note = |why: Option<String>| {
        if let Ok(mut held) = error.lock() {
            *held = why;
        }
    };
    note(Some(NOT_ANSWERED.to_string()));
    let client = match reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(3))
        .timeout(crate::hub::HOLD + Duration::from_secs(5))
        .build()
    {
        Ok(client) => client,
        Err(e) => {
            warn!("the hub's client: {e}");
            return;
        }
    };
    let url = format!("{}/orders", hub.trim_end_matches('/'));
    let mut fallback = Fallback::new(spread);
    // Until the hub first answers the agent sends everything, and says so
    // in its beat. A first answer is followed at once: a machine that just
    // started has nothing full up yet, so following it moves nothing.
    fallback.failed(Instant::now() - FALLBACK_AFTER - spread);
    let mut since: Option<u64> = None;
    let mut last: Option<Orders> = None;
    let mut failures = 0u32;
    loop {
        let mut ask = client.get(&url).bearer_auth(&secret);
        if let Some(since) = since {
            ask = ask.query(&[("since", since)]);
        }
        let answered = tokio::select! {
            () = stop.cancelled() => return,
            answered = ask.send() => answered,
        };
        let now = Instant::now();
        match answered {
            Ok(res) if res.status().is_success() => match res.json::<Orders>().await {
                Ok(orders) => {
                    failures = 0;
                    note(None);
                    fallback.heard(now);
                    since = Some(orders.version);
                    last = Some(orders);
                }
                Err(e) => {
                    let e = e.without_url();
                    warn!("reading the hub's orders: {e}");
                    note(Some(format!("unreadable orders: {e}")));
                    fallback.failed(now);
                    failures += 1;
                }
            },
            Ok(res) => {
                warn!("the order hub answered {}", res.status());
                note(Some(format!("it answered {}", res.status())));
                fallback.failed(now);
                failures += 1;
            }
            Err(e) => {
                let e = e.without_url();
                warn!("reaching the order hub: {e}");
                note(Some(e.to_string()));
                fallback.failed(now);
                failures += 1;
            }
        }
        let everything = fallback.sends_everything(now);
        // A failed poll keeps the last orders until the fallback says to
        // send everything.
        let heard = match last.filter(|_| !everything) {
            Some(orders) => Heard {
                cam: orders.cam,
                screen: orders.screen,
                held: failures == 0,
                fallback: false,
            },
            None => Heard {
                cam: true,
                screen: true,
                held: failures == 0,
                fallback: everything,
            },
        };
        out.send_if_modified(|was| {
            let changed = *was != heard;
            *was = heard;
            changed
        });
        if failures > 0 {
            // A failed poll is tried again soon, but not in a tight loop;
            // the fallback's own clock decides when everything goes full.
            let wait = Duration::from_millis(500 * u64::from(failures.min(4)));
            tokio::select! {
                () = stop.cancelled() => return,
                () = tokio::time::sleep(wait) => {}
            }
        }
    }
}

/// One feed's gate: the loopback socket its ffmpeg sends the full feed to,
/// and the publisher that passes it to the relay while it is warm.
pub struct Gate {
    port: u16,
    stop: CancellationToken,
}

impl Gate {
    /// Opens the gate's socket and runs it until dropped: `full` says when
    /// to publish, `target` where (the relay address with the latest
    /// publish token).
    pub async fn open(
        ffmpeg: PathBuf,
        name: &'static str,
        full: watch::Receiver<Heard>,
        pick: fn(&Heard) -> bool,
        target: watch::Receiver<Option<String>>,
        error: Arc<std::sync::Mutex<Option<String>>>,
    ) -> anyhow::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        let stop = CancellationToken::new();
        let lane = Lane {
            ffmpeg,
            name,
            full,
            pick,
            target,
            error,
        };
        tokio::spawn(run(listener, lane, stop.clone()));
        Ok(Self { port, stop })
    }

    /// Where the feed's ffmpeg sends the full feed.
    pub fn url(&self) -> String {
        format!("tcp://127.0.0.1:{}", self.port)
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// A running publisher and the queue that feeds it.
struct Publisher {
    child: Child,
    queue: mpsc::Sender<Vec<u8>>,
}

/// Starts a publisher of MPEG-TS on its standard input to `url`.
fn publish(ffmpeg: &Path, url: &str, first: Vec<u8>) -> anyhow::Result<Publisher> {
    let mut command = Command::new(ffmpeg);
    command
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-fflags",
            "nobuffer",
            "-probesize",
            "32768",
            "-analyzeduration",
            "0",
            "-f",
            "mpegts",
            "-i",
            "pipe:0",
            "-map",
            "0:v",
            "-c",
            "copy",
            "-f",
            "rtsp",
            "-rtsp_transport",
            "tcp",
            url,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = command.spawn()?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| anyhow::anyhow!("the publisher has no input"))?;
    let (queue, mut packets) = mpsc::channel::<Vec<u8>>(QUEUE_MAX);
    tokio::spawn(async move {
        if stdin.write_all(&first).await.is_err() {
            return;
        }
        while let Some(chunk) = packets.recv().await {
            if stdin.write_all(&chunk).await.is_err() {
                return;
            }
        }
        // The queue closed: the feed cooled. Closing the input lets the
        // publisher end its session with the relay.
        let _ = stdin.shutdown().await;
    });
    Ok(Publisher { child, queue })
}

impl Publisher {
    /// Ends the publisher: its input closes so it says goodbye to the
    /// relay, and it is killed if it lingers.
    fn end(self) {
        let Publisher { mut child, queue } = self;
        drop(queue);
        tokio::spawn(async move {
            if tokio::time::timeout(Duration::from_secs(2), child.wait())
                .await
                .is_err()
            {
                let _ = child.kill().await;
            }
        });
    }

    fn exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }
}

/// What a gate passes on, and where its word comes from.
struct Lane {
    ffmpeg: PathBuf,
    name: &'static str,
    full: watch::Receiver<Heard>,
    pick: fn(&Heard) -> bool,
    target: watch::Receiver<Option<String>>,
    error: Arc<std::sync::Mutex<Option<String>>>,
}

async fn run(listener: TcpListener, lane: Lane, stop: CancellationToken) {
    let Lane {
        ffmpeg,
        name,
        mut full,
        pick,
        target,
        error,
    } = lane;
    loop {
        let accepted = tokio::select! {
            () = stop.cancelled() => return,
            accepted = listener.accept() => accepted,
        };
        let Ok((mut socket, _)) = accepted else {
            continue;
        };
        let mut kept = Kept::default();
        let mut publisher: Option<Publisher> = None;
        let mut republish_at = Instant::now();
        let mut buffer = vec![0u8; PACKET * 64];
        let mut pending: Vec<u8> = Vec::new();
        loop {
            let read = tokio::select! {
                () = stop.cancelled() => {
                    if let Some(p) = publisher.take() { p.end(); }
                    return;
                }
                changed = full.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    if !pick(&full.borrow()) && let Some(p) = publisher.take() {
                        info!(feed = name, "the feed cooled; sending only its small copy");
                        p.end();
                    }
                    continue;
                }
                read = socket.read(&mut buffer) => read,
            };
            let n = match read {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            pending.extend_from_slice(&buffer[..n]);
            let whole = pending.len() / PACKET * PACKET;
            let chunk: Vec<u8> = pending.drain(..whole).collect();
            let (packets, _) = chunk.as_chunks::<PACKET>();
            for packet in packets {
                if packet[0] != 0x47 {
                    continue;
                }
                kept.push(packet);
            }
            // A publisher that stopped on its own (the relay dropped it, a
            // token it no longer takes) is started again shortly.
            if publisher.as_mut().is_some_and(Publisher::exited) {
                publisher = None;
                republish_at = Instant::now() + REPUBLISH_AFTER;
            }
            if let Some(p) = &publisher {
                if p.queue.try_send(chunk).is_err() {
                    warn!(feed = name, "the publisher fell behind; starting it afresh");
                    if let Some(p) = publisher.take() {
                        p.end();
                    }
                }
                continue;
            }
            if !pick(&full.borrow()) || Instant::now() < republish_at {
                continue;
            }
            let (Some(url), Some(first)) = (target.borrow().clone(), kept.start()) else {
                continue;
            };
            match publish(&ffmpeg, &url, first) {
                Ok(p) => {
                    info!(feed = name, "the feed warmed; sending it at full rate");
                    publisher = Some(p);
                }
                Err(e) => {
                    if let Ok(mut slot) = error.lock() {
                        *slot = Some(format!("starting the {name} publisher: {e}"));
                    }
                    republish_at = Instant::now() + REPUBLISH_AFTER;
                }
            }
        }
        if let Some(p) = publisher.take() {
            p.end();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A TS packet on `pid`, starting a unit, with a random access mark
    /// when `key`.
    fn packet(pid: u16, key: bool, fill: u8) -> Vec<u8> {
        let mut p = vec![fill; PACKET];
        p[0] = 0x47;
        p[1] = 0x40 | ((pid >> 8) as u8 & 0x1f);
        p[2] = pid as u8;
        if key {
            p[3] = 0x30;
            p[4] = 7;
            p[5] = 0x40;
        } else {
            p[3] = 0x10;
        }
        p
    }

    fn pat(pmt: u16) -> Vec<u8> {
        let mut p = vec![0xff; PACKET];
        p[..5].copy_from_slice(&[0x47, 0x40, 0x00, 0x10, 0x00]);
        // table 0, length, ts id 1, version, sections, program 1 -> pmt.
        p[5..13].copy_from_slice(&[0x00, 0xb0, 0x0d, 0x00, 0x01, 0xc1, 0x00, 0x00]);
        p[13..17].copy_from_slice(&[0x00, 0x01, 0xe0 | (pmt >> 8) as u8, pmt as u8]);
        p
    }

    #[test]
    fn the_pat_names_the_pmt() {
        assert_eq!(pmt_pid(&pat(0x1000)), Some(0x1000));
    }

    #[test]
    fn a_publisher_starts_from_the_tables_and_the_last_keyframe() {
        let mut kept = Kept::default();
        // Nothing to start from before a keyframe and the tables.
        kept.push(&packet(0x100, false, 1));
        assert!(kept.start().is_none());
        kept.push(&pat(0x1000));
        kept.push(&packet(0x1000, false, 9));
        kept.push(&packet(0x100, true, 2));
        kept.push(&packet(0x100, false, 3));
        let start = kept.start().unwrap();
        assert_eq!(start.len(), 4 * PACKET);
        assert_eq!(pid(&start[..PACKET]), 0);
        assert_eq!(pid(&start[PACKET..]), 0x1000);
        assert!(random_access(&start[2 * PACKET..]));
        // A new keyframe starts a new group.
        kept.push(&packet(0x100, true, 4));
        assert_eq!(kept.start().unwrap().len(), 3 * PACKET);
    }

    #[test]
    fn an_unheard_hub_sends_everything_only_after_the_wait_and_the_spread() {
        let spread = Duration::from_secs(12);
        let mut fallback = Fallback::new(spread);
        let t0 = Instant::now();
        fallback.heard(t0);
        assert!(!fallback.sends_everything(t0));
        fallback.failed(t0);
        fallback.failed(t0 + Duration::from_secs(3));
        assert!(!fallback.sends_everything(t0 + Duration::from_secs(16)));
        assert!(fallback.sends_everything(t0 + Duration::from_secs(17)));
        // Heard again: everything stays full for the wait and the spread,
        // so the machines go back one by one.
        let back = t0 + Duration::from_secs(40);
        fallback.heard(back);
        assert!(fallback.sends_everything(back + Duration::from_secs(16)));
        assert!(!fallback.sends_everything(back + Duration::from_secs(17)));
    }

    #[test]
    fn machines_fall_back_and_return_each_at_its_own_moment() {
        // A relay restart: every machine loses the hub at once and hears it
        // again at once, but each moves after its own spread, both ways.
        let t0 = Instant::now();
        let mut machines: Vec<Fallback> = [0u64, 10, 20, 30]
            .into_iter()
            .map(|secs| Fallback::new(Duration::from_secs(secs)))
            .collect();
        for m in &mut machines {
            m.heard(t0);
            m.failed(t0);
        }
        let full_at = |machines: &mut Vec<Fallback>, secs: u64| -> usize {
            let at = t0 + Duration::from_secs(secs);
            machines
                .iter_mut()
                .map(|m| m.sends_everything(at))
                .filter(|full| *full)
                .count()
        };
        assert_eq!(full_at(&mut machines, 4), 0);
        assert_eq!(full_at(&mut machines, 5), 1);
        assert_eq!(full_at(&mut machines, 15), 2);
        assert_eq!(full_at(&mut machines, 25), 3);
        assert_eq!(full_at(&mut machines, 35), 4);
        let back = t0 + Duration::from_secs(60);
        for m in &mut machines {
            m.heard(back);
        }
        assert_eq!(full_at(&mut machines, 64), 4);
        assert_eq!(full_at(&mut machines, 65), 3);
        assert_eq!(full_at(&mut machines, 75), 2);
        assert_eq!(full_at(&mut machines, 85), 1);
        assert_eq!(full_at(&mut machines, 95), 0);
    }

    #[test]
    fn a_fallback_names_the_hub_and_why() {
        let why = fallback_why("http://10.0.0.5:8890", Some("connection refused"));
        assert!(why.contains("http://10.0.0.5:8890"), "{why}");
        assert!(why.contains("connection refused"), "{why}");
        assert!(fallback_why("http://10.0.0.5:8890", None).contains("answers again"));
    }

    #[test]
    fn a_blip_shorter_than_the_wait_changes_nothing() {
        let mut fallback = Fallback::new(Duration::ZERO);
        let t0 = Instant::now();
        fallback.failed(t0);
        assert!(!fallback.sends_everything(t0 + Duration::from_secs(4)));
        fallback.heard(t0 + Duration::from_secs(4));
        assert!(!fallback.sends_everything(t0 + Duration::from_secs(60)));
    }
}
