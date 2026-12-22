//! Replays from the team's own machine: the capture agent keeps the last
//! [`KEEP`] of the webcam's full feed in memory, and sends the relay the
//! few seconds a replay shows when studio orders them.
//!
//! With on-demand feeds the webcam reaches the relay at full rate only while
//! it may be shown soon, so the relay's own recording misses most verdicts.
//! The full feed always reaches the agent's gate ([`crate::gate`]), which
//! hands each packet here. Nothing is encoded again and nothing is written
//! to the machine's disk: the footage goes with the agent, or as soon as
//! studio stops asking for it.
//!
//! Studio names a clip in server time. The agent never compares its wall
//! clock with the server's: each beat's answer carries the server's time,
//! which [`ServerClock`] ties to this machine's monotonic clock, and a
//! frame's moment is the monotonic time it reached the agent, less the
//! little it takes to get there.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::{Notify, watch};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::gate::{Heard, KEPT_MAX, PACKET, Tables, random_access, unit_start};
use crate::hub::ClipOrder;

/// How much webcam the agent keeps: a replay is offered for two minutes
/// after its verdict and shows it from 3 s before, and a minute covers the
/// beat that tells studio the buffer reaches back that far.
pub const KEEP: Duration = Duration::from_secs(180);

/// The most bytes kept, whatever the webcam sends: twice what [`KEEP`]
/// takes at the webcam's 1 Mbps.
const KEEP_BYTES: usize = 48 * 1024 * 1024;

/// A jump between two frames longer than this breaks the footage: a clip
/// never plays across it.
const BREAK_US: i64 = 1_000_000;

/// A webcam that has sent nothing for this long is not being kept.
const FRESH: Duration = Duration::from_secs(2);

/// How long after it was filmed a frame reaches the agent on an idle
/// machine: ffmpeg holds it until the next one, a thirtieth of a second, and
/// the rest is encoding and the way here.
const BEHIND: Duration = Duration::from_millis(80);

/// How long past a clip's end the agent waits for its last frame.
const LATE: Duration = Duration::from_secs(3);

/// The wait before a clip the relay did not take is sent again.
const RESEND: Duration = Duration::from_secs(1);

/// The most time one upload takes.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(5);

/// How many beats' readings of the server's clock are kept, about five
/// minutes of them: the closest is used, and older ones have drifted.
const READINGS: usize = 30;

/// One reading of the server's clock: its time, tied to the middle of the
/// round trip that brought it.
#[derive(Debug, Clone, Copy)]
struct Reading {
    at: Instant,
    round_trip: Duration,
    server_ms: i64,
}

/// The server's clock as this machine knows it, from the beats' answers.
#[derive(Debug, Default)]
pub struct ServerClock {
    readings: VecDeque<Reading>,
}

impl ServerClock {
    /// Takes the server time `server_ms` from an answer to a request sent
    /// at `sent` and answered at `answered`.
    pub fn hear(&mut self, sent: Instant, answered: Instant, server_ms: i64) {
        let round_trip = answered.saturating_duration_since(sent);
        if self.readings.len() == READINGS {
            self.readings.pop_front();
        }
        self.readings.push_back(Reading {
            at: sent + round_trip / 2,
            round_trip,
            server_ms,
        });
    }

    /// When the server's clock shows `server_ms`, on this machine's
    /// monotonic clock, by the reading with the shortest round trip. None
    /// before the first reading, or for a moment before the machine started.
    pub fn at(&self, server_ms: i64) -> Option<Instant> {
        let best = self.readings.iter().min_by_key(|r| r.round_trip)?;
        let apart = Duration::from_millis(server_ms.abs_diff(best.server_ms));
        if server_ms >= best.server_ms {
            best.at.checked_add(apart)
        } else {
            best.at.checked_sub(apart)
        }
    }
}

/// The presentation time a packet that starts a picture carries, in 90 kHz
/// ticks of 33 bits.
fn pts(packet: &[u8]) -> Option<i64> {
    if !unit_start(packet) || packet[3] & 0x10 == 0 {
        return None;
    }
    let mut at = 4;
    if packet[3] & 0x20 != 0 {
        at += 1 + usize::from(packet[4]);
    }
    let pes = packet.get(at..at + 14)?;
    if pes[..3] != [0, 0, 1] || pes[3] & 0xf0 != 0xe0 || pes[7] & 0x80 == 0 {
        return None;
    }
    let b = |i: usize| i64::from(pes[i]);
    Some(((b(9) >> 1) & 7) << 30 | b(10) << 22 | (b(11) >> 1) << 15 | b(12) << 7 | b(13) >> 1)
}

/// Packets from one keyframe to the next.
struct Group {
    /// The unbroken stretch of footage it belongs to.
    run: u64,
    /// Its first and last frames' times, in microseconds of its run's own
    /// timeline.
    first_us: i64,
    last_us: i64,
    /// How far its keyframe's arrival, in microseconds since the buffer was
    /// made, is ahead of its time in the run.
    lead_us: i64,
    packets: Vec<u8>,
}

/// Footage cut from the buffer.
#[derive(Debug, PartialEq, Eq)]
pub enum Cut {
    /// MPEG-TS from the keyframe at or before the clip's start, and how much
    /// of it comes before that start.
    Ready { ts: Vec<u8>, skip: Duration },
    /// The end has not been captured yet.
    Wait,
    /// No unbroken stretch holds all of it.
    Missing,
}

/// The last [`KEEP`] of the webcam, by groups of pictures.
///
/// A group arrives a little after it was captured, by an amount that varies
/// with the machine's load, so a run's frames are placed by the group that
/// arrived soonest after its own time.
pub struct Buffer {
    made: Instant,
    tables: Tables,
    groups: VecDeque<Group>,
    bytes: usize,
    run: u64,
    /// The last frame's 33-bit time and its time in the run; none until the
    /// run's first keyframe.
    last: Option<(i64, i64)>,
    pushed: Option<Instant>,
}

impl Buffer {
    pub fn new(now: Instant) -> Self {
        Self {
            made: now,
            tables: Tables::default(),
            groups: VecDeque::new(),
            bytes: 0,
            run: 0,
            last: None,
            pushed: None,
        }
    }

    /// The feed's ffmpeg started again: its timeline starts over, and what
    /// is kept does not join what comes.
    pub fn broken(&mut self) {
        self.run += 1;
        self.last = None;
        self.tables = Tables::default();
    }

    /// Takes one packet filmed at `now`, or a little before.
    pub fn push(&mut self, packet: &[u8], now: Instant) {
        if self.tables.take(packet) {
            return;
        }
        let key = random_access(packet);
        if let Some(raw) = pts(packet) {
            let time = match self.last {
                Some((last_raw, last_us)) => {
                    // The 33-bit clock wraps after 26 hours.
                    let ticks = (raw - last_raw + (1 << 32)).rem_euclid(1 << 33) - (1 << 32);
                    let step = ticks * 100 / 9;
                    if !(0..=BREAK_US).contains(&step) {
                        self.run += 1;
                    }
                    last_us + step
                }
                None if key => 0,
                None => return,
            };
            self.last = Some((raw, time));
            self.pushed = Some(now);
            if key {
                let arrived = now.saturating_duration_since(self.made).as_micros() as i64;
                // A finished group holds what it needs and no more, so the
                // bytes counted are the memory taken.
                if let Some(done) = self.groups.back_mut() {
                    done.packets.shrink_to_fit();
                }
                self.groups.push_back(Group {
                    run: self.run,
                    first_us: time,
                    last_us: time,
                    lead_us: arrived - time,
                    packets: Vec::new(),
                });
            } else if let Some(group) = self.groups.back_mut() {
                // Frames after a break belong to no group until a keyframe.
                if group.run != self.run {
                    return;
                }
                group.last_us = time;
            }
        }
        if let Some(group) = self.groups.back_mut()
            && group.run == self.run
        {
            if group.packets.len() / PACKET >= KEPT_MAX {
                // No keyframe for this long: the group is dropped, and the
                // footage breaks until the next one.
                self.bytes -= group.packets.len();
                self.groups.pop_back();
                self.run += 1;
                self.last = None;
                return;
            }
            group.packets.extend_from_slice(packet);
            self.bytes += packet.len();
        }
        while self.groups.len() > 1
            && (self.bytes > KEEP_BYTES
                || self
                    .arrived(&self.groups[1])
                    .is_some_and(|at| now.saturating_duration_since(at) > KEEP))
        {
            if let Some(old) = self.groups.pop_front() {
                self.bytes -= old.packets.len();
            }
        }
    }

    fn arrived(&self, group: &Group) -> Option<Instant> {
        let us = u64::try_from(group.first_us + group.lead_us).ok()?;
        self.made.checked_add(Duration::from_micros(us))
    }

    /// The least lead of run `run`'s groups: its timeline's place on this
    /// machine's clock.
    fn lead(&self, run: u64) -> Option<i64> {
        self.groups
            .iter()
            .filter(|g| g.run == run)
            .map(|g| g.lead_us)
            .min()
    }

    /// How far back unbroken footage reaches at `now`; none while no frames
    /// come.
    pub fn reaches_back(&self, now: Instant) -> Option<Duration> {
        self.pushed
            .filter(|at| now.saturating_duration_since(*at) <= FRESH)?;
        let first = self.groups.iter().find(|g| g.run == self.run)?;
        Some(now.saturating_duration_since(self.arrived(first)?))
    }

    /// The footage from `from` to `to`.
    pub fn cut(&self, from: Instant, to: Instant) -> Cut {
        let since = |at: Instant| -> i64 {
            at.checked_duration_since(self.made)
                .map_or(-1, |d| d.as_micros() as i64)
        };
        let (from, to) = (since(from), since(to));
        // The newest run that began by the clip's start holds it, or none.
        let Some((run, lead)) = self.groups.iter().rev().find_map(|g| {
            let lead = self.lead(g.run)?;
            (g.first_us + lead <= from).then_some((g.run, lead))
        }) else {
            return Cut::Missing;
        };
        let groups: Vec<&Group> = self.groups.iter().filter(|g| g.run == run).collect();
        let ended = groups.last().map_or(0, |g| g.last_us + lead);
        if ended < to {
            return if run == self.run {
                Cut::Wait
            } else {
                Cut::Missing
            };
        }
        let start = groups
            .iter()
            .rposition(|g| g.first_us + lead <= from)
            .unwrap_or(0);
        let Some(mut ts) = self.tables.packets() else {
            return Cut::Missing;
        };
        for group in groups[start..]
            .iter()
            .take_while(|g| g.first_us + lead < to)
        {
            let (packets, _) = group.packets.as_chunks::<PACKET>();
            let mut first_raw = None;
            for packet in packets {
                if let Some(raw) = pts(packet) {
                    let base = *first_raw.get_or_insert(raw);
                    let time = group.first_us + (raw - base).rem_euclid(1 << 33) * 100 / 9;
                    if time + lead >= to {
                        break;
                    }
                }
                ts.extend_from_slice(packet);
            }
        }
        let skip = from - (groups[start].first_us + lead);
        Cut::Ready {
            ts,
            skip: Duration::from_micros(skip.max(0) as u64),
        }
    }
}

/// The webcam an agent keeps, shared by the gate that fills it, the beat
/// that reports it and the task that sends clips from it.
pub struct Replays {
    on: AtomicBool,
    buffer: Mutex<Buffer>,
    clock: Mutex<ServerClock>,
    grown: Notify,
}

impl Default for Replays {
    fn default() -> Self {
        Self {
            on: AtomicBool::new(false),
            buffer: Mutex::new(Buffer::new(Instant::now())),
            clock: Mutex::default(),
            grown: Notify::new(),
        }
    }
}

impl Replays {
    /// Keeps the webcam from now on, or stops and forgets what is kept.
    pub fn set_on(&self, on: bool) {
        if self.on.swap(on, Ordering::Relaxed) != on {
            info!(on, "keeping the last minutes of the webcam for replays");
            *self.buffer.lock().expect("replay buffer lock") = Buffer::new(Instant::now());
        }
    }

    /// Takes whole packets that arrived together, now.
    pub fn push(&self, packets: &[[u8; PACKET]]) {
        if !self.on.load(Ordering::Relaxed) {
            return;
        }
        let now = Instant::now();
        let filmed = now.checked_sub(BEHIND).unwrap_or(now);
        let mut buffer = self.buffer.lock().expect("replay buffer lock");
        for packet in packets.iter().filter(|p| p[0] == 0x47) {
            buffer.push(packet, filmed);
        }
        drop(buffer);
        self.grown.notify_one();
    }

    pub fn broken(&self) {
        self.buffer.lock().expect("replay buffer lock").broken();
    }

    pub fn hear_clock(&self, sent: Instant, answered: Instant, server_ms: i64) {
        self.clock
            .lock()
            .expect("server clock lock")
            .hear(sent, answered, server_ms);
    }

    /// How many seconds of unbroken webcam are kept, for the beat; none
    /// while the machine keeps none.
    pub fn kept_secs(&self) -> Option<f64> {
        self.buffer
            .lock()
            .expect("replay buffer lock")
            .reaches_back(Instant::now())
            .map(|kept| (kept.as_secs_f64() * 10.0).round() / 10.0)
    }

    /// The footage `order` asks for, once its end has been captured. None
    /// when this machine does not hold all of it.
    async fn footage(&self, order: &ClipOrder) -> Option<(Vec<u8>, Duration)> {
        let (from, to) = {
            let clock = self.clock.lock().expect("server clock lock");
            (clock.at(order.from_ms)?, clock.at(order.to_ms)?)
        };
        let give_up = tokio::time::Instant::from_std(to.max(Instant::now()) + LATE);
        loop {
            let cut = self
                .buffer
                .lock()
                .expect("replay buffer lock")
                .cut(from, to);
            match cut {
                Cut::Ready { ts, skip } => return Some((ts, skip)),
                Cut::Missing => return None,
                Cut::Wait => tokio::select! {
                    () = self.grown.notified() => {}
                    () = tokio::time::sleep_until(give_up) => return None,
                },
            }
        }
    }
}

/// `ts` as an MP4 a browser plays from memory, starting `skip` in: the
/// frames before it stay in the file, since the first keyframe is there, and
/// an edit list keeps them off the screen.
async fn mp4_of(ffmpeg: &Path, ts: Vec<u8>, skip: Duration) -> anyhow::Result<Vec<u8>> {
    let mut child = Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error"])
        .args(["-itsoffset", &format!("-{:.6}", skip.as_secs_f64())])
        .args(["-f", "mpegts", "-i", "pipe:0", "-map", "0:v", "-c", "copy"])
        .args(["-avoid_negative_ts", "disabled"])
        .args([
            "-movflags",
            "+empty_moov+delay_moov+default_base_moof+frag_keyframe",
        ])
        .args(["-f", "mp4", "pipe:1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| anyhow::anyhow!("ffmpeg has no input"))?;
    let feed = async move {
        let written = stdin.write_all(&ts).await;
        drop(stdin);
        written
    };
    let (_, out) = tokio::join!(feed, child.wait_with_output());
    let out = out?;
    anyhow::ensure!(
        out.status.success() && !out.stdout.is_empty(),
        "ffmpeg: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(out.stdout)
}

/// Sends the relay at `hub` each clip its orders name, until `stop`. A clip
/// this machine cannot make is answered as missing, so the console says so
/// rather than offer it. One the relay did not take is sent again while it
/// is still ordered.
pub async fn send_clips(
    replays: std::sync::Arc<Replays>,
    hub: String,
    secret: String,
    ffmpeg: PathBuf,
    mut heard: watch::Receiver<Heard>,
    stop: CancellationToken,
) {
    let client = reqwest::Client::new();
    let url = format!("{}/clip", hub.trim_end_matches('/'));
    let work = async {
        loop {
            let Ok(order) = heard.wait_for(|h| h.clip.is_some()).await.map(|h| h.clip) else {
                return;
            };
            let Some(order) = order else { continue };
            let clip = match replays.footage(&order).await {
                Some((ts, skip)) => match mp4_of(&ffmpeg, ts, skip).await {
                    Ok(mp4) => mp4,
                    Err(e) => {
                        warn!("cutting a replay's clip: {e:#}");
                        Vec::new()
                    }
                },
                None => {
                    warn!("a replay's clip was ordered that this machine does not hold");
                    Vec::new()
                }
            };
            let clip = axum::body::Bytes::from(clip);
            while heard.borrow_and_update().clip == Some(order) {
                let sent = client
                    .put(&url)
                    .query(&[("verdict", order.verdict_at_ms)])
                    .bearer_auth(&secret)
                    .timeout(UPLOAD_TIMEOUT)
                    .body(clip.clone())
                    .send()
                    .await;
                let done = match sent {
                    Ok(res) if res.status().is_success() => {
                        info!(bytes = clip.len(), "sent a replay's clip to the relay");
                        true
                    }
                    // The relay no longer wants it, or has it.
                    Ok(res) if res.status().is_client_error() => {
                        warn!("the relay answered {} to a clip", res.status());
                        true
                    }
                    Ok(res) => {
                        warn!("the relay answered {} to a clip", res.status());
                        false
                    }
                    Err(e) => {
                        warn!("sending a clip: {}", e.without_url());
                        false
                    }
                };
                if done {
                    // Until the orders move on; they do once it is taken.
                    if heard.wait_for(|h| h.clip != Some(order)).await.is_err() {
                        return;
                    }
                } else {
                    tokio::time::sleep(RESEND).await;
                }
            }
        }
    };
    tokio::select! {
        () = stop.cancelled() => {}
        () = work => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn pat() -> Vec<u8> {
        let mut p = vec![0xff; PACKET];
        p[..5].copy_from_slice(&[0x47, 0x40, 0x00, 0x10, 0x00]);
        p[5..13].copy_from_slice(&[0x00, 0xb0, 0x0d, 0x00, 0x01, 0xc1, 0x00, 0x00]);
        p[13..17].copy_from_slice(&[0x00, 0x01, 0xf0, 0x00]);
        p
    }

    fn pmt() -> Vec<u8> {
        let mut p = vec![0xff; PACKET];
        p[..4].copy_from_slice(&[0x47, 0x50, 0x00, 0x10]);
        p
    }

    /// The one packet of a frame at `raw` ticks, a keyframe when `key`.
    fn frame(raw: i64, key: bool) -> Vec<u8> {
        let mut p = vec![0xff; PACKET];
        p[..4].copy_from_slice(&[0x47, 0x41, 0x00, 0x30]);
        p[4] = 7;
        p[5] = if key { 0x40 } else { 0 };
        let raw = raw.rem_euclid(1 << 33);
        p[12..26].copy_from_slice(&[
            0,
            0,
            1,
            0xe0,
            0,
            0,
            0x80,
            0x80,
            5,
            0x21 | ((raw >> 29) as u8 & 0x0e),
            (raw >> 22) as u8,
            1 | ((raw >> 14) as u8 & 0xfe),
            (raw >> 7) as u8,
            1 | ((raw << 1) as u8 & 0xfe),
        ]);
        p
    }

    /// Ten frames a second with a keyframe each second, from `seconds` of
    /// the run's timeline that starts at `raw` ticks, each arriving `delay`
    /// after its time past `began`.
    fn film(
        buffer: &mut Buffer,
        began: Instant,
        raw: i64,
        seconds: std::ops::Range<i64>,
        delay: impl Fn(i64) -> Duration,
    ) {
        for tenth in seconds.start * 10..seconds.end * 10 {
            let at = began + Duration::from_millis(tenth as u64 * 100) + delay(tenth);
            if tenth % 10 == 0 {
                buffer.push(&pat(), at);
                buffer.push(&pmt(), at);
            }
            buffer.push(&frame(raw + tenth * 9_000, tenth % 10 == 0), at);
        }
    }

    /// The first and last frame times in a cut, in ticks, and how many.
    fn frames(ts: &[u8]) -> (i64, i64, usize) {
        let times: Vec<i64> = ts.chunks(PACKET).filter_map(pts).collect();
        (times[0], *times.last().unwrap(), times.len())
    }

    fn none(_: i64) -> Duration {
        Duration::ZERO
    }

    #[test]
    fn a_clip_starts_at_the_keyframe_before_it_and_ends_on_time() {
        let t0 = Instant::now();
        let mut buffer = Buffer::new(t0);
        film(&mut buffer, t0, 126_000, 0..30, none);
        let from = t0 + Duration::from_millis(12_400);
        let Cut::Ready { ts, skip } = buffer.cut(from, from + 10 * SECOND) else {
            panic!("the clip is there");
        };
        assert_eq!(skip, Duration::from_millis(400));
        assert!(random_access(&ts[2 * PACKET..]));
        // From 12.0 s to the last frame before 22.4 s.
        let ticks = |ms: i64| 126_000 + ms * 90;
        assert_eq!(frames(&ts), (ticks(12_000), ticks(22_300), 104));
    }

    #[test]
    fn frames_that_arrive_late_under_load_do_not_move_the_clip() {
        let t0 = Instant::now();
        let mut buffer = Buffer::new(t0);
        // The machine is busy most of the time: groups come up to 700 ms
        // late, and one in ten seconds 20 ms late.
        film(&mut buffer, t0, 0, 0..30, |tenth| {
            Duration::from_millis(if tenth / 10 % 10 == 5 { 20 } else { 700 })
        });
        let from = t0 + 12 * SECOND + Duration::from_millis(500);
        let Cut::Ready { ts, skip } = buffer.cut(from, from + 10 * SECOND) else {
            panic!("the clip is there");
        };
        let start_ms = frames(&ts).0 / 90 + skip.as_millis() as i64;
        assert!((start_ms - 12_500).abs() <= 100, "{start_ms}");
    }

    #[test]
    fn footage_without_keyframes_stays_under_the_cap_and_is_not_claimed() {
        let t0 = Instant::now();
        let mut buffer = Buffer::new(t0);
        film(&mut buffer, t0, 0, 0..5, none);
        let at = t0 + 5 * SECOND;
        assert_eq!(buffer.reaches_back(at), Some(5 * SECOND));
        // The webcam's next keyframe never comes.
        let rest = [0x47, 0x01, 0x00, 0x10];
        let mut packet = vec![0xff; PACKET];
        packet[..4].copy_from_slice(&rest);
        for _ in 0..2 * KEEP_BYTES / PACKET {
            buffer.push(&packet, at);
        }
        buffer.push(&frame(50 * 9_000, false), at);
        let held: usize = buffer.groups.iter().map(|g| g.packets.capacity()).sum();
        assert!(held <= KEEP_BYTES, "{held} bytes held");
        assert_eq!(buffer.reaches_back(at), None);
        assert!(matches!(
            buffer.cut(t0 + SECOND, t0 + 3 * SECOND),
            Cut::Ready { .. }
        ));
        // It plays again from the next keyframe on.
        film(&mut buffer, t0, 0, 6..9, none);
        assert_eq!(buffer.reaches_back(t0 + 9 * SECOND), Some(3 * SECOND));
    }

    #[test]
    fn a_clip_waits_for_its_end_and_never_plays_across_a_break() {
        let t0 = Instant::now();
        let mut buffer = Buffer::new(t0);
        film(&mut buffer, t0, 0, 0..10, none);
        let at = |s: u32| t0 + s * SECOND;
        assert_eq!(buffer.cut(at(5), at(15)), Cut::Wait);
        // ffmpeg starts again: the clip that waited is lost, one before it
        // is not, and one after it plays.
        buffer.broken();
        film(&mut buffer, at(12), 777, 0..20, none);
        assert_eq!(buffer.cut(at(5), at(15)), Cut::Missing);
        assert!(matches!(buffer.cut(at(2), at(8)), Cut::Ready { .. }));
        assert!(matches!(buffer.cut(at(14), at(24)), Cut::Ready { .. }));
        assert_eq!(buffer.cut(at(11), at(21)), Cut::Missing);
        let kept = buffer.reaches_back(at(32)).unwrap();
        assert_eq!(kept, 20 * SECOND);
        // The camera stalls for five seconds: a break too.
        film(&mut buffer, at(12), 777, 25..30, none);
        assert_eq!(buffer.cut(at(28), at(38)), Cut::Missing);
        assert_eq!(buffer.reaches_back(at(42)), Some(5 * SECOND));
        assert_eq!(buffer.reaches_back(at(60)), None, "nothing comes now");
    }

    #[test]
    fn the_buffer_keeps_its_minutes_across_the_clocks_wrap() {
        let t0 = Instant::now();
        let mut buffer = Buffer::new(t0);
        film(&mut buffer, t0, (1 << 33) - 200 * 90_000, 0..400, none);
        let now = t0 + 400 * SECOND;
        let kept = buffer.reaches_back(now).unwrap();
        assert!(kept >= KEEP && kept <= KEEP + 2 * SECOND, "{kept:?}");
        assert!(buffer.groups.len() <= 182);
        let bytes: usize = buffer.groups.iter().map(|g| g.packets.len()).sum();
        assert_eq!(bytes, buffer.bytes);
        assert_eq!(
            buffer.cut(t0 + 100 * SECOND, t0 + 110 * SECOND),
            Cut::Missing
        );
        assert!(matches!(
            buffer.cut(now - 100 * SECOND, now - 90 * SECOND),
            Cut::Ready { .. }
        ));
    }

    #[test]
    fn the_servers_clock_is_read_from_the_quickest_answer() {
        let t0 = Instant::now();
        let mut clock = ServerClock::default();
        assert_eq!(clock.at(5), None);
        let ms = Duration::from_millis;
        // A slow answer whose time was read at its very start, then a quick
        // one.
        clock.hear(t0, t0 + ms(900), 50_000);
        clock.hear(t0 + ms(10_000), t0 + ms(10_020), 60_010);
        assert_eq!(clock.at(60_010), Some(t0 + ms(10_010)));
        assert_eq!(clock.at(55_000), Some(t0 + ms(5_000)));
        assert_eq!(clock.at(70_000), Some(t0 + ms(20_000)));
    }
}
