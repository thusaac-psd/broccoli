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
/// The least baseline a value is read against. A still screen's sums are
/// exactly 0, and against 0 a cursor blink would read as the clamp. On the
/// 320x180 copy of a 1080p desktop, a blinking cursor and a terminal clock
/// ticking each second sum to 0.0015 to 0.0061 a 2 s span (10 s level at
/// most 0.0034), and vim typing at one character a second to 0.041 to
/// 0.044: the floor sits about three times over the first and a quarter of
/// the second.
const NOISE_FLOOR: f64 = 0.01;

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
    /// Every frame read, as its time and mean difference, so a test sees
    /// what ffmpeg printed before the meter clamps or drops it.
    #[cfg(test)]
    pub read: Vec<(f64, f64)>,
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
            #[cfg(test)]
            self.read.push((t, value));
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
        let ratio = level / median.max(NOISE_FLOOR);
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

/// Whether the meter is to blame for a screen feed that stops at once, and
/// so whether the feed runs it. A feed also stops at once for reasons that
/// have nothing to do with the meter, such as the relay being down or
/// refusing the token, so the meter is dropped for good only once that is
/// shown: the feed stopped at once with it, ran healthy without it, and
/// stopped at once again when it came back.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Blame {
    phase: Phase,
    /// Stops at once in a row in this phase.
    quick: u32,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Nothing points at the meter: the feed runs it.
    #[default]
    Clear,
    /// The feed stopped at once twice with the meter: it runs without.
    Suspect,
    /// It then ran healthy without: the meter is back for one more try.
    Retry,
    /// It stopped at once twice again with the meter back: dropped for good.
    Proven,
}

/// Stops at once in a row that move the blame on.
const QUICK_STOPS: u32 = 2;

impl Blame {
    /// Whether the feed runs the meter now.
    pub fn runs_meter(&self) -> bool {
        matches!(self.phase, Phase::Clear | Phase::Retry)
    }

    /// Whether the meter is shown to keep the feed from running.
    pub fn proven(&self) -> bool {
        self.phase == Phase::Proven
    }

    /// The feed stopped, `at_once` if within moments of starting. Returns
    /// whether it now runs the meter differently.
    pub fn stopped(&mut self, at_once: bool) -> bool {
        if !at_once {
            self.quick = 0;
            return false;
        }
        self.quick += 1;
        if self.quick < QUICK_STOPS {
            return false;
        }
        self.quick = 0;
        let before = self.runs_meter();
        self.phase = match self.phase {
            Phase::Clear => Phase::Suspect,
            // It stops without the meter too: the meter was not the cause.
            Phase::Suspect => Phase::Clear,
            Phase::Retry | Phase::Proven => Phase::Proven,
        };
        before != self.runs_meter()
    }

    /// The feed has run healthy since it last started. Returns whether it
    /// now runs the meter differently, so it starts again with it.
    pub fn healthy(&mut self) -> bool {
        self.quick = 0;
        match self.phase {
            Phase::Suspect => {
                self.phase = Phase::Retry;
                true
            }
            Phase::Retry => {
                self.phase = Phase::Clear;
                false
            }
            Phase::Clear | Phase::Proven => false,
        }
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
    fn a_cursor_blinking_on_a_still_screen_stays_under_the_threshold() {
        let mut meter = Meter::default();
        // Ten minutes left alone: the grabs are exact, every sum is 0.
        let t = run(&mut meter, 0.0, 600.0, |_| 0.0);
        assert_eq!(meter.value(), Some(0.0));
        // A cursor blink and a clock tick, at the most measured (0.0061 a
        // span, so about 0.0015 a frame).
        let t = run(&mut meter, t, 20.0, |_| 0.0015);
        assert!(
            meter.value().is_some_and(|v| v < THRESHOLD),
            "{:?}",
            meter.value()
        );
        // Typing at one character a second (0.043 a span).
        run(&mut meter, t, 12.0, |_| 0.0107);
        assert!(
            meter.value().is_some_and(|v| v > THRESHOLD),
            "{:?}",
            meter.value()
        );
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
    fn a_relay_down_for_a_while_never_drops_the_meter_for_good() {
        let mut blame = Blame::default();
        // Every start fails at once while the relay is down, with the meter
        // or without: the blame goes back and forth, never to proven.
        for _ in 0..20 {
            blame.stopped(true);
            assert!(!blame.proven());
        }
        // The relay is back: whichever way the feed started, a healthy run
        // ends with the meter on and nothing blamed.
        blame.healthy();
        blame.healthy();
        assert!(blame.runs_meter());
        assert!(!blame.proven());
        assert_eq!(blame, Blame::default());
    }

    #[test]
    fn the_meter_is_dropped_for_good_only_once_shown_to_be_the_cause() {
        let mut blame = Blame::default();
        assert!(!blame.stopped(true));
        assert!(blame.stopped(true), "two stops at once: without the meter");
        assert!(!blame.runs_meter());
        assert!(
            blame.healthy(),
            "healthy without it: the meter back for a try"
        );
        assert!(blame.runs_meter());
        blame.stopped(true);
        assert!(blame.stopped(true));
        assert!(blame.proven());
        assert!(!blame.runs_meter());
        assert!(!blame.healthy() && !blame.stopped(true) && blame.proven());
    }

    #[test]
    fn a_stop_after_running_a_while_counts_nothing() {
        let mut blame = Blame::default();
        blame.stopped(true);
        blame.stopped(false);
        blame.stopped(true);
        assert!(blame.runs_meter());
    }

    #[test]
    fn the_baseline_keeps_ten_minutes() {
        let mut meter = Meter::default();
        run(&mut meter, 0.0, 1300.0, |_| 1.0);
        assert_eq!(meter.sums.len(), BASE_SUMS + 1);
    }
}
