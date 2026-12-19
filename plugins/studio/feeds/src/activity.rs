//! Screen activity: how much a team's screen changes, as one number.
//!
//! The screen feed's small copy (320x180 at 2 frames a second) also goes
//! through a meter branch in the same ffmpeg: the luma plane, its
//! difference from the frame before, and that difference's mean, printed
//! once a frame ([`METER_FILTER`]). [`Meter`] sums those over 2 s and
//! turns the sums into one value against the team's own last 10 minutes.
//! It keeps only those sums, in memory: no frame, picture or keystroke.

use std::collections::VecDeque;

/// The meter branch, from a frame of the small copy to one line a frame on
/// ffmpeg's standard output, and nothing else: its frames end in a sink.
/// `direct` writes each line as it comes; buffered, a minute of lines
/// would wait in ffmpeg until the buffer fills.
pub const METER_FILTER: &str = "extractplanes=y,tblend=all_mode=difference,signalstats,\
     metadata=print:key=lavfi.signalstats.YAVG:file=pipe\\\\:1:direct=1,nullsink";

/// The span of one sum, in seconds of the feed.
const SUM_SECS: f64 = 2.0;
/// The sums the 10 s level averages.
const LEVEL_SUMS: usize = 5;
/// The sums the baseline keeps: the last 10 minutes.
const BASE_SUMS: usize = 300;
/// The sums the baseline needs before a value is given: one minute.
const BASE_MIN: usize = 30;
/// The highest value: one window switch never reads as ten minutes of work.
pub const CLAMP: f64 = 10.0;
/// Over this a screen counts as worked on.
pub const THRESHOLD: f64 = 1.1;
/// The sums over which steady motion is judged: 40 s.
const STEADY_SUMS: usize = 20;
/// Under this variation (spread over mean) the motion is steady.
const STEADY_CV: f64 = 0.3;
/// Steady motion over the threshold for this long is held.
const STEADY_SECS: f64 = 60.0;

/// The meter of one screen feed.
#[derive(Debug, Default)]
pub struct Meter {
    /// The finished 2 s sums, oldest first, at most [`BASE_SUMS`] + 1.
    sums: VecDeque<f64>,
    /// The sum being gathered: until when, in the feed's seconds, and how
    /// much so far.
    open: Option<(f64, f64)>,
    /// The frame time of the line last read, waiting for its value.
    frame: Option<f64>,
    /// When steady motion over the threshold began, in the feed's seconds.
    steady_since: Option<f64>,
    held: bool,
    value: Option<f64>,
}

impl Meter {
    /// Reads one line of the meter branch's output.
    pub fn line(&mut self, line: &str) {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("frame:") {
            self.frame = rest
                .split_whitespace()
                .find_map(|part| part.strip_prefix("pts_time:"))
                .and_then(|t| t.parse().ok());
        } else if let Some(value) = line.strip_prefix("lavfi.signalstats.YAVG=")
            && let (Some(t), Ok(value)) = (self.frame.take(), value.parse::<f64>())
        {
            self.frame_at(t, value);
        }
    }

    /// Adds one frame's mean difference, at `t` seconds into the feed.
    pub fn frame_at(&mut self, t: f64, difference: f64) {
        if !t.is_finite() || !difference.is_finite() {
            return;
        }
        let (mut until, mut sum) = match self.open {
            // A feed started again counts its time from 0: the sum in hand
            // is dropped, and the baseline carries on.
            Some((until, _)) if t < until - SUM_SECS => (t + SUM_SECS, 0.0),
            Some(open) => open,
            None => (t + SUM_SECS, 0.0),
        };
        while t >= until {
            self.finish(until, sum);
            sum = 0.0;
            until += SUM_SECS;
        }
        self.open = Some((until, sum + difference.max(0.0)));
    }

    /// The feed started again: the sum in hand is dropped, the baseline kept.
    pub fn restarted(&mut self) {
        self.open = None;
        self.frame = None;
    }

    /// The value to report now: none while the baseline fills or steady
    /// motion is held.
    pub fn value(&self) -> Option<f64> {
        self.value
    }

    fn finish(&mut self, at: f64, sum: f64) {
        self.sums.push_back(sum);
        while self.sums.len() > BASE_SUMS + 1 {
            self.sums.pop_front();
        }
        let n = self.sums.len();
        // The baseline is the sums before this one.
        if n - 1 < BASE_MIN {
            self.value = None;
            return;
        }
        let mut base: Vec<f64> = self.sums.iter().take(n - 1).copied().collect();
        base.sort_by(f64::total_cmp);
        let median = if base.len() % 2 == 1 {
            base[base.len() / 2]
        } else {
            (base[base.len() / 2 - 1] + base[base.len() / 2]) / 2.0
        };
        let level = mean(self.sums.iter().skip(n.saturating_sub(LEVEL_SUMS)));
        let ratio = level / median.max(1e-6);
        let window: Vec<f64> = self
            .sums
            .iter()
            .skip(n.saturating_sub(STEADY_SUMS))
            .copied()
            .collect();
        let m = mean(window.iter());
        let cv = if m > 0.0 {
            (window.iter().map(|v| (v - m).powi(2)).sum::<f64>() / window.len() as f64).sqrt() / m
        } else {
            0.0
        };
        if ratio > THRESHOLD && cv < STEADY_CV {
            let since = *self.steady_since.get_or_insert(at);
            self.held = self.held || at - since >= STEADY_SECS;
        } else {
            self.steady_since = None;
            self.held = false;
        }
        self.value = (!self.held).then_some(ratio.min(CLAMP));
    }
}

fn mean<'a>(values: impl Iterator<Item = &'a f64>) -> f64 {
    let (sum, n) = values.fold((0.0, 0usize), |(s, n), v| (s + v, n + 1));
    if n == 0 { 0.0 } else { sum / n as f64 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feeds `secs` seconds at 2 frames a second, each frame's difference
    /// from `at`, starting at `from`.
    fn run(meter: &mut Meter, from: f64, secs: f64, at: impl Fn(f64) -> f64) -> f64 {
        let mut t = from;
        while t < from + secs {
            meter.frame_at(t, at(t));
            t += 0.5;
        }
        t
    }

    #[test]
    fn reads_the_frame_lines_ffmpeg_prints() {
        let mut meter = Meter::default();
        for i in 0..200 {
            meter.line(&format!(
                "frame:{i}    pts:{}       pts_time:{}",
                i + 1,
                f64::from(i) * 0.5
            ));
            meter.line("lavfi.signalstats.YAVG=1.5");
        }
        assert_eq!(meter.sums.len(), 49);
        assert_eq!(meter.sums[0], 6.0, "four frames a sum");
        assert_eq!(meter.value(), Some(1.0), "the same as its own baseline");
    }

    #[test]
    fn gives_nothing_until_a_minute_of_baseline() {
        let mut meter = Meter::default();
        let t = run(&mut meter, 0.0, 61.5, |_| 1.0);
        assert_eq!(
            meter.value(),
            None,
            "30 sums are the baseline, not yet a value"
        );
        run(&mut meter, t, 2.0, |_| 1.0);
        assert_eq!(meter.value(), Some(1.0));
    }

    #[test]
    fn typing_over_an_idle_baseline_reads_high_and_a_switch_clamps() {
        let mut meter = Meter::default();
        let t = run(&mut meter, 0.0, 120.0, |_| 0.2);
        let t = run(&mut meter, t, 10.5, |_| 0.5);
        assert_eq!(meter.value(), Some(2.5), "the 10 s level over the median");
        run(&mut meter, t, 10.0, |_| 40.0);
        assert_eq!(meter.value(), Some(CLAMP));
    }

    #[test]
    fn steady_motion_over_the_threshold_is_held_after_a_minute() {
        let mut meter = Meter::default();
        let t = run(&mut meter, 0.0, 300.0, |_| 0.2);
        // A video starts: steady, well over the baseline. Its 40 s window
        // is steady once it holds mostly the video, and a minute after that
        // the value is held.
        let t = run(&mut meter, t, 80.0, |_| 2.0);
        assert!(
            meter.value().is_some_and(|v| v > THRESHOLD),
            "not yet a minute steady"
        );
        let t = run(&mut meter, t, 20.0, |_| 2.0);
        assert_eq!(meter.value(), None, "held while it plays");
        // Irregular work ends the hold.
        run(&mut meter, t, 20.0, |t| {
            if (t as i64) % 6 < 2 { 4.0 } else { 0.2 }
        });
        assert!(meter.value().is_some());
    }

    #[test]
    fn irregular_work_is_never_held() {
        let mut meter = Meter::default();
        let t = run(&mut meter, 0.0, 120.0, |_| 0.2);
        let mut held = false;
        let mut t = t;
        for burst in 0..60 {
            let level = if burst % 3 == 0 { 3.0 } else { 0.6 };
            t = run(&mut meter, t, 4.0, |_| level);
            held |= meter.value().is_none();
        }
        assert!(!held);
    }

    #[test]
    fn a_feed_started_again_keeps_its_baseline() {
        let mut meter = Meter::default();
        run(&mut meter, 0.0, 100.0, |_| 1.0);
        let kept = meter.sums.len();
        meter.restarted();
        run(&mut meter, 0.5, 4.0, |_| 1.0);
        assert_eq!(meter.sums.len(), kept + 1);
        assert_eq!(meter.value(), Some(1.0));
    }

    #[test]
    fn a_time_going_back_is_a_restart_too() {
        let mut meter = Meter::default();
        run(&mut meter, 0.0, 100.0, |_| 1.0);
        let kept = meter.sums.len();
        run(&mut meter, 0.5, 4.0, |_| 1.0);
        assert_eq!(meter.sums.len(), kept + 1, "no sum for the time between");
    }

    #[test]
    fn the_baseline_keeps_ten_minutes() {
        let mut meter = Meter::default();
        run(&mut meter, 0.0, 1300.0, |_| 1.0);
        assert_eq!(meter.sums.len(), BASE_SUMS + 1);
    }
}
