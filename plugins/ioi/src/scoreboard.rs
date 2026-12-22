// HashMap is used by the per-contestant clocks, which tests build too; the
// rest only by the wasm32-gated cell loaders below.
#[cfg(target_arch = "wasm32")]
use std::collections::BTreeSet;
#[cfg(any(target_arch = "wasm32", test))]
use std::collections::HashMap;

#[cfg(target_arch = "wasm32")]
use broccoli_server_sdk::prelude::*;
#[cfg(target_arch = "wasm32")]
use broccoli_server_sdk::sealed::Sealed;
#[cfg(target_arch = "wasm32")]
use serde::Deserialize;

// ContestConfig/ScoringMode/SubtaskDef are only used by the wasm32-gated cell
// loaders below; ScoreboardTiebreaker/ScoreboardVisibility
// are also used directly by the #[cfg(test)] unit tests, so gate the latter
// two more broadly.
#[cfg(target_arch = "wasm32")]
use crate::case_ratios::{CaseRatios, JOIN_JUDGED_RATIOS, JUDGED_MAX_SCORE};
#[cfg(target_arch = "wasm32")]
use crate::config::{ContestConfig, ScoringMode, SubtaskDef};
#[cfg(any(target_arch = "wasm32", test))]
use crate::config::{ScoreboardTiebreaker, ScoreboardVisibility};
#[cfg(target_arch = "wasm32")]
use crate::scoring::score_best_tokened_or_last;
#[cfg(target_arch = "wasm32")]
use crate::subtasks::score_all_subtasks;
#[cfg(target_arch = "wasm32")]
use crate::{load_effective_subtasks, load_task_config};
#[cfg(target_arch = "wasm32")]
use broccoli_server_sdk::contest::{instant_ms_sql, standing_result};

// Used by `scoreboard_entries_tied` (wasm32+test) and the wasm32-only cell
// loaders below; gate broadly enough to cover both.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) const SCORE_EPSILON: f64 = 1e-9;

// Called from the wasm32-gated `api.rs` scoreboard handler AND directly by
// the #[cfg(test)] unit tests below; gate the same way.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn full_scoreboard_visible_for_phase(
    phase: &str,
    can_view_all: bool,
    scoreboard_visibility: ScoreboardVisibility,
) -> bool {
    can_view_all
        || phase == "after"
        || (phase == "during" && scoreboard_visibility == ScoreboardVisibility::AllContestViewers)
}

/// What a viewer's scoreboard shows them: every participant's row or only
/// their own (`full`), and the feedback level its scores are shown at
/// (`level`). The one rule the board and the run feed read, so the feed never
/// shows a score the board withholds from the same viewer.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BoardView {
    pub(crate) full: bool,
    pub(crate) level: crate::config::ShownLevel,
}

#[cfg(any(target_arch = "wasm32", test))]
impl BoardView {
    /// The board a viewer reads in `phase`: staff read every row and every
    /// score; anyone else reads every row once the contest has ended, or
    /// during it when the contest shows its board to every viewer
    /// ([`full_scoreboard_visible_for_phase`]), at the contest's feedback
    /// level until it ends (`FeedbackLevel::for_scores`).
    pub(crate) fn for_viewer(
        phase: &str,
        staff: bool,
        scoreboard_visibility: ScoreboardVisibility,
        feedback_level: crate::config::FeedbackLevel,
    ) -> Self {
        BoardView {
            full: full_scoreboard_visible_for_phase(phase, staff, scoreboard_visibility),
            level: feedback_level.for_scores(staff, phase),
        }
    }

    /// Whether the board shows each problem's score: a row's total alone
    /// (`total_only`), or none (`none`), tells no problem's.
    pub(crate) fn shows_problem_scores(self) -> bool {
        use broccoli_server_sdk::sealed::ResultsGate;
        self.level.shows(&crate::config::ScoreDetail::Parts)
    }
}

/// A problem's cell on the broadcast board: full marks solved, some marks
/// partial, a tried problem with none rejected, an untried one untried, each
/// tried cell with its score.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn board_cell(
    tried: bool,
    score: f64,
    max_score: f64,
) -> broccoli_server_sdk::board_feed::BoardCell {
    use broccoli_server_sdk::board_feed::{BoardCell, CellStatus};
    if !tried {
        return BoardCell::untried();
    }
    let status = if max_score > SCORE_EPSILON && score >= max_score - SCORE_EPSILON {
        CellStatus::Solved
    } else if score > SCORE_EPSILON {
        CellStatus::Partial
    } else {
        CellStatus::Rejected
    };
    BoardCell {
        status,
        score: Some(score),
        ..BoardCell::untried()
    }
}

// Called from the wasm32-gated `api.rs` scoreboard handler AND directly by the
// #[cfg(test)] unit tests below; gate the same way. Gating this to wasm32 alone
// would make the tiebreaker arithmetic structurally unreachable from any host
// test - the same mistake that once hid `standings_restriction` behind a wasm32
// gate on this branch.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn combined_score_time_seconds(tiebreaker: ScoreboardTiebreaker, times: &[i64]) -> i64 {
    match tiebreaker {
        ScoreboardTiebreaker::EqualRank => 0,
        ScoreboardTiebreaker::SumScoreTime => times.iter().copied().sum(),
        ScoreboardTiebreaker::MaxScoreTime => times.iter().copied().max().unwrap_or(0),
    }
}

// Called from the wasm32-gated `api.rs` scoreboard handler AND directly by
// the #[cfg(test)] unit tests below; gate the same way.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn compare_scoreboard_entries(
    a_score: f64,
    a_time: i64,
    a_username: &str,
    b_score: f64,
    b_time: i64,
    b_username: &str,
    tiebreaker: ScoreboardTiebreaker,
) -> std::cmp::Ordering {
    b_score
        .partial_cmp(&a_score)
        .unwrap_or(std::cmp::Ordering::Equal)
        .then_with(|| match tiebreaker {
            ScoreboardTiebreaker::EqualRank => std::cmp::Ordering::Equal,
            ScoreboardTiebreaker::SumScoreTime | ScoreboardTiebreaker::MaxScoreTime => {
                a_time.cmp(&b_time)
            }
        })
        .then_with(|| a_username.cmp(b_username))
}

// Called from the wasm32-gated `api.rs` scoreboard handler AND directly by
// the #[cfg(test)] unit tests below; gate the same way.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn scoreboard_entries_tied(
    a_score: f64,
    a_time: i64,
    b_score: f64,
    b_time: i64,
    tiebreaker: ScoreboardTiebreaker,
) -> bool {
    (a_score - b_score).abs() < SCORE_EPSILON
        && match tiebreaker {
            ScoreboardTiebreaker::EqualRank => true,
            ScoreboardTiebreaker::SumScoreTime | ScoreboardTiebreaker::MaxScoreTime => {
                a_time == b_time
            }
        }
}

/// The rank of each entry of a board sorted by [`compare_scoreboard_entries`],
/// given as (total score, combined score time): an entry tied with the one
/// before it ([`scoreboard_entries_tied`]) shares its rank, and the next
/// untied entry takes its position, so ranks skip past a tie (1, 1, 3), as
/// the IOI ranks contestants with equal scores.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn competition_ranks(
    sorted: &[(f64, i64)],
    tiebreaker: ScoreboardTiebreaker,
) -> Vec<usize> {
    let mut ranks: Vec<usize> = Vec::with_capacity(sorted.len());
    for (i, &(score, time)) in sorted.iter().enumerate() {
        let rank = match i.checked_sub(1).map(|prev| (prev, sorted[prev])) {
            Some((prev, (prev_score, prev_time)))
                if scoreboard_entries_tied(score, time, prev_score, prev_time, tiebreaker) =>
            {
                ranks[prev]
            }
            _ => i + 1,
        };
        ranks.push(rank);
    }
    ranks
}

/// Every contestant's own clock in a contest: the contest's, and that of
/// each contestant timed apart from it (a late start, a pause of their own).
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) struct OwnClocks {
    contest: broccoli_server_sdk::types::ContestClock,
    by_user: HashMap<i32, broccoli_server_sdk::types::ContestClock>,
}

#[cfg(any(target_arch = "wasm32", test))]
impl OwnClocks {
    pub(crate) fn new(
        contest: broccoli_server_sdk::types::ContestClock,
        times: &HashMap<i32, broccoli_server_sdk::types::ParticipantTime>,
    ) -> Self {
        let by_user = times
            .iter()
            .map(|(user_id, time)| (*user_id, contest.for_participant(time)))
            .collect();
        OwnClocks { contest, by_user }
    }

    /// The contest's clock and its contestants' own, in two statements.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn read(host: &Host, contest_id: i32) -> Result<Self, SdkError> {
        let clock = broccoli_server_sdk::contest::clock(host, contest_id)?.clock;
        let times = broccoli_server_sdk::contest::participant_times(host, contest_id)?;
        Ok(OwnClocks::new(clock, &times))
    }

    fn of(&self, user_id: i32) -> &broccoli_server_sdk::types::ContestClock {
        self.by_user.get(&user_id).unwrap_or(&self.contest)
    }
}

/// The time, in whole seconds and never negative, of a submission made at
/// `created_ms` (epoch ms) on the clock of contestant `user_id` with
/// their own time: the elapsed milliseconds rounded half to
/// even, as a `float8` to `bigint` cast in SQL rounds them.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn elapsed_seconds(clocks: &OwnClocks, user_id: i32, created_ms: i64) -> i64 {
    let clock = clocks.of(user_id);
    ((clock.elapsed_ms(created_ms) as f64 / 1000.0).round_ties_even() as i64).max(0)
}

// Only constructed by the wasm32-gated `load_max_submission_scoreboard_cells`
// below.
#[cfg(target_arch = "wasm32")]
#[derive(Deserialize)]
struct MaxSubmissionScoreboardRow {
    user_id: i32,
    problem_id: i32,
    score: f64,
    score_created_ms: Option<i64>,
    max_score: Option<f64>,
}

// Only constructed by the wasm32-gated cell loaders below.
#[cfg(target_arch = "wasm32")]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ScoreboardCell {
    pub(crate) score: f64,
    pub(crate) score_time_seconds: i64,
    /// The maximum the cell's score was judged against, when the cell holds
    /// one judged result (`JUDGED_MAX_SCORE`). `None` for a cell scored now
    /// against the problem's current subtasks, or holding nothing: its
    /// maximum is the problem's current one.
    pub(crate) judged_max_score: Option<f64>,
}

// Only constructed by the wasm32-gated
// `load_best_tokened_or_last_scoreboard_cells` below.
#[cfg(target_arch = "wasm32")]
#[derive(Deserialize)]
struct ScoreboardSubmissionRow {
    user_id: i32,
    problem_id: i32,
    score: f64,
    created_ms: i64,
    max_score: Option<f64>,
}

// Only constructed by the wasm32-gated `load_sum_best_subtask_scoreboard_cells`
// below.
#[cfg(target_arch = "wasm32")]
#[derive(Deserialize)]
struct ScoreboardRatiosRow {
    user_id: i32,
    problem_id: i32,
    ratios: CaseRatios,
    created_ms: i64,
}

/// The runs a cell of the board reads under scoring `mode`: the FROM and
/// WHERE of a query over submission `s`, its current judgement `sj` and the
/// case ratios `cr` that judgement stored, every condition but which cells.
/// The caller appends `AND` conditions that choose the cells. Only a
/// standing result counts (`standing_result`): one in flight, or a system
/// error the retry may still take back, would read as 0. The board's
/// loaders and the run feed both read cells through it, so the feed counts
/// exactly the runs the board does.
///
/// - Best submission: judgements of the submission's current epoch that
///   hold a score.
/// - Best tokened or last: judgements of the current epoch.
/// - Sum of best subtasks: judgements whose attempt stored case ratios
///   (`JOIN_JUDGED_RATIOS`, keyed by the judgement's epoch).
#[cfg(target_arch = "wasm32")]
pub(crate) fn counted_runs_sql(mode: ScoringMode) -> String {
    let standing = standing_result("s");
    match mode {
        ScoringMode::MaxSubmission => format!(
            "submission s \
             JOIN submission_judgement sj \
               ON sj.submission_id = s.id \
              AND sj.is_current = TRUE \
              AND sj.judge_epoch = s.judge_epoch \
             LEFT {JOIN_JUDGED_RATIOS} \
             WHERE sj.score IS NOT NULL AND {standing}"
        ),
        ScoringMode::BestTokenedOrLast => format!(
            "submission s \
             JOIN submission_judgement sj \
               ON sj.submission_id = s.id \
              AND sj.is_current = TRUE \
              AND sj.judge_epoch = s.judge_epoch \
             LEFT {JOIN_JUDGED_RATIOS} \
             WHERE {standing}"
        ),
        ScoringMode::SumBestSubtask => format!(
            "submission s \
             JOIN submission_judgement sj \
               ON sj.submission_id = s.id \
              AND sj.is_current = TRUE \
             {JOIN_JUDGED_RATIOS} \
             WHERE {standing}"
        ),
    }
}

#[cfg(target_arch = "wasm32")]
fn load_max_submission_scoreboard_cells(
    host: &Host,
    contest_id: i32,
    user_ids: &[i32],
    problem_ids: &[i32],
) -> Result<HashMap<(i32, i32), ScoreboardCell>, SdkError> {
    if user_ids.is_empty() || problem_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let mut p = Params::new();
    let contest_placeholder = p.bind(contest_id);
    let user_placeholders: Vec<String> = user_ids.iter().map(|id| p.bind(*id)).collect();
    let problem_placeholders: Vec<String> = problem_ids.iter().map(|id| p.bind(*id)).collect();
    let score_epsilon_placeholder = p.bind(SCORE_EPSILON);
    let sql = format!(
        "WITH scored AS ( \
             SELECT s.user_id, s.problem_id, sj.score as score, \
                    {created} as created_ms, \
                    {JUDGED_MAX_SCORE} as max_score, s.id \
             FROM {counted} \
               AND s.contest_id = {} \
               AND s.user_id IN ({}) \
               AND s.problem_id IN ({}) \
         ), maxes AS ( \
             SELECT user_id, problem_id, MAX(score) as score \
             FROM scored \
             GROUP BY user_id, problem_id \
         ) \
         SELECT m.user_id, m.problem_id, m.score, \
                MIN(s.created_ms) FILTER \
                    (WHERE m.score > 0.0 AND s.score >= m.score - {eps}) \
                    as score_created_ms, \
                (ARRAY_AGG(s.max_score ORDER BY s.created_ms, s.id) \
                    FILTER (WHERE s.score >= m.score - {eps}))[1] as max_score \
         FROM maxes m \
         JOIN scored s ON s.user_id = m.user_id AND s.problem_id = m.problem_id \
         GROUP BY m.user_id, m.problem_id, m.score",
        contest_placeholder,
        user_placeholders.join(","),
        problem_placeholders.join(","),
        eps = score_epsilon_placeholder,
        counted = counted_runs_sql(ScoringMode::MaxSubmission),
        created = instant_ms_sql("s.created_at"),
    );
    let rows: Vec<MaxSubmissionScoreboardRow> = host.db.query_with_args(&sql, &p.into_args())?;
    let clock = OwnClocks::read(host, contest_id)?;
    Ok(rows
        .into_iter()
        .map(|r| {
            (
                (r.user_id, r.problem_id),
                ScoreboardCell {
                    score: r.score,
                    score_time_seconds: r
                        .score_created_ms
                        .map_or(0, |ms| elapsed_seconds(&clock, r.user_id, ms)),
                    judged_max_score: r.max_score,
                },
            )
        })
        .collect())
}

/// The submissions `user_ids` spent a token on in the contest, sorted, and
/// the contestants whose token record does not decode (the plugin log names
/// it): the board decides no cell of theirs.
#[cfg(target_arch = "wasm32")]
pub(crate) fn load_tokened(
    host: &Host,
    contest_id: i32,
    user_ids: &[i32],
) -> Result<(Vec<i32>, BTreeSet<i32>), SdkError> {
    let token_keys: Vec<String> = user_ids
        .iter()
        .map(|user_id| format!("tokens:{contest_id}:{user_id}"))
        .collect();
    let (token_states, broken) = crate::tokens::load_token_states(host, &token_keys)?;
    let undecided: BTreeSet<i32> = user_ids
        .iter()
        .zip(&token_keys)
        .filter(|(_, key)| broken.contains(key))
        .map(|(user_id, _)| *user_id)
        .collect();
    let mut tokened_submission_ids = Vec::new();
    for state in token_states.into_values() {
        tokened_submission_ids.extend(state.tokened_submission_ids);
    }
    tokened_submission_ids.sort_unstable();
    tokened_submission_ids.dedup();
    Ok((tokened_submission_ids, undecided))
}

#[cfg(target_arch = "wasm32")]
fn load_best_tokened_or_last_scoreboard_cells(
    host: &Host,
    contest_id: i32,
    user_ids: &[i32],
    problem_ids: &[i32],
) -> Result<ScoreboardCells, SdkError> {
    if user_ids.is_empty() || problem_ids.is_empty() {
        return Ok(ScoreboardCells::default());
    }

    let (tokened_submission_ids, undecided) = load_tokened(host, contest_id, user_ids)?;

    let mut p = Params::new();
    let contest_placeholder = p.bind(contest_id);
    let user_placeholders: Vec<String> = user_ids.iter().map(|id| p.bind(*id)).collect();
    let problem_placeholders: Vec<String> = problem_ids.iter().map(|id| p.bind(*id)).collect();
    let sql = format!(
        // Only a submission's standing result counts (`standing_result`): one
        // in flight, or a system error the retry may still take back, would
        // read as 0 and drop the cell until it is judged again. Gated, "last"
        // is the last submission that stands, so a cell keeps its known score
        // until the newer one does. `s.id DESC` breaks a same-created_at tie
        // deterministically (highest id = truly last).
        "SELECT DISTINCT ON (s.user_id, s.problem_id) \
                s.user_id, s.problem_id, \
                COALESCE(sj.score, 0.0) as score, \
                {created} as created_ms, \
                {JUDGED_MAX_SCORE} as max_score \
         FROM {counted} \
           AND s.contest_id = {} \
           AND s.user_id IN ({}) \
           AND s.problem_id IN ({}) \
         ORDER BY s.user_id, s.problem_id, s.created_at DESC, s.id DESC",
        contest_placeholder,
        user_placeholders.join(","),
        problem_placeholders.join(","),
        counted = counted_runs_sql(ScoringMode::BestTokenedOrLast),
        created = instant_ms_sql("s.created_at"),
    );
    let last_rows: Vec<ScoreboardSubmissionRow> = host.db.query_with_args(&sql, &p.into_args())?;

    let tokened_rows = if tokened_submission_ids.is_empty() {
        Vec::new()
    } else {
        let mut p = Params::new();
        let contest_placeholder = p.bind(contest_id);
        let user_placeholders: Vec<String> = user_ids.iter().map(|id| p.bind(*id)).collect();
        let problem_placeholders: Vec<String> = problem_ids.iter().map(|id| p.bind(*id)).collect();
        let tokened_placeholders: Vec<String> = tokened_submission_ids
            .iter()
            .map(|id| p.bind(*id))
            .collect();
        let sql = format!(
            // The same standing gate as the "last" query above: only a
            // tokened submission's standing result counts toward its best.
            "SELECT s.user_id, s.problem_id, \
                    COALESCE(sj.score, 0.0) as score, \
                    {created} as created_ms, \
                    {JUDGED_MAX_SCORE} as max_score \
             FROM {counted} \
               AND s.contest_id = {} \
               AND s.user_id IN ({}) \
               AND s.problem_id IN ({}) \
               AND s.id IN ({})",
            contest_placeholder,
            user_placeholders.join(","),
            problem_placeholders.join(","),
            tokened_placeholders.join(","),
            counted = counted_runs_sql(ScoringMode::BestTokenedOrLast),
            created = instant_ms_sql("s.created_at"),
        );
        host.db
            .query_with_args::<ScoreboardSubmissionRow>(&sql, &p.into_args())?
    };

    let clock = OwnClocks::read(host, contest_id)?;
    let mut last_by_cell: HashMap<(i32, i32), ScoreboardSubmissionRow> = HashMap::new();
    for row in last_rows {
        last_by_cell.insert((row.user_id, row.problem_id), row);
    }

    let mut tokened_by_cell: HashMap<(i32, i32), Vec<ScoreboardSubmissionRow>> = HashMap::new();
    for row in tokened_rows {
        tokened_by_cell
            .entry((row.user_id, row.problem_id))
            .or_default()
            .push(row);
    }

    let mut cells = HashMap::new();
    for &user_id in user_ids.iter().filter(|id| !undecided.contains(id)) {
        for &problem_id in problem_ids {
            let key = (user_id, problem_id);
            let tokened_best = tokened_by_cell
                .get(&key)
                .and_then(|rows| rows.iter().map(|row| row.score).reduce(f64::max))
                .unwrap_or(0.0);
            let last_score = last_by_cell.get(&key).map(|row| row.score).unwrap_or(0.0);
            let score = score_best_tokened_or_last(tokened_best, last_score);
            // The earliest submission holding the cell's score gives its
            // score time and the maximum it was judged against.
            let holder = tokened_by_cell
                .get(&key)
                .into_iter()
                .flatten()
                .chain(last_by_cell.get(&key))
                .filter(|row| row.score >= score - SCORE_EPSILON)
                .min_by_key(|row| row.created_ms);
            cells.insert(
                key,
                ScoreboardCell {
                    score,
                    score_time_seconds: holder.filter(|_| score > 0.0).map_or(0, |row| {
                        elapsed_seconds(&clock, row.user_id, row.created_ms)
                    }),
                    judged_max_score: holder.and_then(|row| row.max_score),
                },
            );
        }
    }

    Ok(ScoreboardCells { cells, undecided })
}

/// One submission's earliest elapsed seconds and its raw score per test case
/// id, the unit `load_sum_best_subtask_scoreboard_cells` picks the best of.
#[cfg(target_arch = "wasm32")]
type SubmissionScores = (i64, CaseRatios);

#[cfg(target_arch = "wasm32")]
fn load_sum_best_subtask_scoreboard_cells(
    host: &Host,
    contest_id: i32,
    user_ids: &[i32],
    problem_ids: &[i32],
) -> Result<HashMap<(i32, i32), ScoreboardCell>, SdkError> {
    if user_ids.is_empty() || problem_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let mut problem_subtasks: HashMap<i32, (Vec<TestCaseRow>, Vec<SubtaskDef>)> = HashMap::new();
    for &problem_id in problem_ids {
        let task_config = load_task_config(host, contest_id, problem_id)?;
        problem_subtasks.insert(
            problem_id,
            load_effective_subtasks(host, problem_id, &task_config)?,
        );
    }

    let mut p = Params::new();
    let contest_placeholder = p.bind(contest_id);
    let user_placeholders: Vec<String> = user_ids.iter().map(|id| p.bind(*id)).collect();
    let problem_placeholders: Vec<String> = problem_ids.iter().map(|id| p.bind(*id)).collect();
    let sql = format!(
        "SELECT s.user_id, s.problem_id, cr.ratios, \
                {created} as created_ms \
         FROM {counted} \
           AND s.contest_id = {} \
           AND s.user_id IN ({}) \
           AND s.problem_id IN ({}) \
         ORDER BY s.created_at ASC",
        contest_placeholder,
        user_placeholders.join(","),
        problem_placeholders.join(","),
        counted = counted_runs_sql(ScoringMode::SumBestSubtask),
        created = instant_ms_sql("s.created_at"),
    );
    let rows: Vec<ScoreboardRatiosRow> = host.db.query_with_args(&sql, &p.into_args())?;
    let clock = OwnClocks::read(host, contest_id)?;

    let mut submissions_by_cell: HashMap<(i32, i32), Vec<SubmissionScores>> = HashMap::new();
    for row in rows {
        submissions_by_cell
            .entry((row.user_id, row.problem_id))
            .or_default()
            .push((
                elapsed_seconds(&clock, row.user_id, row.created_ms),
                row.ratios,
            ));
    }

    let mut cells = HashMap::new();
    for &user_id in user_ids {
        for &problem_id in problem_ids {
            let Some((test_cases, subtask_defs)) = problem_subtasks.get(&problem_id) else {
                continue;
            };
            let submissions = submissions_by_cell
                .get(&(user_id, problem_id))
                .cloned()
                .unwrap_or_default();
            // Single source of truth for the score with score.rs's task-score
            // recompute (`sum_best_subtask_score`); the loop below only ADDS
            // score-time tracking (WHEN each subtask's best was reached), which
            // the task-score path does not compute.
            let score = crate::score::sum_best_subtask_score(
                subtask_defs,
                test_cases,
                submissions.iter().map(|(_, tc_scores)| tc_scores),
            );

            let mut best_by_subtask: Vec<(f64, Option<i64>)> = Vec::new();
            for (elapsed_seconds, tc_scores) in submissions {
                let subtask_scores = score_all_subtasks(subtask_defs, test_cases, &tc_scores);
                for (idx, subtask) in subtask_scores.iter().enumerate() {
                    if best_by_subtask.len() <= idx {
                        best_by_subtask.resize(idx + 1, (0.0, None));
                    }
                    let (best_score, best_time) = &mut best_by_subtask[idx];
                    if subtask.score > *best_score + SCORE_EPSILON {
                        *best_score = subtask.score;
                        *best_time = Some(elapsed_seconds);
                    } else if (subtask.score - *best_score).abs() < SCORE_EPSILON
                        && subtask.score > 0.0
                        && best_time
                            .map(|elapsed| elapsed_seconds < elapsed)
                            .unwrap_or(true)
                    {
                        *best_time = Some(elapsed_seconds);
                    }
                }
            }
            let score_time_seconds = if score > 0.0 {
                best_by_subtask
                    .iter()
                    .filter(|(score, _)| *score > 0.0)
                    .filter_map(|(_, elapsed)| *elapsed)
                    .max()
                    .unwrap_or(0)
            } else {
                0
            };
            cells.insert(
                (user_id, problem_id),
                ScoreboardCell {
                    score,
                    score_time_seconds,
                    // Scored now, against the problem's current subtasks.
                    judged_max_score: None,
                },
            );
        }
    }

    Ok(cells)
}

/// A board's cells, and the contestants whose cells cannot be decided (their
/// token record does not decode, which the plugin log names): their rows show
/// no score rather than a wrong one.
#[cfg(target_arch = "wasm32")]
#[derive(Default)]
pub(crate) struct ScoreboardCells {
    pub(crate) cells: HashMap<(i32, i32), ScoreboardCell>,
    pub(crate) undecided: BTreeSet<i32>,
}

#[cfg(target_arch = "wasm32")]
impl From<HashMap<(i32, i32), ScoreboardCell>> for ScoreboardCells {
    fn from(cells: HashMap<(i32, i32), ScoreboardCell>) -> Self {
        Self {
            cells,
            undecided: BTreeSet::new(),
        }
    }
}

/// Every cell of the board, sealed: the level a viewer reads the board at
/// (`BoardView::level`) opens them.
#[cfg(target_arch = "wasm32")]
pub(crate) fn load_scoreboard_cells(
    host: &Host,
    config: &ContestConfig,
    contest_id: i32,
    user_ids: &[i32],
    problem_ids: &[i32],
) -> Result<Sealed<ScoreboardCells>, SdkError> {
    let cells = match config.scoring_mode {
        ScoringMode::MaxSubmission => {
            load_max_submission_scoreboard_cells(host, contest_id, user_ids, problem_ids)
                .map(Into::into)
        }
        ScoringMode::SumBestSubtask => {
            load_sum_best_subtask_scoreboard_cells(host, contest_id, user_ids, problem_ids)
                .map(Into::into)
        }
        ScoringMode::BestTokenedOrLast => {
            load_best_tokened_or_last_scoreboard_cells(host, contest_id, user_ids, problem_ids)
        }
    };
    cells.map(Sealed::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_board_cell_is_solved_partial_or_rejected_by_its_score() {
        use broccoli_server_sdk::board_feed::CellStatus;
        let status = |tried, score| board_cell(tried, score, 100.0).status;
        assert_eq!(status(true, 100.0), CellStatus::Solved);
        assert_eq!(status(true, 37.5), CellStatus::Partial);
        assert_eq!(status(true, 0.0), CellStatus::Rejected);
        assert_eq!(status(false, 0.0), CellStatus::Untried);
        assert_eq!(board_cell(true, 37.5, 100.0).score, Some(37.5));
        assert_eq!(board_cell(false, 0.0, 100.0).score, None);
        // A problem worth nothing is never solved by scoring nothing.
        assert_eq!(board_cell(true, 0.0, 0.0).status, CellStatus::Rejected);
    }

    #[test]
    fn elapsed_seconds_leave_a_pause_out_and_round_half_to_even() {
        use broccoli_server_sdk::types::{ContestClock, ContestPause};
        let start = 1_700_000_000_000;
        let clock = ContestClock::new(
            start,
            start + 3_600_000,
            vec![ContestPause {
                started_ms: start + 600_000,
                ended_ms: Some(start + 1_800_000),
            }],
        );
        // Contestant 2 starts thirty minutes late; contestant 3 stood
        // paused alone for five minutes from forty minutes in.
        let times = HashMap::from([
            (
                2,
                broccoli_server_sdk::types::ParticipantTime {
                    start_offset_ms: 1_800_000,
                    ..Default::default()
                },
            ),
            (
                3,
                broccoli_server_sdk::types::ParticipantTime {
                    pauses: vec![ContestPause {
                        started_ms: start + 2_400_000,
                        ended_ms: Some(start + 2_700_000),
                    }],
                    ..Default::default()
                },
            ),
        ]);
        let clocks = OwnClocks::new(clock, &times);
        // Twenty minutes after the start, ten of them paused.
        assert_eq!(elapsed_seconds(&clocks, 1, start + 1_200_000), 600);
        // 1.5 s and 2.5 s round to 2 s, as a float8 to bigint cast does.
        assert_eq!(elapsed_seconds(&clocks, 1, start + 1_500), 2);
        assert_eq!(elapsed_seconds(&clocks, 1, start + 2_500), 2);
        assert_eq!(elapsed_seconds(&clocks, 1, start + 2_501), 3);
        // Before the start, never negative.
        assert_eq!(elapsed_seconds(&clocks, 1, start - 5_000), 0);
        // Thirty minutes late, so the pause before their start moves nothing:
        // forty minutes after the contest's start is ten of theirs.
        assert_eq!(elapsed_seconds(&clocks, 2, start + 2_400_000), 600);
        assert_eq!(elapsed_seconds(&clocks, 2, start + 1_000_000), 0);
        // Their own pause stops only their clock.
        assert_eq!(elapsed_seconds(&clocks, 3, start + 3_000_000), 1_500);
        assert_eq!(elapsed_seconds(&clocks, 1, start + 3_000_000), 1_800);
    }

    #[test]
    fn admins_can_view_full_scoreboard_in_any_phase() {
        for phase in ["before", "during", "after"] {
            assert!(full_scoreboard_visible_for_phase(
                phase,
                true,
                ScoreboardVisibility::AdminsOnly,
            ));
        }
    }

    #[test]
    fn combined_score_time_collapses_to_zero_under_equal_rank() {
        // EqualRank deliberately discards timing entirely, so every contestant
        // ties on the tiebreaker and ranking falls back to score alone.
        assert_eq!(
            combined_score_time_seconds(ScoreboardTiebreaker::EqualRank, &[10, 20, 30]),
            0
        );
    }

    #[test]
    fn combined_score_time_sums_or_maxes_according_to_the_tiebreaker() {
        let times = [10, 40, 25];
        assert_eq!(
            combined_score_time_seconds(ScoreboardTiebreaker::SumScoreTime, &times),
            75,
            "SumScoreTime must add every problem's score-time"
        );
        assert_eq!(
            combined_score_time_seconds(ScoreboardTiebreaker::MaxScoreTime, &times),
            40,
            "MaxScoreTime must take the single slowest, not the total"
        );
    }

    #[test]
    fn combined_score_time_of_no_solves_is_zero_for_every_tiebreaker() {
        // A contestant who has solved nothing has no score-times at all.
        // `MaxScoreTime` is the interesting one: `max()` on an empty slice is
        // `None`, and anything other than 0 here would rank a no-solve
        // contestant against solvers on a fabricated time.
        for tiebreaker in [
            ScoreboardTiebreaker::EqualRank,
            ScoreboardTiebreaker::SumScoreTime,
            ScoreboardTiebreaker::MaxScoreTime,
        ] {
            assert_eq!(combined_score_time_seconds(tiebreaker, &[]), 0);
        }
    }

    #[test]
    fn phase_after_reveals_full_scoreboard_even_without_view_all_or_all_contest_viewers() {
        assert!(full_scoreboard_visible_for_phase(
            "after",
            false,
            ScoreboardVisibility::AdminsOnly,
        ));
    }

    #[test]
    fn phase_before_and_during_stay_hidden_without_view_all_or_all_contest_viewers() {
        for phase in ["before", "during"] {
            assert!(!full_scoreboard_visible_for_phase(
                phase,
                false,
                ScoreboardVisibility::AdminsOnly,
            ));
        }
    }

    #[test]
    fn equal_rank_tiebreaker_ignores_score_time() {
        assert_eq!(
            compare_scoreboard_entries(
                100.0,
                600,
                "slow",
                100.0,
                60,
                "fast",
                ScoreboardTiebreaker::EqualRank
            ),
            std::cmp::Ordering::Greater
        );
        assert!(scoreboard_entries_tied(
            100.0,
            600,
            100.0,
            60,
            ScoreboardTiebreaker::EqualRank
        ));
    }

    #[test]
    fn time_tiebreakers_rank_faster_total_first() {
        assert_eq!(
            compare_scoreboard_entries(
                100.0,
                60,
                "fast",
                100.0,
                600,
                "slow",
                ScoreboardTiebreaker::MaxScoreTime
            ),
            std::cmp::Ordering::Less
        );
        assert!(!scoreboard_entries_tied(
            100.0,
            60,
            100.0,
            600,
            ScoreboardTiebreaker::MaxScoreTime
        ));
    }

    /// Sorts `(score, time, username)` rows as the board does and ranks them.
    fn board(
        rows: &[(f64, i64, &'static str)],
        tiebreaker: ScoreboardTiebreaker,
    ) -> Vec<(usize, &'static str)> {
        let mut rows = rows.to_vec();
        rows.sort_by(|a, b| compare_scoreboard_entries(a.0, a.1, a.2, b.0, b.1, b.2, tiebreaker));
        let keys: Vec<(f64, i64)> = rows.iter().map(|r| (r.0, r.1)).collect();
        competition_ranks(&keys, tiebreaker)
            .into_iter()
            .zip(rows.iter().map(|r| r.2))
            .collect()
    }

    /// IOI regulations: contestants with equal scores share a rank, and the
    /// next rank skips past them.
    #[test]
    fn equal_rank_shares_a_rank_and_skips_past_the_tie() {
        let rows = [
            (90.0, 10, "c"),
            (100.0, 500, "b"),
            (50.0, 1, "f"),
            (90.0, 900, "d"),
            (100.0, 20, "a"),
            (90.0, 5, "e"),
            (0.0, 0, "g"),
        ];
        assert_eq!(
            board(&rows, ScoreboardTiebreaker::EqualRank),
            vec![
                (1, "a"),
                (1, "b"),
                (3, "c"),
                (3, "d"),
                (3, "e"),
                (6, "f"),
                (7, "g")
            ]
        );
    }

    #[test]
    fn a_time_tiebreaker_orders_equal_scores_and_shares_only_equal_times() {
        let rows = [
            (100.0, 500, "a"),
            (100.0, 20, "b"),
            (90.0, 30, "c"),
            (90.0, 30, "d"),
            (90.0, 10, "e"),
        ];
        assert_eq!(
            board(&rows, ScoreboardTiebreaker::MaxScoreTime),
            vec![(1, "b"), (2, "a"), (3, "e"), (4, "c"), (4, "d")]
        );
    }

    /// Totals that differ only past the rounding the board shows tie.
    #[test]
    fn totals_equal_once_rounded_share_a_rank() {
        let a = crate::config::round_score(33.333_333_333_3 * 3.0);
        let b = crate::config::round_score(100.0);
        assert_eq!(
            competition_ranks(&[(a, 0), (b, 0)], ScoreboardTiebreaker::EqualRank),
            vec![1, 1]
        );
    }
}
