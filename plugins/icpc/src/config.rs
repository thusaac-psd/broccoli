use broccoli_server_sdk::types::{ContestStage, ResultsHold};
use serde::{Deserialize, Serialize};

use crate::standings::BoardGate;

/// The `contest` config namespace. Its defaults and bounds live in the
/// namespace's schema in `plugin.toml`; the host fills them in, so every
/// field is present here.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContestConfig {
    /// Minutes of penalty per wrong submission before AC.
    pub penalty_minutes: i32,

    /// Whether compilation errors count as penalty attempts.
    pub count_compile_error: bool,

    /// Whether contestants see each test's verdict and time during the contest.
    pub show_test_details: bool,

    /// Whether contestants see the FULL live scoreboard during the contest
    /// (standard public-ICPC behavior). Off: each contestant sees only their
    /// own row until the contest ends; organizers (contest:manage) always see
    /// all rows.
    pub public_standings: bool,

    /// Scoreboard freeze window in minutes before the contest end (0 = disabled).
    /// Like real ICPC: in the final N minutes, a contestant's view stops updating
    /// rank/solved/penalty, and submissions made during the freeze show as PENDING
    /// ("?") instead of AC/WA on every row, the viewer's own too; a team reads
    /// its own verdicts in its submission list. Organizers (contest:manage)
    /// always see the real board; the board unfreezes for everyone once revealed.
    pub freeze_minutes: i32,

    /// Whether the contest saved `freeze_minutes`, rather than reading the
    /// schema's default ([`ContestConfig::freeze_minutes_for`]).
    #[serde(skip)]
    pub freeze_minutes_saved: bool,
}

impl ContestConfig {
    /// The contest's config, knowing which of its freeze settings it saved.
    pub fn load(
        host: &broccoli_server_sdk::Host,
        contest_id: i32,
    ) -> Result<Self, broccoli_server_sdk::error::SdkError> {
        let result = host.config.get_contest(contest_id, "contest")?;
        let mut config: Self = result.parse()?;
        config.freeze_minutes_saved = result
            .stored
            .as_ref()
            .is_some_and(|stored| stored.get("freeze_minutes").is_some());
        Ok(config)
    }

    /// The freeze, in minutes, of a contest lasting `duration_ms`. A saved
    /// `freeze_minutes` stands as set. The schema's default applies only when
    /// it is at most half the contest, so a short round that never saved a
    /// freeze keeps a live board instead of one frozen for most of it.
    pub fn freeze_minutes_for(&self, duration_ms: i64) -> i32 {
        broccoli_server_sdk::types::hold_minutes(
            self.freeze_minutes_saved.then_some(self.freeze_minutes),
            duration_ms,
        )
    }
}

/// The freeze-gating decision for one viewer, computed purely (no DB/host) so it
/// can be unit-tested. `gate` is what opens each submission's result for the
/// viewer's board.
#[derive(Debug, Clone, PartialEq)]
pub struct FreezeView {
    pub gate: BoardGate,
    pub frozen: bool,
    pub can_reveal: bool,
    /// An organizer's live board while contestants read a frozen one: the
    /// organizer is told, so that this view and its export stay with staff.
    pub live_over_freeze: bool,
}

/// Elapsed-ms offset (from contest start) at which the freeze window opens.
/// `i64::MAX` means there is no freeze. Shared by `freeze_view` and the reveal
/// endpoint so both agree on where the window starts.
pub fn freeze_window_start_ms(freeze_minutes: i32, duration_ms: i64) -> i64 {
    broccoli_server_sdk::types::hold_from_ms(freeze_minutes, duration_ms)
}

/// A freeze window in epoch milliseconds: from its opening to the contest end.
/// The reveal record stores the window an organizer revealed, and the board
/// counts as revealed only while the contest's current window is that same
/// one. Moving the start or end time, or changing `freeze_minutes`, after a
/// reveal therefore freezes the board again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreezeWindow {
    pub from_ms: i64,
    pub until_ms: i64,
}

impl FreezeWindow {
    /// The contest's current window, `None` when no freeze is configured:
    /// from where it opens, read from `freeze_duration` (the length
    /// [`freeze_duration_ms`] gives), to the contest's own end, read from
    /// `duration_ms`, so an end moved after a reveal freezes the board again.
    pub fn current(
        freeze_minutes: i32,
        start_epoch_ms: i64,
        duration_ms: i64,
        freeze_duration: i64,
    ) -> Option<Self> {
        (freeze_minutes > 0).then(|| Self {
            from_ms: start_epoch_ms + freeze_window_start_ms(freeze_minutes, freeze_duration),
            until_ms: start_epoch_ms + duration_ms,
        })
    }
}

/// Where a contest's freeze opened: recorded by the first board computed with
/// the window open, on the contest started at `start_epoch_ms`. Contestants'
/// boards poll throughout a contest, so one is computed within seconds of
/// the opening.
/// The window is the last `freeze_minutes` of the contest, so moving the end
/// later while it is open would move its opening past now and show every
/// frozen result live, for good. The record keeps the opening where it was:
/// a later end makes the freeze longer, never reopens what it hid, and a
/// shorter `freeze_minutes` leaves an open freeze as it is. An end moved
/// earlier, or a longer freeze, still opens it earlier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreezeCut {
    pub start_epoch_ms: i64,
    /// Contest time (ms since the start, pauses taken out) the window opened.
    pub cut_ms: i64,
}

/// Storage key of a contest's [`FreezeCut`].
pub fn freeze_cut_key(contest_id: i32) -> String {
    format!("freeze_cut:{contest_id}")
}

/// The length, in ms, the freeze rules read for a contest lasting
/// `duration_ms` with `freeze_minutes` of freeze: the contest's own length,
/// or shorter, so that its window opens no later than a recorded
/// [`FreezeCut`] of this start. Every freeze rule reads the window's opening
/// as `freeze_window_start_ms(freeze_minutes, this)`. A record of another
/// start (the contest was rescheduled before anyone used it) or one that
/// does not parse leaves the length as it is.
pub fn freeze_duration_ms(
    freeze_minutes: i32,
    start_epoch_ms: i64,
    duration_ms: i64,
    cut: Option<&str>,
) -> i64 {
    let recorded = cut
        .and_then(|c| serde_json::from_str::<FreezeCut>(c).ok())
        .filter(|c| freeze_minutes > 0 && c.start_epoch_ms == start_epoch_ms);
    match recorded {
        Some(c) => duration_ms.min(c.cut_ms + i64::from(freeze_minutes) * 60_000),
        None => duration_ms,
    }
}

/// The [`FreezeCut`] to record when the window is open and no record of this
/// start exists, as JSON; `None` when there is nothing to record. A record is
/// written once: an end moved earlier, or a longer freeze, opens the window
/// earlier on read ([`freeze_duration_ms`]) without moving the record, so
/// undoing the change opens it where it first opened again.
/// `freeze_duration` is [`freeze_duration_ms`]'s answer.
pub fn freeze_cut_to_record(
    freeze_minutes: i32,
    start_epoch_ms: i64,
    freeze_duration: i64,
    window_open: bool,
    cut: Option<&str>,
) -> Option<String> {
    let cut_ms = freeze_window_start_ms(freeze_minutes, freeze_duration);
    let held = cut
        .and_then(|c| serde_json::from_str::<FreezeCut>(c).ok())
        .is_some_and(|c| c.start_epoch_ms == start_epoch_ms);
    (window_open && freeze_minutes > 0 && !held)
        .then(|| {
            serde_json::to_string(&FreezeCut {
                start_epoch_ms,
                cut_ms,
            })
            .ok()
        })
        .flatten()
}

/// Storage key of a contest's reveal record.
pub fn reveal_key(contest_id: i32) -> String {
    format!("reveal:{contest_id}")
}

/// Whether the stored reveal record reveals the contest's current window. A
/// missing or unreadable record reveals nothing.
pub fn is_revealed(record: Option<&str>, current: Option<FreezeWindow>) -> bool {
    let revealed = record.and_then(|r| serde_json::from_str::<FreezeWindow>(r).ok());
    revealed.is_some() && revealed == current
}

/// Whether the freeze window is currently OPEN: freeze configured, in the
/// 'during'/'after' phase, past the window start, and not yet revealed.
pub fn freeze_window_open(
    freeze_minutes: i32,
    phase: ContestStage,
    revealed: bool,
    duration_ms: i64,
    now_elapsed_ms: i64,
) -> bool {
    let in_window_phase = phase == ContestStage::During || phase == ContestStage::After;
    freeze_minutes > 0
        && !revealed
        && in_window_phase
        && now_elapsed_ms >= freeze_window_start_ms(freeze_minutes, duration_ms)
}

/// Decide the freeze view. Freeze holds for a CONTESTANT (`!can_view_all`) once
/// the window opens and until an organizer reveals, spanning the 'during' and
/// 'after' phases. Organizers are never frozen and may reveal once the contest
/// has ended with the board still frozen. No freeze before the contest, when
/// `freeze_minutes == 0`, or once revealed.
pub fn freeze_view(
    freeze_minutes: i32,
    phase: ContestStage,
    can_view_all: bool,
    revealed: bool,
    duration_ms: i64,
    now_elapsed_ms: i64,
) -> FreezeView {
    let window_start = freeze_window_start_ms(freeze_minutes, duration_ms);
    let window_open =
        freeze_window_open(freeze_minutes, phase, revealed, duration_ms, now_elapsed_ms);
    FreezeView {
        // Only a CONTESTANT's board freezes, at the window start.
        gate: if window_open && !can_view_all {
            BoardGate::frozen_from(window_start)
        } else {
            BoardGate::LIVE
        },
        frozen: window_open && !can_view_all,
        can_reveal: window_open && can_view_all && phase == ContestStage::After,
        live_over_freeze: window_open && can_view_all,
    }
}

/// How a contest holds its results back, as the host's `results_hold` query
/// asks, and the [`FreezeCut`] to record (as [`freeze_cut_to_record`] gives
/// it) when the window is open and none of this start is. The rule is the
/// board's own freeze: the last `freeze_minutes`, from where the window
/// opened when that is earlier, until the current window is revealed.
/// `reveal` and `cut` are the stored reveal record and freeze cut.
///
/// Private standings (`public_standings` off) keep every other team's
/// results from contestants until the end (`standings_restriction`), so
/// the rule holds from the start: until the end with no freeze, and with
/// one, as a window opened at the start, through the end until the reveal.
pub fn hold_rule(
    public_standings: bool,
    freeze_minutes: i32,
    start_epoch_ms: i64,
    duration_ms: i64,
    now_elapsed_ms: i64,
    reveal: Option<&str>,
    cut: Option<&str>,
) -> (ResultsHold, Option<String>) {
    if freeze_minutes <= 0 {
        let rule = if public_standings {
            ResultsHold::Never
        } else {
            ResultsHold::UntilEnd
        };
        return (rule, None);
    }
    let freeze_duration = freeze_duration_ms(freeze_minutes, start_epoch_ms, duration_ms, cut);
    let window =
        FreezeWindow::current(freeze_minutes, start_epoch_ms, duration_ms, freeze_duration);
    let revealed = is_revealed(reveal, window);
    // A contest that has started is running or over: either opens a window.
    let phase = if now_elapsed_ms >= 0 {
        ContestStage::During
    } else {
        ContestStage::Before
    };
    let open = freeze_window_open(
        freeze_minutes,
        phase,
        revealed,
        freeze_duration,
        now_elapsed_ms,
    );
    let new_cut = freeze_cut_to_record(freeze_minutes, start_epoch_ms, freeze_duration, open, cut);
    let opened_ms = new_cut
        .as_deref()
        .or(cut)
        .and_then(|c| serde_json::from_str::<FreezeCut>(c).ok())
        .filter(|c| c.start_epoch_ms == start_epoch_ms)
        .map(|c| c.cut_ms);
    let opened_ms = if public_standings { opened_ms } else { Some(0) };
    let rule = ResultsHold::LastMinutes {
        minutes: freeze_minutes,
        revealed,
        opened_ms,
    };
    (rule, new_cut)
}

/// Per-user per-problem state derived from current finalized judgements.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProblemState {
    /// Number of penalty-eligible wrong submissions before AC.
    pub attempts: i32,
    /// Whether the problem has been solved.
    pub solved: bool,
    /// Milliseconds from contest start to the accepted submission.
    /// Only meaningful when `solved == true`.
    pub solve_time_ms: Option<i64>,
}

impl ProblemState {
    /// Penalty time in minutes for this problem. 0 if unsolved.
    pub fn penalty_minutes(&self, penalty_per_attempt: i32) -> i32 {
        if !self.solved {
            return 0;
        }
        let solve_min = self.solve_time_ms.unwrap_or(0).div_euclid(60_000) as i32;
        solve_min + self.attempts * penalty_per_attempt
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A partial stored config reads as the schema fills it in: one stored
    /// field never resets the others.
    #[test]
    fn a_partial_config_keeps_the_schema_defaults_of_the_other_fields() {
        let host = broccoli_server_sdk::Host::mock();
        host.config.seed(
            "contest",
            "2",
            "contest",
            serde_json::json!({"freeze_minutes": 15, "public_standings": true}),
        );
        let config: ContestConfig = host
            .config
            .get_contest(2, "contest")
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(config.penalty_minutes, 20);
        assert_eq!(config.freeze_minutes, 15);
        assert!(config.public_standings);
    }

    /// A contest that stores no config runs by the ICPC rules: 20 minutes
    /// per rejected try, compile errors free, a public live board and the
    /// last hour frozen (World Finals rules; DOMjudge defaults).
    #[test]
    fn a_contest_that_stores_no_config_runs_by_the_icpc_rules() {
        let config: ContestConfig = broccoli_server_sdk::Host::mock()
            .config
            .get_contest(2, "contest")
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(config.penalty_minutes, 20);
        assert!(!config.count_compile_error);
        assert!(config.public_standings);
        assert_eq!(config.freeze_minutes, 60);
    }

    fn loaded(stored: Option<serde_json::Value>) -> ContestConfig {
        let host = broccoli_server_sdk::Host::mock();
        if let Some(stored) = stored {
            host.config.seed("contest", "2", "contest", stored);
        }
        ContestConfig::load(&host, 2).unwrap()
    }

    /// The default hour of freeze applies only to a contest of two hours or
    /// more: on a shorter one it would freeze most of the contest, so a short
    /// round that never saved a freeze has a live board.
    #[test]
    fn the_default_freeze_applies_only_when_at_most_half_the_contest() {
        let config = loaded(None);
        assert_eq!(config.freeze_minutes_for(300 * 60_000), 60);
        assert_eq!(config.freeze_minutes_for(121 * 60_000), 60);
        assert_eq!(config.freeze_minutes_for(120 * 60_000), 60);
        assert_eq!(config.freeze_minutes_for(119 * 60_000), 0);
        assert_eq!(config.freeze_minutes_for(75 * 60_000), 0);
        assert_eq!(config.freeze_minutes_for(45 * 60_000), 0);
        let other_fields_only = loaded(Some(serde_json::json!({"penalty_minutes": 10})));
        assert_eq!(other_fields_only.freeze_minutes_for(45 * 60_000), 0);
    }

    /// A saved freeze is honoured exactly as set, even one longer than half
    /// the contest or covering all of it.
    #[test]
    fn a_saved_freeze_is_honoured_as_set() {
        let hour = loaded(Some(serde_json::json!({"freeze_minutes": 60})));
        assert_eq!(hour.freeze_minutes_for(45 * 60_000), 60);
        assert_eq!(hour.freeze_minutes_for(75 * 60_000), 60);
        assert_eq!(hour.freeze_minutes_for(120 * 60_000), 60);
        assert_eq!(hour.freeze_minutes_for(121 * 60_000), 60);
        assert_eq!(hour.freeze_minutes_for(300 * 60_000), 60);
        let none = loaded(Some(serde_json::json!({"freeze_minutes": 0})));
        assert_eq!(none.freeze_minutes_for(300 * 60_000), 0);
    }

    #[test]
    fn a_config_of_the_wrong_shape_is_an_error() {
        let host = broccoli_server_sdk::Host::mock();
        host.config.seed(
            "contest",
            "2",
            "contest",
            serde_json::json!({"penalty_minutes": "20"}),
        );
        let result = host
            .config
            .get_contest(2, "contest")
            .unwrap()
            .parse::<ContestConfig>();
        assert!(result.is_err(), "{result:?}");
    }

    // duration 300min, freeze 60min -> freeze window opens at 240min elapsed.
    const DUR: i64 = 300 * 60_000;
    const FREEZE_START: i64 = 240 * 60_000;

    #[test]
    fn freeze_off_before_contest_or_when_zero() {
        let before = freeze_view(60, ContestStage::Before, false, false, DUR, 0);
        assert!(!before.frozen && !before.can_reveal && before.gate == BoardGate::LIVE);
        let zero = freeze_view(0, ContestStage::During, false, false, DUR, 290 * 60_000);
        assert!(!zero.frozen && !zero.can_reveal && zero.gate == BoardGate::LIVE);
    }

    #[test]
    fn contestant_frozen_only_inside_window() {
        // before the window opens: not frozen, and no split (freeze_start = MAX).
        let before = freeze_view(60, ContestStage::During, false, false, DUR, 200 * 60_000);
        assert!(!before.frozen, "before the window: live");
        assert_eq!(before.gate, BoardGate::LIVE, "no split before the window");
        // inside the window: frozen, split at the window start.
        let inside = freeze_view(60, ContestStage::During, false, false, DUR, 250 * 60_000);
        assert!(inside.frozen, "inside the window: frozen");
        assert_eq!(inside.gate, BoardGate::frozen_from(FREEZE_START));
    }

    #[test]
    fn contestant_frozen_through_after_until_revealed() {
        let now = 400 * 60_000; // past end
        let unrevealed = freeze_view(60, ContestStage::After, false, false, DUR, now);
        assert!(unrevealed.frozen);
        assert_eq!(unrevealed.gate, BoardGate::frozen_from(FREEZE_START));
        let revealed = freeze_view(60, ContestStage::After, false, true, DUR, now);
        assert!(!revealed.frozen && revealed.gate == BoardGate::LIVE);
    }

    #[test]
    fn organizer_reveals_only_after_the_contest_ends() {
        let before_window = freeze_view(60, ContestStage::During, true, false, DUR, 100 * 60_000);
        assert!(!before_window.frozen, "organizer never frozen");
        assert!(
            !before_window.can_reveal,
            "no reveal before the window opens"
        );
        assert_eq!(before_window.gate, BoardGate::LIVE, "organizer never split");
        // Mid-contest, even inside the window, the board stays frozen.
        assert!(!freeze_view(60, ContestStage::During, true, false, DUR, 250 * 60_000).can_reveal);
        assert!(freeze_view(60, ContestStage::After, true, false, DUR, 400 * 60_000).can_reveal);
        assert!(!freeze_view(60, ContestStage::After, true, true, DUR, 400 * 60_000).can_reveal);
    }

    #[test]
    fn organizer_sees_live_results_over_a_board_contestants_see_frozen() {
        let inside = freeze_view(60, ContestStage::During, true, false, DUR, 250 * 60_000);
        assert!(!inside.frozen, "the organizer's board is live");
        assert!(inside.live_over_freeze, "contestants' board is frozen");
        let after = freeze_view(60, ContestStage::After, true, false, DUR, 400 * 60_000);
        assert!(
            after.live_over_freeze,
            "frozen for contestants until revealed"
        );
        assert!(
            !freeze_view(60, ContestStage::During, true, false, DUR, 200 * 60_000).live_over_freeze
        );
        assert!(
            !freeze_view(60, ContestStage::After, true, true, DUR, 400 * 60_000).live_over_freeze
        );
        assert!(
            !freeze_view(0, ContestStage::During, true, false, DUR, 290 * 60_000).live_over_freeze
        );
        // A contestant's own board is the frozen one, not a live view over it.
        assert!(
            !freeze_view(60, ContestStage::During, false, false, DUR, 250 * 60_000)
                .live_over_freeze
        );
    }

    #[test]
    fn freeze_window_open_helper_matrix() {
        assert!(!freeze_window_open(60, ContestStage::Before, false, DUR, 0));
        assert!(!freeze_window_open(
            60,
            ContestStage::During,
            false,
            DUR,
            200 * 60_000
        )); // pre-window
        assert!(freeze_window_open(
            60,
            ContestStage::During,
            false,
            DUR,
            250 * 60_000
        )); // in window
        assert!(freeze_window_open(
            60,
            ContestStage::After,
            false,
            DUR,
            400 * 60_000
        )); // after
        assert!(!freeze_window_open(
            60,
            ContestStage::After,
            true,
            DUR,
            400 * 60_000
        )); // revealed
        assert!(!freeze_window_open(
            0,
            ContestStage::During,
            false,
            DUR,
            290 * 60_000
        )); // disabled
    }

    #[test]
    fn a_reveal_lasts_only_while_the_revealed_window_is_current() {
        const START: i64 = 1_700_000_000_000;
        let revealed = FreezeWindow::current(60, START, DUR, DUR);
        let record = serde_json::to_string(&revealed.unwrap()).unwrap();
        assert!(is_revealed(Some(&record), revealed));

        let longer_freeze = FreezeWindow::current(90, START, DUR, DUR);
        let extended_end = FreezeWindow::current(60, START, DUR + 30 * 60_000, DUR + 30 * 60_000);
        let moved_start = FreezeWindow::current(60, START + 60_000, DUR, DUR);
        for changed in [longer_freeze, extended_end, moved_start] {
            assert!(!is_revealed(Some(&record), changed), "{changed:?}");
        }
        assert!(!is_revealed(
            Some(&record),
            FreezeWindow::current(0, START, DUR, DUR)
        ));
        assert!(!is_revealed(None, revealed));
        assert!(!is_revealed(Some("garbage"), revealed));
    }

    #[test]
    fn an_end_moved_later_inside_the_freeze_keeps_the_window_open() {
        const START: i64 = 1_700_000_000_000;
        const EXTENDED: i64 = DUR + 30 * 60_000;
        // At 250 minutes the window (opened at 240) is open; it is recorded.
        let length = freeze_duration_ms(60, START, DUR, None);
        assert!(freeze_window_open(
            60,
            ContestStage::During,
            false,
            length,
            250 * 60_000
        ));
        let record = freeze_cut_to_record(60, START, length, true, None).unwrap();
        assert_eq!(
            freeze_cut_to_record(60, START, length, true, Some(&record)),
            None,
            "a held record is not written again"
        );

        // The end moves 30 minutes later: without the record the window would
        // open at 270 and the board would read live at 250.
        assert!(!freeze_window_open(
            60,
            ContestStage::During,
            false,
            EXTENDED,
            250 * 60_000
        ));
        let length = freeze_duration_ms(60, START, EXTENDED, Some(&record));
        assert!(freeze_window_open(
            60,
            ContestStage::During,
            false,
            length,
            250 * 60_000
        ));
        assert_eq!(freeze_window_start_ms(60, length), FREEZE_START);
        let view = freeze_view(60, ContestStage::During, false, false, length, 250 * 60_000);
        assert!(view.frozen);
        assert_eq!(view.gate, BoardGate::frozen_from(FREEZE_START));
    }

    #[test]
    fn an_end_moved_after_a_reveal_freezes_the_board_again_despite_the_record() {
        const START: i64 = 1_700_000_000_000;
        const EXTENDED: i64 = DUR + 20 * 60_000;
        let record = serde_json::to_string(&FreezeCut {
            start_epoch_ms: START,
            cut_ms: FREEZE_START,
        })
        .unwrap();
        let revealed = FreezeWindow::current(60, START, DUR, DUR).unwrap();
        let reveal = serde_json::to_string(&revealed).unwrap();
        let length = freeze_duration_ms(60, START, EXTENDED, Some(&record));
        let now = FreezeWindow::current(60, START, EXTENDED, length);
        assert_eq!(now.unwrap().from_ms, revealed.from_ms);
        assert!(!is_revealed(Some(&reveal), now));
    }

    #[test]
    fn a_freeze_record_never_opens_the_window_later_and_follows_its_start() {
        const START: i64 = 1_700_000_000_000;
        let record = serde_json::to_string(&FreezeCut {
            start_epoch_ms: START,
            cut_ms: FREEZE_START,
        })
        .unwrap();
        // An end moved earlier, or a longer freeze, opens it earlier still.
        let shorter = DUR - 30 * 60_000;
        assert_eq!(
            freeze_duration_ms(60, START, shorter, Some(&record)),
            shorter
        );
        assert_eq!(
            freeze_window_start_ms(90, freeze_duration_ms(90, START, DUR, Some(&record))),
            210 * 60_000
        );
        // A record of another start, garbage, or no freeze leave the length.
        assert_eq!(
            freeze_duration_ms(60, START + 1, DUR + 1, Some(&record)),
            DUR + 1
        );
        assert_eq!(
            freeze_duration_ms(60, START, DUR + 1, Some("garbage")),
            DUR + 1
        );
        assert_eq!(
            freeze_duration_ms(0, START, DUR + 1, Some(&record)),
            DUR + 1
        );
        // Nothing to record before the window opens or without a freeze.
        assert_eq!(freeze_cut_to_record(60, START, DUR, false, None), None);
        assert_eq!(freeze_cut_to_record(0, START, DUR, true, None), None);
        // A record is written once: an end moved earlier and back opens the
        // window where it first opened.
        assert_eq!(
            freeze_cut_to_record(60, START, shorter, true, Some(&record)),
            None
        );
        assert_eq!(
            freeze_window_start_ms(60, freeze_duration_ms(60, START, DUR, Some(&record))),
            FREEZE_START
        );
        // A record of another start is replaced.
        assert!(freeze_cut_to_record(60, START + 1, DUR, true, Some(&record)).is_some());
    }

    #[test]
    fn penalty_minutes_unsolved() {
        let state = ProblemState {
            attempts: 5,
            solved: false,
            solve_time_ms: None,
        };
        assert_eq!(state.penalty_minutes(20), 0);
    }

    #[test]
    fn penalty_minutes_solved() {
        let state = ProblemState {
            attempts: 2,
            solved: true,
            solve_time_ms: Some(45 * 60_000), // 45 minutes
        };
        // 45 + 2*20 = 85
        assert_eq!(state.penalty_minutes(20), 85);
    }

    #[test]
    fn penalty_minutes_solved_no_wrong_attempts() {
        let state = ProblemState {
            attempts: 0,
            solved: true,
            solve_time_ms: Some(30 * 60_000),
        };
        assert_eq!(state.penalty_minutes(20), 30);
    }

    #[test]
    fn penalty_minutes_sub_minute() {
        let state = ProblemState {
            attempts: 0,
            solved: true,
            solve_time_ms: Some(30_000), // 30 seconds
        };
        // 0 minutes (truncated) + 0 penalties = 0
        assert_eq!(state.penalty_minutes(20), 0);
    }
    const MIN: i64 = 60_000;

    /// The rule the host reads holds exactly while a contestant cannot read
    /// another team's results on the board, minute by minute, with public
    /// and private standings, with and without a freeze, through an end
    /// moved later inside the window and a reveal after it. The query
    /// records the cut itself, so it agrees with the board even when no
    /// board read the window first.
    ///
    /// Before the start the board restricts every contestant to their own
    /// row, and no team has a result yet: the rule of public standings
    /// reads open there, as the shared rule reads a freeze before the start.
    #[test]
    fn the_hold_rule_holds_while_a_contestant_cannot_read_other_teams_results() {
        for public in [true, false] {
            for freeze in [60, 0] {
                let cut = hold_through_a_contest(public, freeze);
                if freeze > 0 {
                    let recorded: FreezeCut = serde_json::from_str(&cut.unwrap()).unwrap();
                    assert_eq!(
                        recorded.cut_ms,
                        240 * MIN,
                        "the query recorded where it opened"
                    );
                }
            }
        }
    }

    /// Walks a five-hour contest, moved to six hours at 250 minutes and
    /// revealed at 370, asserting the rule against the board each minute;
    /// the freeze cut it recorded.
    fn hold_through_a_contest(public: bool, freeze: i32) -> Option<String> {
        let start = 1_000 * MIN;
        let mut end = start + 300 * MIN;
        let mut cut: Option<String> = None;
        let mut reveal: Option<String> = None;
        for minute in -10..=400 {
            if minute == 250 {
                end = start + 360 * MIN;
            }
            let now = start + minute * MIN;
            let duration = end - start;
            if minute == 370 {
                let length = freeze_duration_ms(freeze, start, duration, cut.as_deref());
                let window = FreezeWindow::current(freeze, start, duration, length);
                reveal = window.map(|w| serde_json::to_string(&w).unwrap());
            }
            let (rule, new_cut) = hold_rule(
                public,
                freeze,
                start,
                duration,
                minute * MIN,
                reveal.as_deref(),
                cut.as_deref(),
            );
            if new_cut.is_some() {
                cut = new_cut;
            }
            let length = freeze_duration_ms(freeze, start, duration, cut.as_deref());
            let window = FreezeWindow::current(freeze, start, duration, length);
            let revealed = is_revealed(reveal.as_deref(), window);
            let phase = match minute {
                m if m < 0 => ContestStage::Before,
                m if m * MIN < duration => ContestStage::During,
                _ => ContestStage::After,
            };
            let clock = broccoli_server_sdk::types::ContestClock::new(start, end, Vec::new());
            let holds = rule.holds_at(&clock, now);
            let context = format!("public {public}, freeze {freeze}, minute {minute}: {rule:?}");
            if phase == ContestStage::Before && public {
                assert!(!holds, "{context}");
                continue;
            }
            let frozen = freeze_view(freeze, phase, false, revealed, length, minute * MIN).frozen;
            let own_row_only = crate::standings_restriction(phase, false, public, Some(1))
                != crate::StandingsRestriction::Unrestricted;
            assert_eq!(holds, frozen || own_row_only, "{context}");
        }
        cut
    }

    /// No freeze holds nothing, and a cut of another start is not read.
    #[test]
    fn a_contest_without_a_freeze_holds_nothing_and_a_stale_cut_is_ignored() {
        let (rule, cut) = hold_rule(true, 0, 0, 300 * MIN, 280 * MIN, None, None);
        assert_eq!((rule, cut), (ResultsHold::Never, None));
        let stale = serde_json::to_string(&FreezeCut {
            start_epoch_ms: 5,
            cut_ms: 10 * MIN,
        })
        .unwrap();
        let (rule, cut) = hold_rule(true, 60, 0, 300 * MIN, 100 * MIN, None, Some(&stale));
        assert_eq!(
            rule,
            ResultsHold::LastMinutes {
                minutes: 60,
                revealed: false,
                opened_ms: None,
            }
        );
        assert_eq!(cut, None, "nothing to record before the window");
    }
}
