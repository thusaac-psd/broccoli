//! How fast each feed really goes out, and how busy the machine's CPU is,
//! so staff can tell a feed that falls behind its frame rate, and why.
//!
//! ffmpeg runs with `-progress pipe:2`: every half second it writes
//! `key=value` lines to its standard error, `frame=` among them, the frames
//! it has encoded so far. [`Sent`] keeps those counts over the last
//! [`WINDOW`] and turns them into frames a second. A feed that gets less CPU
//! than it needs, as when every core runs a contestant's busy program and
//! ffmpeg yields to them, sends fewer frames than its rate. A webcam that
//! sends fewer frames by itself does not show here: the output's constant
//! rate repeats frames to fill the gaps.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::Serialize;

/// The span a feed's rate is measured over.
pub const WINDOW: Duration = Duration::from_secs(10);
/// The least span a rate is given over: a feed that started moments ago
/// has none yet.
const LEAST: Duration = Duration::from_secs(8);
/// An ffmpeg that has sent no new frame for this long is stuck, as on a
/// camera that hangs or a network that takes no more bytes: it may never
/// exit by itself, so the agent starts it again.
pub const STALLED_AFTER: Duration = Duration::from_secs(15);

/// The arguments that have ffmpeg write its progress to standard error.
pub const PROGRESS_ARGS: [&str; 2] = ["-progress", "pipe:2"];

/// Whether `line` from ffmpeg's standard error is one of its progress
/// lines (`key=value`, the value padded on the left at most, as in
/// `speed= 1.3x`), not a message.
pub fn is_progress(line: &str) -> bool {
    match line.split_once('=') {
        Some((key, value)) => {
            !key.is_empty()
                && key
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                && !value.trim_start().contains(' ')
        }
        None => false,
    }
}

/// The frame count in a progress line, if it is the `frame=` one.
pub fn frame_count(line: &str) -> Option<u64> {
    line.strip_prefix("frame=")?.trim().parse().ok()
}

/// The frame counts one ffmpeg has reported, by when they came.
#[derive(Debug)]
pub struct Sent {
    counts: VecDeque<(Instant, u64)>,
    /// When ffmpeg started or last sent a new frame.
    moved: Instant,
}

impl Sent {
    pub fn new(now: Instant) -> Self {
        Self {
            counts: VecDeque::new(),
            moved: now,
        }
    }

    /// A new ffmpeg, started at `now`, counts from zero.
    pub fn restarted(&mut self, now: Instant) {
        *self = Self::new(now);
    }

    /// Whether ffmpeg has sent a frame since it started.
    pub fn any(&self) -> bool {
        self.counts.back().is_some_and(|(_, frames)| *frames > 0)
    }

    /// Whether ffmpeg has sent no new frame for [`STALLED_AFTER`].
    pub fn stalled(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.moved) >= STALLED_AFTER
    }

    /// ffmpeg has sent `frames` by `at`.
    pub fn frames(&mut self, at: Instant, frames: u64) {
        if frames > self.counts.back().map_or(0, |(_, last)| *last) {
            self.moved = at;
        }
        self.counts.push_back((at, frames));
        // Keep one count at or before the window's start, so a rate always
        // spans the whole window once the feed has run that long.
        while self
            .counts
            .get(1)
            .is_some_and(|(next, _)| at.saturating_duration_since(*next) >= WINDOW)
        {
            self.counts.pop_front();
        }
    }

    /// Frames a second over the last [`WINDOW`] up to `now`, or none before
    /// the feed has 8 s of counts. An ffmpeg that stopped reporting
    /// counts as sending nothing since its last count.
    pub fn fps(&self, now: Instant) -> Option<f64> {
        let start = now.checked_sub(WINDOW).unwrap_or(now);
        let first = self
            .counts
            .iter()
            .rev()
            .find(|(at, _)| *at <= start)
            .or_else(|| self.counts.front())?;
        let (_, last) = self.counts.back()?;
        let span = now.saturating_duration_since(first.0);
        if span < LEAST {
            return None;
        }
        Some(last.saturating_sub(first.1) as f64 / span.as_secs_f64())
    }
}

/// One feed's measured rate against the rate it is encoded at.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Rate {
    /// `cam` or `screen`.
    pub feed: String,
    /// Frames a second it sent over the last [`WINDOW`], to one decimal.
    pub fps: f64,
    /// Frames a second it is encoded at.
    pub want: u32,
}

/// The machine's CPU time, busy and in all, from `/proc/stat`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CpuTimes {
    busy: u64,
    total: u64,
}

impl CpuTimes {
    /// The times in `/proc/stat`'s first line (`cpu  user nice system idle
    /// iowait irq softirq steal ...`): idle and iowait are not busy.
    pub fn parse(stat: &str) -> Option<Self> {
        let line = stat.lines().next()?;
        let mut fields = line.split_whitespace();
        if fields.next()? != "cpu" {
            return None;
        }
        // user nice system idle iowait irq softirq steal; guest time is
        // already counted in user.
        let values: Vec<u64> = fields
            .take(8)
            .map(|f| f.parse().ok())
            .collect::<Option<_>>()?;
        if values.len() < 4 {
            return None;
        }
        let total: u64 = values.iter().sum();
        let idle = values[3] + values.get(4).copied().unwrap_or(0);
        Some(Self {
            busy: total.saturating_sub(idle),
            total,
        })
    }

    /// This machine's times now, where it has `/proc/stat`.
    pub fn now() -> Option<Self> {
        Self::parse(&std::fs::read_to_string("/proc/stat").ok()?)
    }

    /// The share of all cores busy between `earlier` and these times, from
    /// 0 to 1, to two decimals.
    pub fn busy_since(self, earlier: Self) -> Option<f64> {
        let total = self.total.checked_sub(earlier.total)?;
        let busy = self.busy.checked_sub(earlier.busy)?;
        if total == 0 {
            return None;
        }
        Some(((busy as f64 / total as f64).clamp(0.0, 1.0) * 100.0).round() / 100.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_lines_are_told_from_messages() {
        for line in [
            "frame=152",
            "fps=29.97",
            "stream_0_0_q=-1.0",
            "out_time=00:00:05.066667",
            "progress=continue",
            "speed= 1.3x",
            "bitrate= 812.4kbits/s",
        ] {
            assert!(is_progress(line), "{line}");
        }
        for line in [
            "[tee @ 0x55ae09051380] All tee outputs failed.",
            "Error muxing a packet",
            "Connection to tcp://10.0.0.2:8554 failed: Connection refused",
            "",
            "=5",
        ] {
            assert!(!is_progress(line), "{line}");
        }
        assert_eq!(frame_count("frame=152"), Some(152));
        assert_eq!(frame_count("fps=29.97"), None);
    }

    #[test]
    fn the_rate_spans_the_last_ten_seconds() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut sent = Sent::new(start);
        // 30 frames a second for 20 s, counted every half second.
        for half in 0..=40u64 {
            sent.frames(at(half * 500), half * 15);
            if half * 500 < 8_000 {
                assert_eq!(sent.fps(at(half * 500)), None, "too soon at {half}");
            }
        }
        let fps = sent.fps(at(20_000)).unwrap();
        assert!((fps - 30.0).abs() < 0.01, "{fps}");
        // Then 10 frames a second: the rate follows within the window.
        for half in 41..=60u64 {
            sent.frames(at(half * 500), 600 + (half - 40) * 5);
        }
        let fps = sent.fps(at(30_000)).unwrap();
        assert!((fps - 10.0).abs() < 0.01, "{fps}");
        assert!(
            sent.counts.len() <= 22,
            "old counts dropped: {}",
            sent.counts.len()
        );
    }

    #[test]
    fn an_ffmpeg_that_stops_reporting_goes_toward_nothing() {
        let start = Instant::now();
        let mut sent = Sent::new(start);
        for s in 0..=10u64 {
            sent.frames(start + Duration::from_secs(s), s * 5);
        }
        assert_eq!(sent.fps(start + Duration::from_secs(10)), Some(5.0));
        // Nothing for 5 s: half the window sent nothing.
        let fps = sent.fps(start + Duration::from_secs(15)).unwrap();
        assert!((fps - 2.5).abs() < 0.01, "{fps}");
        sent.restarted(start + Duration::from_secs(16));
        assert_eq!(sent.fps(start + Duration::from_secs(16)), None);
    }

    #[test]
    fn an_ffmpeg_whose_count_stands_still_is_stalled() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        // One that never sends its first frame.
        let mut sent = Sent::new(at(0));
        sent.frames(at(10), 0);
        assert!(!sent.any());
        assert!(!sent.stalled(at(14)));
        assert!(sent.stalled(at(15)));
        // One that sent for a while, and still reports the same count.
        sent.restarted(at(20));
        for s in 21..=60 {
            sent.frames(at(s), (s - 20).min(20) * 30);
        }
        assert!(sent.any());
        assert!(!sent.stalled(at(54)));
        assert!(sent.stalled(at(55)));
        // Started again, it has its time anew.
        sent.restarted(at(60));
        assert!(!sent.any() && !sent.stalled(at(74)));
    }

    #[test]
    fn cpu_busy_is_the_share_not_idle() {
        let before = CpuTimes::parse("cpu  100 0 100 700 100 0 0 0 0 0\ncpu0 1 2 3\n").unwrap();
        let after = CpuTimes::parse("cpu  400 0 200 800 100 0 0 0 0 0\n").unwrap();
        // 500 more in all, 400 of it busy.
        assert_eq!(after.busy_since(before), Some(0.8));
        assert_eq!(before.busy_since(before), None);
        assert_eq!(CpuTimes::parse("intr 1 2 3"), None);
        assert_eq!(
            after.busy_since(CpuTimes {
                busy: u64::MAX,
                total: 0
            }),
            None
        );
    }
}
