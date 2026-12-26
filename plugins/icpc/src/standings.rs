use std::collections::HashMap;

use broccoli_server_sdk::board_feed::{BoardCell, CellStatus};
use broccoli_server_sdk::prelude::{SubmissionLifecycle, UserIdentity, Verdict};
use broccoli_server_sdk::run_feed::{FeedRun, RunFeed, RunStatus};
use broccoli_server_sdk::sealed::{ResultsGate, Sealed};
use broccoli_server_sdk::types::ContestClock;
use serde::{Deserialize, Serialize};

use crate::config::ProblemState;

/// How a submission was judged.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RunResult {
    pub verdict: Option<Verdict>,
    pub status: SubmissionLifecycle,
    /// When the result landed, in epoch milliseconds; `None` while it waits.
    pub judged_at_ms: Option<i64>,
}

/// A submission as the database holds it, its result sealed until a
/// [`BoardGate`] says whether a viewer is shown it ([`open`](Self::open)).
#[derive(Debug, Clone)]
pub struct SealedSubmission {
    pub submission_id: i32,
    pub user_id: i32,
    pub problem_id: i32,
    /// When it was made, on its contestant's own contest clock.
    pub elapsed_ms: i64,
    /// When it was submitted, in epoch milliseconds.
    pub submitted_at_ms: i64,
    pub result: Sealed<RunResult>,
}

impl SealedSubmission {
    /// A submission judged `verdict`, for tests.
    #[cfg(test)]
    pub fn judged_as(
        submission_id: i32,
        user_id: i32,
        problem_id: i32,
        elapsed_ms: i64,
        status: SubmissionLifecycle,
        verdict: Option<Verdict>,
    ) -> Self {
        Self {
            submission_id,
            user_id,
            problem_id,
            elapsed_ms,
            submitted_at_ms: 0,
            result: Sealed::new(RunResult {
                verdict,
                status,
                judged_at_ms: None,
            }),
        }
    }

    /// The submission as the board behind `gate` shows it.
    pub fn open(&self, gate: BoardGate) -> StandingsSubmission {
        let opened = self.result.open(&gate, &MadeAt(self.elapsed_ms));
        StandingsSubmission {
            submission_id: self.submission_id,
            user_id: self.user_id,
            problem_id: self.problem_id,
            elapsed_ms: self.elapsed_ms,
            submitted_at_ms: self.submitted_at_ms,
            held_back: opened.is_none(),
            result: opened.filter(|r| r.status.is_terminal()).cloned(),
        }
    }
}

/// Every submission of `sealed` as the board behind `gate` shows it.
pub fn open_all(sealed: &[SealedSubmission], gate: BoardGate) -> Vec<StandingsSubmission> {
    sealed.iter().map(|s| s.open(gate)).collect()
}

/// A submission as one viewer's board shows it.
#[derive(Debug, Clone)]
pub struct StandingsSubmission {
    pub submission_id: i32,
    pub user_id: i32,
    pub problem_id: i32,
    /// When it was made, on its contestant's own contest clock.
    pub elapsed_ms: i64,
    /// When it was submitted, in epoch milliseconds.
    pub submitted_at_ms: i64,
    /// Its result; `None` while the viewer is shown none: it is held back
    /// from them, it is queued or being judged, or a system error the host
    /// may still retry shows it so.
    pub result: Option<RunResult>,
    /// The board holds its result back, whether or not it has one yet.
    pub held_back: bool,
}

/// When a submission was made on its contestant's contest clock, in
/// milliseconds: what a board's freeze decides by.
pub struct MadeAt(i64);

/// Which results a viewer's board shows: those of submissions made before the
/// freeze it is under, or all of them. The viewer's own submissions are no
/// exception, as on DOMjudge's team scoreboard: a row's results and its rank
/// come from the same submissions, so a team with a solve inside the window
/// never shows tied with teams on none. A team reads its own frozen-window
/// verdicts in its submission list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoardGate {
    frozen_from_ms: Option<i64>,
}

impl BoardGate {
    /// A live board: every result shows.
    pub const LIVE: Self = Self {
        frozen_from_ms: None,
    };

    /// A board frozen from `from_ms` of contest time on.
    pub const fn frozen_from(from_ms: i64) -> Self {
        Self {
            frozen_from_ms: Some(from_ms),
        }
    }
}

impl ResultsGate<MadeAt> for BoardGate {
    fn shows(&self, made_at: &MadeAt) -> bool {
        self.frozen_from_ms.is_none_or(|from| made_at.0 < from)
    }
}

/// Each (user, problem)'s state from the submissions whose result the board
/// shows; any other is no try yet ([`StandingsSubmission::result`]).
pub fn compute_problem_states(
    submissions: &[StandingsSubmission],
    count_compile_error: bool,
) -> HashMap<(i32, i32), ProblemState> {
    let mut grouped: HashMap<(i32, i32), Vec<(&StandingsSubmission, &RunResult)>> = HashMap::new();
    for submission in submissions {
        let Some(result) = &submission.result else {
            continue;
        };
        grouped
            .entry((submission.user_id, submission.problem_id))
            .or_default()
            .push((submission, result));
    }

    grouped
        .into_iter()
        .map(|(key, mut rows)| {
            rows.sort_by_key(|(row, _)| (row.elapsed_ms, row.submission_id));

            let accepted_index = rows
                .iter()
                .position(|(_, result)| result.verdict == Some(Verdict::Accepted));
            let solved = accepted_index.is_some();
            let solve_time_ms = accepted_index.map(|index| rows[index].0.elapsed_ms.max(0));
            let count_until = accepted_index.unwrap_or(rows.len());
            let attempts = rows
                .iter()
                .take(count_until)
                .filter(|(_, result)| is_penalty_attempt(result, count_compile_error))
                .count() as i32;

            (
                key,
                ProblemState {
                    attempts,
                    solved,
                    solve_time_ms,
                },
            )
        })
        .collect()
}

/// Count PENDING submissions per (user, problem), the "?" on a board (CCS
/// `num_pending`): every try the board shows no result of, held back by the
/// freeze or still being judged. Only problems NOT solved on the board
/// (`states`, from the same submissions) get pending markers: a solved
/// problem stays solved.
///
/// A frozen try counts whether it was judged a compile error, a system error
/// or anything else, so the frozen board never tells one result from another.
/// DOMjudge does the same, "to not leak any info", even when compile errors
/// cost no penalty. Whether a compile error costs a try shows at the reveal.
pub fn compute_pending(
    submissions: &[StandingsSubmission],
    states: &HashMap<(i32, i32), ProblemState>,
) -> HashMap<(i32, i32), i32> {
    let mut pending: HashMap<(i32, i32), i32> = HashMap::new();
    for s in submissions.iter().filter(|s| s.result.is_none()) {
        let key = (s.user_id, s.problem_id);
        let solved = states.get(&key).is_some_and(|st| st.solved);
        if !solved {
            *pending.entry(key).or_insert(0) += 1;
        }
    }
    pending
}

/// A team's standing on a board, ordered better first by the ICPC ranking
/// rules (World Finals rules, CCS specification, DOMjudge): more problems
/// solved, then less penalty time, then the earlier time of the last
/// accepted submission, then of the one before it, and so on. Solve times
/// compare in whole minutes from the contest start, the granularity the
/// board shows, so a viewer can check every place from the board itself.
/// Teams equal in all of these share a rank.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Score {
    pub solved: i32,
    pub penalty: i32,
    /// The minute of each solve, latest first.
    pub solve_minutes_latest_first: Vec<i32>,
}

impl Score {
    /// The score of one team from the states of its problems.
    pub fn from_states<'a>(
        states: impl IntoIterator<Item = &'a ProblemState>,
        penalty_minutes: i32,
    ) -> Self {
        let mut score = Self::default();
        for state in states.into_iter().filter(|state| state.solved) {
            score.add(state, penalty_minutes);
        }
        score.finish()
    }

    /// The score of `user_id` from per-(user, problem) states.
    pub fn of(
        states: &HashMap<(i32, i32), ProblemState>,
        user_id: i32,
        penalty_minutes: i32,
    ) -> Self {
        Self::from_states(
            states
                .iter()
                .filter(|((uid, _), _)| *uid == user_id)
                .map(|(_, state)| state),
            penalty_minutes,
        )
    }

    fn add(&mut self, state: &ProblemState, penalty_minutes: i32) {
        self.solved += 1;
        self.penalty += state.penalty_minutes(penalty_minutes);
        self.solve_minutes_latest_first
            .push(state.solve_time_ms.unwrap_or(0).div_euclid(60_000) as i32);
    }

    fn finish(mut self) -> Self {
        self.solve_minutes_latest_first
            .sort_unstable_by(|a, b| b.cmp(a));
        self
    }
}

impl Ord for Score {
    /// `Less` is the better standing.
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        other
            .solved
            .cmp(&self.solved)
            .then_with(|| self.penalty.cmp(&other.penalty))
            .then_with(|| {
                self.solve_minutes_latest_first
                    .cmp(&other.solve_minutes_latest_first)
            })
    }
}

impl PartialOrd for Score {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Each team's rank on the board, keyed by user id, from the results it
/// shows. Teams rank by [`Score`]; equal teams share a rank and the next rank
/// skips past them.
pub fn shared_board_ranks(
    submissions: &[StandingsSubmission],
    user_ids: &[i32],
    count_compile_error: bool,
    penalty_minutes: i32,
) -> HashMap<i32, usize> {
    let states = compute_problem_states(submissions, count_compile_error);
    let mut scores: HashMap<i32, Score> = user_ids
        .iter()
        .map(|&uid| (uid, Score::default()))
        .collect();
    for (&(user_id, _), state) in &states {
        if let Some(score) = scores.get_mut(&user_id)
            && state.solved
        {
            score.add(state, penalty_minutes);
        }
    }
    let scores: HashMap<i32, Score> = scores
        .into_iter()
        .map(|(uid, score)| (uid, score.finish()))
        .collect();
    ranks_by_score(&scores)
}

/// Each key's rank among `scores` by [`Score`]: equal scores share a rank
/// and the next rank skips past them, as every ICPC board ranks.
pub fn ranks_by_score<K: Copy + Eq + std::hash::Hash>(
    scores: &HashMap<K, Score>,
) -> HashMap<K, usize> {
    let mut ordered: Vec<&Score> = scores.values().collect();
    ordered.sort();
    scores
        .iter()
        .map(|(&key, score)| {
            let better = ordered.partition_point(|other| *other < score);
            (key, better + 1)
        })
        .collect()
}

/// One team's cell for one problem, as a board draws it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProblemCell {
    pub attempts: i32,
    pub solved: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub time: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub penalty: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub first_solve: Option<bool>,
    /// Tries on a not-yet-solved problem whose result the viewer is not
    /// shown: other teams' tries made during the freeze, whatever their
    /// result, and any try still awaiting one (`compute_pending`). The
    /// board shows "?". Absent when there are none.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub pending: Option<i32>,
}

/// The cell a team's state on a problem draws: solved (with its time and
/// penalty), attempted, pending, or `None` for a problem never tried.
/// `first_solve` marks the problem's first solver; it counts only on a solve.
pub fn problem_cell(
    state: &ProblemState,
    pending: Option<i32>,
    first_solve: bool,
    penalty_minutes: i32,
) -> Option<ProblemCell> {
    if state.solved {
        return Some(ProblemCell {
            attempts: state.attempts,
            solved: true,
            time: Some(state.solve_time_ms.unwrap_or(0).div_euclid(60_000) as i32),
            penalty: Some(state.penalty_minutes(penalty_minutes)),
            first_solve: first_solve.then_some(true),
            pending: None,
        });
    }
    (state.attempts > 0 || pending.is_some()).then_some(ProblemCell {
        attempts: state.attempts,
        solved: false,
        time: None,
        penalty: None,
        first_solve: None,
        pending,
    })
}

/// The broadcast board's cell for a team's cell on `/standings`
/// ([`problem_cell`]; `None` for a problem never tried): the same two
/// counts, rejected tries and tries whose result is not shown, in the
/// contest-neutral shape.
pub fn board_cell(cell: Option<&ProblemCell>) -> BoardCell {
    let Some(cell) = cell else {
        return BoardCell::untried();
    };
    let rejected = u32::try_from(cell.attempts).unwrap_or(0);
    let pending = cell
        .pending
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0);
    let status = if cell.solved {
        CellStatus::Solved
    } else if pending > 0 {
        CellStatus::Pending
    } else if rejected > 0 {
        CellStatus::Rejected
    } else {
        CellStatus::Untried
    };
    BoardCell {
        status,
        first_solve: cell.solved && cell.first_solve == Some(true),
        rejected,
        pending,
        solved_minute: cell.solved.then(|| cell.time.map(i64::from)).flatten(),
        score: None,
    }
}

/// How many teams solved and how many tried one problem, as the board's
/// summary row under the problem letters draws it ("solved / tried").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProblemStat {
    pub solved: i32,
    pub attempted: i32,
}

/// Counts each problem's solved and attempted teams from the cells the board
/// shows, so the counts see exactly what the rows see: on a frozen board a
/// solve inside the freeze stays pending (no solve), while its try shows as
/// an attempt, as the "?" cell already shows it. A team with any cell on a
/// problem attempted it; a solved cell solved it.
pub fn problem_stats<'a>(
    labels: &[String],
    rows: impl IntoIterator<Item = &'a HashMap<String, ProblemCell>>,
) -> HashMap<String, ProblemStat> {
    let mut stats: HashMap<String, ProblemStat> = labels
        .iter()
        .map(|label| (label.clone(), ProblemStat::default()))
        .collect();
    for cells in rows {
        for (label, cell) in cells {
            if let Some(stat) = stats.get_mut(label) {
                stat.attempted += 1;
                if cell.solved {
                    stat.solved += 1;
                }
            }
        }
    }
    stats
}

/// Owner of the "first to solve" balloon per problem: the contestant with the
/// earliest accepted solve the board shows, ties broken by the smaller
/// `user_id`. Returns `problem_id -> first-solver user_id`. A problem has no
/// first solver yet while another team's submission on it, made no later than
/// the earliest solve, is still being judged: it may turn out the first.
///
/// A problem's first solve is held while it is later than `settled_ms`, the
/// contest time every contestant's own clock has passed: a contestant who
/// started late could still solve it at an earlier time of theirs. With
/// nobody late, `settled_ms` is the contest time now, which every solve is at
/// or before. A larger offset set mid-contest lowers `settled_ms`, so a first
/// solve already shown can be held again until the new late starter's clock
/// passes it; organizers set offsets early for that reason.
///
/// The balloon is decided only from what every viewer of the board may see. A
/// contestant's own submissions during the freeze stay live on their row, but
/// another team may have solved the same problem earlier inside the freeze, so
/// an in-freeze solve earns no balloon until the board is revealed.
///
/// `restricted` is the private-standings contestant view, which loaded only the
/// viewer's own submissions. First-solve is a property of every team's data,
/// and announcing "you were first" would itself leak that no one else solved
/// the problem earlier, so the restricted view gets no balloons at all.
pub fn compute_first_solvers(
    submissions: &[StandingsSubmission],
    settled_ms: i64,
    count_compile_error: bool,
    restricted: bool,
) -> HashMap<i32, i32> {
    if restricted {
        return HashMap::new();
    }
    let states = compute_problem_states(submissions, count_compile_error);

    let mut best: HashMap<i32, (i64, i32)> = HashMap::new(); // problem_id -> (solve_ms, user_id)
    for (&(user_id, problem_id), state) in &states {
        if !state.solved {
            continue;
        }
        let solve_ms = state.solve_time_ms.unwrap_or(i64::MAX);
        best.entry(problem_id)
            .and_modify(|current| {
                if (solve_ms, user_id) < *current {
                    *current = (solve_ms, user_id);
                }
            })
            .or_insert((solve_ms, user_id));
    }

    // Another team's submission no later than the solve, still being judged,
    // may yet be the first solve: the balloon waits for it (DOMjudge). Few
    // submissions await a result at once, so each solve scans only those. One
    // the freeze holds back was made after every solve the board shows.
    let awaiting: Vec<&StandingsSubmission> = submissions
        .iter()
        .filter(|s| s.result.is_none() && !s.held_back)
        .collect();
    let undecided = |problem_id: i32, solve_ms: i64, solver: i32| {
        awaiting
            .iter()
            .any(|s| s.problem_id == problem_id && s.user_id != solver && s.elapsed_ms <= solve_ms)
    };
    best.into_iter()
        .filter(|&(problem_id, (solve_ms, user_id))| {
            solve_ms <= settled_ms && !undecided(problem_id, solve_ms, user_id)
        })
        .map(|(problem_id, (_, user_id))| (problem_id, user_id))
        .collect()
}

/// What one try on a problem shows in a team's cell's list of tries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum AttemptResult {
    Accepted,
    /// Judged and not accepted (a compile or system error too: its
    /// `verdict` says which, and `penalty` whether it cost a try).
    Rejected,
    /// No result the viewer is shown: still being judged, or made during a
    /// freeze the viewer's board is under.
    Pending,
}

/// One try in a team's cell, as the cell's list of tries draws it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Attempt {
    /// The contest minute it was made in, on the team's own clock, as a
    /// solve's time on the board.
    pub minute: i32,
    pub result: AttemptResult,
    /// The judged verdict; absent while the result is pending.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(type = "string", optional))]
    pub verdict: Option<Verdict>,
    /// Whether the try counts toward the cell: a rejected try before the
    /// first solve that the contest counts (`is_penalty_attempt`), or the
    /// first solve itself. Always false while pending.
    pub counts: bool,
    /// For organizers only, who may open the submission.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub submission_id: Option<i32>,
}

/// Every try one team made on one problem, oldest first, as the board shows
/// it: a try held back by the freeze or still being judged is pending,
/// exactly as the cell counts it ([`compute_pending`]). `submissions` are one
/// team's on one problem.
pub fn cell_attempts(
    submissions: &[StandingsSubmission],
    count_compile_error: bool,
) -> Vec<Attempt> {
    let mut rows: Vec<&StandingsSubmission> = submissions.iter().collect();
    rows.sort_by_key(|row| (row.elapsed_ms, row.submission_id));
    let mut solved = false;
    rows.into_iter()
        .map(|row| {
            let (result, verdict) = shown_result(row);
            let counts = !solved
                && row.result.as_ref().is_some_and(|judged| {
                    result == AttemptResult::Accepted
                        || is_penalty_attempt(judged, count_compile_error)
                });
            solved |= result == AttemptResult::Accepted;
            Attempt {
                minute: contest_minute(row),
                result,
                verdict,
                counts,
                submission_id: Some(row.submission_id),
            }
        })
        .collect()
}

/// The minute a submission was made in, on its team's own clock.
fn contest_minute(row: &StandingsSubmission) -> i32 {
    row.elapsed_ms.max(0).div_euclid(60_000) as i32
}

/// What the board shows of one submission: pending with no verdict when it
/// shows no result of it, else its result and verdict. The one rule both a
/// cell's tries and the run feed draw, so neither tells more than the cell's
/// "?".
fn shown_result(row: &StandingsSubmission) -> (AttemptResult, Option<Verdict>) {
    let Some(result) = &row.result else {
        return (AttemptResult::Pending, None);
    };
    let verdict = result
        .verdict
        .clone()
        .or_else(|| is_compile_error(result).then_some(Verdict::CompileError))
        .or_else(|| {
            (result.status == SubmissionLifecycle::SystemError).then_some(Verdict::SystemError)
        });
    if result.verdict == Some(Verdict::Accepted) {
        (AttemptResult::Accepted, verdict)
    } else {
        (AttemptResult::Rejected, verdict)
    }
}

/// The contest's run feed (`broccoli_server_sdk::run_feed`): the `limit`
/// latest runs of every team, latest first, each as the board shows it, as a
/// cell's tries do. A run made in the freeze stays pending, whatever its
/// result, until the board is revealed, and the feed says it holds results
/// back (`held_back`) while it does.
/// `first_solvers` is the board's ([`compute_first_solvers`]): the first
/// solver's earliest accepted run on the problem is its first solve.
/// `teams` names each team and `labels` each problem; `clock` is the
/// contest's own.
pub fn run_feed(
    submissions: &[StandingsSubmission],
    first_solvers: &HashMap<i32, i32>,
    teams: &HashMap<i32, &UserIdentity>,
    labels: &HashMap<i32, String>,
    clock: &ContestClock,
    limit: usize,
) -> RunFeed {
    let mut first_solve_runs: HashMap<i32, (i64, i32)> = HashMap::new();
    for row in submissions {
        if first_solvers.get(&row.problem_id) != Some(&row.user_id)
            || shown_result(row).0 != AttemptResult::Accepted
        {
            continue;
        }
        let at = (row.elapsed_ms, row.submission_id);
        first_solve_runs
            .entry(row.problem_id)
            .and_modify(|first| *first = (*first).min(at))
            .or_insert(at);
    }
    let held_back = submissions.iter().any(|row| row.held_back);
    let mut rows: Vec<&StandingsSubmission> = submissions.iter().collect();
    rows.sort_by_key(|row| std::cmp::Reverse((row.elapsed_ms, row.submission_id)));
    let runs = rows
        .into_iter()
        .take(limit)
        .map(|row| {
            let (result, verdict) = shown_result(row);
            let team = teams.get(&row.user_id);
            FeedRun {
                id: row.submission_id,
                user_id: row.user_id,
                username: team.map(|t| t.username.clone()).unwrap_or_default(),
                display_name: team
                    .map(|t| t.display_label().to_owned())
                    .unwrap_or_default(),
                problem_id: row.problem_id,
                label: labels.get(&row.problem_id).cloned().unwrap_or_default(),
                // The route reads the languages of the runs it serves.
                language: None,
                contest_seconds: row.elapsed_ms.max(0).div_euclid(1_000),
                at_seconds: clock
                    .elapsed_ms(row.submitted_at_ms)
                    .max(0)
                    .div_euclid(1_000),
                status: if row.result.is_some() {
                    RunStatus::Judged
                } else {
                    RunStatus::Pending
                },
                accepted: row
                    .result
                    .as_ref()
                    .map(|_| result == AttemptResult::Accepted),
                verdict,
                score: None,
                first_solve: first_solve_runs.get(&row.problem_id)
                    == Some(&(row.elapsed_ms, row.submission_id)),
                disqualified: false,
                submitted_at_ms: row.submitted_at_ms,
                judged_at_ms: row.result.as_ref().and_then(|r| r.judged_at_ms),
            }
        })
        .collect();
    RunFeed {
        held_back,
        runs,
        more: false,
    }
}

fn is_compile_error(result: &RunResult) -> bool {
    result.status == SubmissionLifecycle::CompilationError
        || result.verdict == Some(Verdict::CompileError)
}

fn is_penalty_attempt(result: &RunResult, count_compile_error: bool) -> bool {
    if result.status == SubmissionLifecycle::SystemError
        || result.verdict == Some(Verdict::SystemError)
    {
        return false;
    }

    if is_compile_error(result) {
        return count_compile_error;
    }

    // Cancelled joins Skipped as a non-attempt: neither was a real judged
    // attempt, so neither incurs an ICPC penalty (consistent with
    // Verdict::is_skipped_or_cancelled used elsewhere). A submission-level
    // Cancelled is not written on the current ICPC path, so this is hardening
    // against a future change rather than a live bug.
    !matches!(
        result.verdict,
        Some(Verdict::Accepted) | Some(Verdict::Skipped) | Some(Verdict::Cancelled)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tried(id: i32, minute: i64, verdict: Verdict) -> SealedSubmission {
        SealedSubmission::judged_as(
            id,
            1,
            10,
            minute * 60_000,
            SubmissionLifecycle::Judged,
            Some(verdict),
        )
    }

    /// The submissions as a live board shows them.
    fn live(subs: &[SealedSubmission]) -> Vec<StandingsSubmission> {
        open_all(subs, BoardGate::LIVE)
    }

    /// The submissions as a board frozen from `from_ms` on shows them.
    fn frozen_board(subs: &[SealedSubmission], from_ms: i64) -> Vec<StandingsSubmission> {
        open_all(subs, BoardGate::frozen_from(from_ms))
    }

    /// `row` with another result.
    fn with_result(
        row: SealedSubmission,
        status: SubmissionLifecycle,
        verdict: Option<Verdict>,
        judged_at_ms: Option<i64>,
    ) -> SealedSubmission {
        SealedSubmission {
            result: Sealed::new(RunResult {
                verdict,
                status,
                judged_at_ms,
            }),
            ..row
        }
    }

    fn by(user_id: i32, problem_id: i32, row: SealedSubmission) -> SealedSubmission {
        SealedSubmission {
            user_id,
            problem_id,
            ..row
        }
    }

    /// A run as `(id, status, accepted, verdict, first solve)`.
    type Shown = (i32, RunStatus, Option<bool>, Option<Verdict>, bool);

    fn feed(feed: &RunFeed) -> Vec<Shown> {
        feed.runs
            .iter()
            .map(|r| (r.id, r.status, r.accepted, r.verdict.clone(), r.first_solve))
            .collect()
    }

    fn feed_of(subs: &[StandingsSubmission], first: &HashMap<i32, i32>, limit: usize) -> RunFeed {
        let team = UserIdentity {
            user_id: 1,
            username: "team_one".into(),
            display_name: Some("Team One".into()),
        };
        let teams = HashMap::from([(1, &team)]);
        let labels = HashMap::from([(10, "A".to_owned()), (11, "B".to_owned())]);
        let clock = ContestClock::new(0, 300 * 60_000, Vec::new());
        run_feed(subs, first, &teams, &labels, &clock, limit)
    }

    /// A run of a team that started late, or was paused alone, stands on two
    /// clocks: its own, which the board counts by, and the contest's.
    #[test]
    fn a_run_carries_its_second_on_the_contests_own_clock_too() {
        let late = SealedSubmission {
            submitted_at_ms: 70 * 60_000,
            ..tried(1, 30, Verdict::Accepted)
        };
        let run = &feed_of(&live(&[late]), &HashMap::new(), 100).runs[0];
        assert_eq!((run.contest_seconds, run.at_seconds), (1_800, 4_200));
    }

    /// Each run carries its submit time, and its judged time only while its
    /// result shows: a run judged in the freeze gives no sign it was judged.
    #[test]
    fn the_run_feed_gives_a_judged_time_only_with_a_shown_result() {
        let at = |id, minute, verdict: Verdict, submitted_at_ms, judged_at_ms| SealedSubmission {
            submitted_at_ms,
            ..with_result(
                tried(id, minute, verdict.clone()),
                SubmissionLifecycle::Judged,
                Some(verdict),
                Some(judged_at_ms),
            )
        };
        let judging = with_result(
            tried(3, 100, Verdict::WrongAnswer),
            SubmissionLifecycle::Running,
            None,
            None,
        );
        let subs = vec![
            at(1, 10, Verdict::WrongAnswer, 1_000, 1_500),
            at(2, 250, Verdict::Accepted, 2_000, 2_500),
            SealedSubmission {
                submitted_at_ms: 3_000,
                ..judging
            },
        ];
        let first = HashMap::new();
        let times = |feed: &RunFeed| {
            feed.runs
                .iter()
                .map(|r| (r.id, r.submitted_at_ms, r.judged_at_ms))
                .collect::<Vec<_>>()
        };
        let frozen = feed_of(&frozen_board(&subs, 240 * 60_000), &first, 100);
        assert_eq!(
            times(&frozen),
            vec![(2, 2_000, None), (3, 3_000, None), (1, 1_000, Some(1_500))]
        );
        let revealed = feed_of(&live(&subs), &first, 100);
        assert_eq!(
            times(&revealed),
            vec![
                (2, 2_000, Some(2_500)),
                (3, 3_000, None),
                (1, 1_000, Some(1_500))
            ]
        );
    }

    /// The feed is latest first, and a run made in the freeze shows pending
    /// with no verdict, a solve as much as a wrong answer, so a frozen board's
    /// feed never tells more than its cells' "?". It says it holds results
    /// back while it does.
    #[test]
    fn the_run_feed_hides_every_result_made_in_the_freeze() {
        use RunStatus::{Judged, Pending};
        let judging = with_result(
            tried(4, 100, Verdict::WrongAnswer),
            SubmissionLifecycle::Running,
            None,
            None,
        );
        let subs = vec![
            by(1, 10, tried(1, 10, Verdict::WrongAnswer)),
            by(2, 10, tried(2, 20, Verdict::Accepted)),
            by(1, 10, tried(3, 30, Verdict::Accepted)),
            by(3, 11, judging),
            by(3, 11, tried(5, 250, Verdict::Accepted)),
            by(1, 11, tried(6, 260, Verdict::WrongAnswer)),
        ];
        let freeze = 240 * 60_000;
        let first = compute_first_solvers(&frozen_board(&subs, freeze), i64::MAX, false, false);
        let frozen = feed_of(&frozen_board(&subs, freeze), &first, 100);
        assert!(frozen.held_back);
        let accepted = Some(Verdict::Accepted);
        let wrong = Some(Verdict::WrongAnswer);
        assert_eq!(
            feed(&frozen),
            vec![
                (6, Pending, None, None, false),
                (5, Pending, None, None, false),
                (4, Pending, None, None, false),
                (3, Judged, Some(true), accepted.clone(), false),
                (2, Judged, Some(true), accepted.clone(), true),
                (1, Judged, Some(false), wrong.clone(), false),
            ]
        );
        let run = &frozen.runs[0];
        assert_eq!(
            (
                run.contest_seconds,
                run.user_id,
                run.username.as_str(),
                run.display_name.as_str(),
                run.problem_id,
                run.label.as_str(),
            ),
            (260 * 60, 1, "team_one", "Team One", 11, "B")
        );

        // Revealed, the freeze's results show, and the solve in it is the
        // problem's first. A run still judged is pending, and holds nothing
        // back.
        let first = compute_first_solvers(&live(&subs), i64::MAX, false, false);
        let revealed = feed_of(&live(&subs), &first, 3);
        assert!(!revealed.held_back);
        assert_eq!(
            feed(&revealed),
            vec![
                (6, Judged, Some(false), wrong, false),
                (5, Judged, Some(true), accepted, true),
                (4, Pending, None, None, false),
            ]
        );
    }

    /// Only the first solver's earliest solve carries the balloon: a second
    /// accepted run of the same team does not.
    #[test]
    fn a_board_cell_keeps_both_counts_of_the_standings_cell() {
        let cell = |attempts, solved, pending: Option<i32>| ProblemCell {
            attempts,
            solved,
            time: solved.then_some(37),
            penalty: solved.then_some(57),
            first_solve: solved.then_some(true),
            pending,
        };
        assert_eq!(board_cell(None), BoardCell::untried());
        let solved = board_cell(Some(&cell(1, true, None)));
        assert_eq!(solved.status, CellStatus::Solved);
        assert_eq!((solved.rejected, solved.pending), (1, 0));
        assert_eq!(solved.solved_minute, Some(37));
        assert!(solved.first_solve);
        // A frozen cell: four rejected before the freeze, one held.
        let frozen = board_cell(Some(&cell(4, false, Some(1))));
        assert_eq!(frozen.status, CellStatus::Pending);
        assert_eq!((frozen.rejected, frozen.pending), (4, 1));
        assert_eq!(frozen.solved_minute, None);
        assert!(!frozen.first_solve);
        let rejected = board_cell(Some(&cell(2, false, None)));
        assert_eq!(rejected.status, CellStatus::Rejected);
        assert_eq!(rejected.rejected, 2);
    }

    #[test]
    fn a_first_solve_is_marked_on_one_run() {
        let subs = vec![
            tried(1, 10, Verdict::Accepted),
            tried(2, 12, Verdict::Accepted),
        ];
        let first = compute_first_solvers(&live(&subs), i64::MAX, false, false);
        let marked: Vec<i32> = feed_of(&live(&subs), &first, 10)
            .runs
            .iter()
            .filter(|r| r.first_solve)
            .map(|r| r.id)
            .collect();
        assert_eq!(marked, vec![1]);
        assert!(
            feed_of(&live(&subs), &HashMap::new(), 10)
                .runs
                .iter()
                .all(|r| !r.first_solve)
        );
    }

    fn results(attempts: &[Attempt]) -> Vec<(i32, AttemptResult, bool)> {
        attempts
            .iter()
            .map(|a| (a.minute, a.result, a.counts))
            .collect()
    }

    #[test]
    fn a_cells_tries_count_as_the_cell_counts_them() {
        let compile_error = with_result(
            tried(2, 5, Verdict::WrongAnswer),
            SubmissionLifecycle::CompilationError,
            None,
            None,
        );
        let subs = vec![
            tried(4, 30, Verdict::Accepted),
            tried(1, 3, Verdict::WrongAnswer),
            compile_error,
            tried(5, 40, Verdict::WrongAnswer),
        ];
        let attempts = cell_attempts(&live(&subs), false);
        assert_eq!(
            results(&attempts),
            vec![
                (3, AttemptResult::Rejected, true),
                // A compile error the contest does not count.
                (5, AttemptResult::Rejected, false),
                (30, AttemptResult::Accepted, true),
                // After the solve, nothing counts.
                (40, AttemptResult::Rejected, false),
            ]
        );
        assert_eq!(attempts[1].verdict, Some(Verdict::CompileError));
        assert!(cell_attempts(&live(&subs), true)[1].counts);
    }

    /// A frozen board's list shows a try made in the freeze as pending,
    /// solve or not, with no verdict: the list never tells more than the
    /// cell's "?".
    #[test]
    fn a_frozen_cells_tries_hide_their_results() {
        let still_judging = with_result(
            tried(3, 20, Verdict::WrongAnswer),
            SubmissionLifecycle::Running,
            None,
            None,
        );
        let subs = vec![
            tried(1, 10, Verdict::WrongAnswer),
            still_judging,
            tried(7, 250, Verdict::Accepted),
        ];
        let attempts = cell_attempts(&frozen_board(&subs, 240 * 60_000), false);
        assert_eq!(
            results(&attempts),
            vec![
                (10, AttemptResult::Rejected, true),
                (20, AttemptResult::Pending, false),
                (250, AttemptResult::Pending, false),
            ]
        );
        assert!(attempts[1..].iter().all(|a| a.verdict.is_none()));
        // The live board shows the solve.
        assert_eq!(
            cell_attempts(&live(&subs), false)[2].result,
            AttemptResult::Accepted
        );
    }

    fn accepted(
        submission_id: i32,
        user_id: i32,
        problem_id: i32,
        minute: i64,
    ) -> SealedSubmission {
        SealedSubmission::judged_as(
            submission_id,
            user_id,
            problem_id,
            minute * 60_000,
            SubmissionLifecycle::Judged,
            Some(Verdict::Accepted),
        )
    }

    fn judged(
        submission_id: i32,
        user_id: i32,
        problem_id: i32,
        elapsed_ms: i64,
        verdict: Verdict,
    ) -> SealedSubmission {
        SealedSubmission::judged_as(
            submission_id,
            user_id,
            problem_id,
            elapsed_ms,
            SubmissionLifecycle::Judged,
            Some(verdict),
        )
    }

    /// The board order a set of ranks gives, best first, ties by user id.
    fn order(ranks: &HashMap<i32, usize>) -> Vec<(usize, i32)> {
        let mut order: Vec<(usize, i32)> = ranks.iter().map(|(&u, &r)| (r, u)).collect();
        order.sort();
        order
    }

    /// Equal solved and penalty: the earlier last accepted submission ranks
    /// higher (ICPC World Finals rules; CCS scoreboard; DOMjudge).
    #[test]
    fn a_tie_on_solved_and_penalty_breaks_by_the_earlier_last_solve() {
        // Team 1 solves at 10 and 50 (penalty 60), team 2 at 30 and 30
        // (penalty 60): team 2's last solve is earlier.
        let subs = [
            accepted(1, 1, 100, 10),
            accepted(2, 1, 101, 50),
            accepted(3, 2, 100, 30),
            accepted(4, 2, 101, 30),
        ];
        let ranks = shared_board_ranks(&live(&subs), &[1, 2], false, 20);
        assert_eq!(order(&ranks), vec![(1, 2), (2, 1)]);
    }

    /// Equal last solves: the second-to-last decides, and so on.
    #[test]
    fn a_tie_on_the_last_solve_breaks_by_the_one_before_it() {
        // Penalty 120 each, last solve 60 each; second-to-last 40 vs 50.
        let subs = [
            accepted(1, 1, 100, 20),
            accepted(2, 1, 101, 40),
            accepted(3, 1, 102, 60),
            accepted(4, 2, 100, 10),
            accepted(5, 2, 101, 50),
            accepted(6, 2, 102, 60),
        ];
        let ranks = shared_board_ranks(&live(&subs), &[2, 1], false, 20);
        assert_eq!(order(&ranks), vec![(1, 1), (2, 2)]);
    }

    /// The tie-break reads solve times, not each problem's penalty: a wrong
    /// try moves the penalty but not the time of the solve.
    #[test]
    fn the_tie_break_reads_solve_times_not_penalties() {
        // Team 1: A at 10 after one wrong try (30), B at 40: penalty 70.
        // Team 2: A at 30, B at 40: penalty 70. Last solves tie at 40; the
        // solves before them are at 10 and 30, so team 1 leads, though each
        // first problem's penalty is 30.
        let subs = [
            judged(1, 1, 100, 5 * 60_000, Verdict::WrongAnswer),
            accepted(2, 1, 100, 10),
            accepted(3, 1, 101, 40),
            accepted(4, 2, 100, 30),
            accepted(5, 2, 101, 40),
        ];
        let ranks = shared_board_ranks(&live(&subs), &[1, 2], false, 20);
        assert_eq!(order(&ranks), vec![(1, 1), (2, 2)]);
    }

    /// Solve times compare in whole minutes, as the board shows them: two
    /// solves in the same minute tie, and the teams share the rank.
    #[test]
    fn solves_in_the_same_minute_tie_and_share_the_rank() {
        let subs = [
            judged(1, 1, 100, 30 * 60_000 + 59_000, Verdict::Accepted),
            judged(2, 2, 100, 30 * 60_000 + 1_000, Verdict::Accepted),
            accepted(3, 3, 100, 31),
            accepted(4, 4, 100, 31),
            accepted(5, 5, 100, 45),
        ];
        let ranks = shared_board_ranks(&live(&subs), &[1, 2, 3, 4, 5, 6], false, 20);
        assert_eq!(
            order(&ranks),
            vec![(1, 1), (1, 2), (3, 3), (3, 4), (5, 5), (6, 6)]
        );
    }

    /// The full ICPC order over one board: solved, penalty, last solve,
    /// earlier solves, shared rank.
    #[test]
    fn a_board_orders_by_solved_then_penalty_then_solve_times_latest_first() {
        let subs = [
            // Team 10: three solved, penalty 100.
            accepted(1, 10, 100, 20),
            accepted(2, 10, 101, 30),
            accepted(3, 10, 102, 50),
            // Team 11: two solved, penalty 40 (last at 30).
            accepted(4, 11, 100, 10),
            accepted(5, 11, 101, 30),
            // Team 12: two solved, penalty 40: A at 15 after a wrong try
            // (35), B at 5 after a compile error, which costs nothing.
            judged(6, 12, 100, 60_000, Verdict::TimeLimitExceeded),
            accepted(7, 12, 100, 15),
            judged(8, 12, 101, 2 * 60_000, Verdict::CompileError),
            accepted(9, 12, 101, 5),
            // Team 13: two solved, penalty 40, last at 30, before it 10:
            // equal to team 11 in every respect.
            accepted(10, 13, 101, 10),
            accepted(11, 13, 100, 30),
            // Team 14: two solved, penalty 41.
            accepted(12, 14, 100, 1),
            accepted(13, 14, 101, 40),
            // Team 15: one solved.
            accepted(14, 15, 100, 1),
        ];
        let ranks = shared_board_ranks(&live(&subs), &[10, 11, 12, 13, 14, 15, 16], false, 20);
        assert_eq!(
            order(&ranks),
            vec![
                (1, 10),
                (2, 12),
                (3, 11),
                (3, 13),
                (5, 14),
                (6, 15),
                (7, 16)
            ]
        );
    }

    /// On a frozen board the tie-break reads only solves before the freeze.
    #[test]
    fn a_frozen_board_breaks_ties_by_solves_before_the_freeze_only() {
        // Before the freeze at 40: team 1 at 10 and 30, team 2 at 20 and 20,
        // both penalty 40; team 2 leads on its last solve. Team 1's solve
        // inside the freeze does not count yet.
        let subs = [
            accepted(1, 1, 100, 10),
            accepted(2, 1, 101, 30),
            accepted(3, 1, 102, 45),
            accepted(4, 2, 100, 20),
            accepted(5, 2, 101, 20),
        ];
        let frozen = shared_board_ranks(&frozen_board(&subs, 40 * 60_000), &[1, 2], false, 20);
        assert_eq!(order(&frozen), vec![(1, 2), (2, 1)]);
        let revealed = shared_board_ranks(&live(&subs), &[1, 2], false, 20);
        assert_eq!(order(&revealed), vec![(1, 1), (2, 2)]);
    }

    #[test]
    fn a_score_lists_its_solve_minutes_latest_first() {
        let subs = [
            judged(1, 1, 100, 3 * 60_000, Verdict::WrongAnswer),
            judged(2, 1, 100, 12 * 60_000 + 30_000, Verdict::Accepted),
            accepted(3, 1, 101, 47),
            accepted(4, 1, 102, 5),
            judged(5, 1, 103, 60_000, Verdict::WrongAnswer),
            accepted(6, 2, 100, 1),
        ];
        let states = compute_problem_states(&live(&subs), false);
        let score = Score::of(&states, 1, 20);
        assert_eq!(
            score,
            Score {
                solved: 3,
                penalty: 12 + 20 + 47 + 5,
                solve_minutes_latest_first: vec![47, 12, 5],
            }
        );
        assert!(score < Score::of(&states, 2, 20), "more solved is better");
    }

    /// Only a rejected judged try costs penalty: a system error is the
    /// judge's fault, and a skipped or cancelled run was never judged (CCS
    /// judgement types: JE and the like carry no penalty).
    #[test]
    fn system_errors_skips_and_cancels_cost_no_penalty_and_rejections_do() {
        let subs = [
            judged(1, 1, 100, 60_000, Verdict::SystemError),
            with_result(
                judged(2, 1, 100, 2 * 60_000, Verdict::SystemError),
                SubmissionLifecycle::SystemError,
                None,
                None,
            ),
            judged(3, 1, 100, 3 * 60_000, Verdict::Skipped),
            judged(4, 1, 100, 4 * 60_000, Verdict::Cancelled),
            judged(5, 1, 100, 5 * 60_000, Verdict::WrongAnswer),
            judged(6, 1, 100, 6 * 60_000, Verdict::TimeLimitExceeded),
            judged(7, 1, 100, 7 * 60_000, Verdict::MemoryLimitExceeded),
            judged(8, 1, 100, 8 * 60_000, Verdict::RuntimeError),
            judged(
                9,
                1,
                100,
                9 * 60_000,
                Verdict::Other("OutputLimitExceeded".into()),
            ),
            judged(10, 1, 100, 10 * 60_000, Verdict::Accepted),
        ];
        let state = &compute_problem_states(&live(&subs), false)[&(1, 100)];
        assert_eq!(state.attempts, 5);
        assert_eq!(state.penalty_minutes(20), 10 + 5 * 20);
    }

    /// Two first solves in the same millisecond: the balloon goes to one
    /// team, the smaller user id, so every viewer sees the same owner.
    #[test]
    fn problem_stats_count_solved_and_attempted_teams_from_the_visible_cells() {
        let solved = |s: bool| ProblemCell {
            attempts: 1,
            solved: s,
            time: s.then_some(10),
            penalty: s.then_some(10),
            first_solve: None,
            pending: None,
        };
        // A frozen try: no result shown, but the team tried.
        let pending = ProblemCell {
            attempts: 0,
            solved: false,
            time: None,
            penalty: None,
            first_solve: None,
            pending: Some(2),
        };
        let labels: Vec<String> = ["A", "B", "C"].map(String::from).to_vec();
        let rows: Vec<HashMap<String, ProblemCell>> = vec![
            HashMap::from([("A".into(), solved(true)), ("B".into(), solved(false))]),
            HashMap::from([("A".into(), solved(false)), ("B".into(), pending)]),
            HashMap::from([("A".into(), solved(true))]),
            HashMap::new(),
        ];
        let stats = problem_stats(&labels, &rows);
        assert_eq!(
            stats["A"],
            ProblemStat {
                solved: 2,
                attempted: 3
            }
        );
        assert_eq!(
            stats["B"],
            ProblemStat {
                solved: 0,
                attempted: 2
            }
        );
        assert_eq!(
            stats["C"],
            ProblemStat {
                solved: 0,
                attempted: 0
            }
        );
    }

    /// The summary row on a frozen board, through the same steps the
    /// standings route takes: a solve inside the freeze is no solve (it
    /// shows as a pending try), and a team whose only try is inside the
    /// freeze counts as having tried, as its "?" cell already shows. The
    /// unfrozen board (staff, or after the reveal) counts both solves.
    #[test]
    fn problem_stats_on_a_frozen_board_hide_solves_inside_the_freeze() {
        let freeze_start = 240 * 60_000;
        let subs = [
            accepted(1, 1, 100, 30), // team 1, before the freeze
            judged(2, 2, 100, 100 * 60_000, Verdict::WrongAnswer), // team 2 fails before
            accepted(3, 2, 100, 250), // ...and solves inside
            accepted(4, 3, 100, 260), // team 3 only tries inside
        ];
        let labels = vec!["A".to_string()];
        let board = |gate: BoardGate| {
            let shown = open_all(&subs, gate);
            let states = compute_problem_states(&shown, false);
            let pending = compute_pending(&shown, &states);
            let rows: Vec<HashMap<String, ProblemCell>> = [1, 2, 3, 4]
                .iter()
                .map(|&user| {
                    let key = (user, 100);
                    problem_cell(
                        &states.get(&key).cloned().unwrap_or_default(),
                        pending.get(&key).copied(),
                        false,
                        20,
                    )
                    .map(|cell| HashMap::from([("A".to_string(), cell)]))
                    .unwrap_or_default()
                })
                .collect();
            problem_stats(&labels, &rows)["A"]
        };
        assert_eq!(
            board(BoardGate::frozen_from(freeze_start)),
            ProblemStat {
                solved: 1,
                attempted: 3
            }
        );
        assert_eq!(
            board(BoardGate::LIVE),
            ProblemStat {
                solved: 3,
                attempted: 3
            }
        );
    }

    #[test]
    fn a_first_solve_tie_goes_to_one_team() {
        let subs = [accepted(1, 9, 100, 10), accepted(2, 4, 100, 10)];
        let first = compute_first_solvers(&live(&subs), i64::MAX, false, false);
        assert_eq!(first.get(&100), Some(&4));
    }

    /// A submission still being judged, at `status` (queued or in flight).
    fn awaiting(
        submission_id: i32,
        user_id: i32,
        problem_id: i32,
        minute: i64,
        status: SubmissionLifecycle,
    ) -> SealedSubmission {
        SealedSubmission::judged_as(
            submission_id,
            user_id,
            problem_id,
            minute * 60_000,
            status,
            None,
        )
    }

    /// A submission still being judged is no try yet: it costs no penalty
    /// and solves nothing, whatever verdict an earlier judgement left on it.
    #[test]
    fn a_submission_still_being_judged_is_no_try_and_no_solve() {
        let subs = [
            judged(1, 1, 100, 60_000, Verdict::WrongAnswer),
            with_result(
                awaiting(2, 1, 100, 2, SubmissionLifecycle::Running),
                SubmissionLifecycle::Running,
                Some(Verdict::Accepted),
                None,
            ),
            awaiting(3, 1, 100, 3, SubmissionLifecycle::Queued),
            awaiting(4, 1, 100, 4, SubmissionLifecycle::Pending),
            awaiting(5, 1, 100, 5, SubmissionLifecycle::Compiling),
        ];
        let state = &compute_problem_states(&live(&subs), true)[&(1, 100)];
        assert_eq!((state.solved, state.attempts), (false, 1));
        let ranks = shared_board_ranks(&live(&subs), &[1, 2], true, 20);
        assert_eq!(order(&ranks), vec![(1, 1), (1, 2)]);
    }

    /// A frozen board counts every try after the freeze as pending,
    /// including those still queued or being judged (CCS `num_pending`;
    /// DOMjudge counts unjudged submissions as pending).
    #[test]
    fn pending_counts_submissions_still_being_judged_after_the_freeze() {
        let freeze = [
            judged(1, 1, 200, 241 * 60_000, Verdict::WrongAnswer),
            awaiting(2, 1, 200, 242, SubmissionLifecycle::Queued),
            awaiting(3, 1, 200, 243, SubmissionLifecycle::Running),
            awaiting(4, 2, 200, 244, SubmissionLifecycle::Pending),
        ];
        let pending = compute_pending(&frozen_board(&freeze, 240 * 60_000), &HashMap::new());
        assert_eq!(pending.get(&(1, 200)), Some(&3));
        assert_eq!(pending.get(&(2, 200)), Some(&1));
    }

    /// Every try after the freeze is pending, whatever its result, so the
    /// frozen board never tells a compile error or a system error from any
    /// other verdict (DOMjudge shows them as pending "to not leak any
    /// info", even with `compile_penalty` off). Whether a compile error
    /// costs a try shows only at the reveal.
    #[test]
    fn a_compile_error_or_system_error_after_the_freeze_is_pending_like_any_try() {
        let ce = |submission_id, user_id, minute| {
            with_result(
                accepted(submission_id, user_id, 300, minute),
                SubmissionLifecycle::CompilationError,
                None,
                None,
            )
        };
        let freeze = [
            ce(1, 1, 241),
            judged(2, 1, 300, 242 * 60_000, Verdict::TimeLimitExceeded),
            ce(3, 1, 243),
            ce(4, 2, 244),
            SealedSubmission::judged_as(
                5,
                3,
                300,
                245 * 60_000,
                SubmissionLifecycle::SystemError,
                Some(Verdict::SystemError),
            ),
        ];
        let pending = compute_pending(&frozen_board(&freeze, 240 * 60_000), &HashMap::new());
        assert_eq!(pending.get(&(1, 300)), Some(&3));
        assert_eq!(pending.get(&(2, 300)), Some(&1), "a lone compile error");
        assert_eq!(pending.get(&(3, 300)), Some(&1), "a system error");
    }

    /// A submission made before the freeze that has no result yet is
    /// pending too (DOMjudge counts every submission without a result as
    /// pending), on a frozen board and a live one alike; once judged it
    /// shows its result.
    #[test]
    fn a_submission_before_the_freeze_still_being_judged_is_pending() {
        let subs = [
            judged(1, 1, 100, 10 * 60_000, Verdict::WrongAnswer),
            awaiting(2, 1, 100, 11, SubmissionLifecycle::Running),
            judged(3, 2, 100, 12 * 60_000, Verdict::Accepted),
            awaiting(4, 2, 100, 13, SubmissionLifecycle::Queued),
            judged(5, 3, 100, 14 * 60_000, Verdict::WrongAnswer),
        ];
        let states = compute_problem_states(&live(&subs), false);
        let pending = compute_pending(&live(&subs), &states);
        assert_eq!(pending.get(&(1, 100)), Some(&1));
        assert_eq!(pending.get(&(2, 100)), None, "solved: no pending");
        assert_eq!(pending.get(&(3, 100)), None, "judged: no pending");
    }

    /// The first solve of a problem is decided only once every other team's
    /// earlier submission on it has a result (DOMjudge): one still being
    /// judged may turn out to be an earlier solve. A later one, or the
    /// solver's own, holds nothing back.
    #[test]
    fn a_first_solve_waits_while_another_teams_earlier_submission_is_judged() {
        let subs = [
            // Problem 100: team 8 solves at 30; team 9 submitted at 20 and is
            // still being judged.
            accepted(1, 8, 100, 30),
            awaiting(2, 9, 100, 20, SubmissionLifecycle::Running),
            // Problem 101: team 8 solves at 40; team 9's submission at 50
            // comes after it.
            accepted(3, 8, 101, 40),
            awaiting(4, 9, 101, 50, SubmissionLifecycle::Queued),
            // Problem 102: team 7 solves at 25 with its own earlier
            // submission still being judged.
            awaiting(5, 7, 102, 10, SubmissionLifecycle::Pending),
            accepted(6, 7, 102, 25),
            // Problem 103: team 9's earlier submission was judged wrong, so
            // team 8's solve is first.
            judged(7, 9, 103, 5 * 60_000, Verdict::WrongAnswer),
            accepted(8, 8, 103, 15),
        ];
        let first = compute_first_solvers(&live(&subs), i64::MAX, false, false);
        let mut first: Vec<(i32, i32)> = first.into_iter().collect();
        first.sort();
        assert_eq!(first, vec![(101, 8), (102, 7), (103, 8)]);

        // Once team 9's submission on 100 is judged an earlier solve, the
        // balloon is team 9's.
        let judged_now = [accepted(1, 8, 100, 30), accepted(2, 9, 100, 20)];
        let first = compute_first_solvers(&live(&judged_now), i64::MAX, false, false);
        assert_eq!(first.get(&100), Some(&9));
    }

    /// On a frozen board a submission after the freeze holds no balloon
    /// back: the balloons come from what was before it.
    #[test]
    fn a_submission_judged_after_the_freeze_holds_no_balloon_back() {
        let subs = [
            accepted(1, 8, 100, 30),
            awaiting(2, 9, 100, 245, SubmissionLifecycle::Running),
        ];
        let first =
            compute_first_solvers(&frozen_board(&subs, 240 * 60_000), i64::MAX, false, false);
        assert_eq!(first.get(&100), Some(&8));
    }

    #[test]
    fn shared_board_ranks_ties_share_a_rank_and_the_next_rank_skips() {
        let subs = [
            accepted(1, 1, 100, 10),
            accepted(2, 2, 100, 10),
            accepted(3, 3, 100, 30),
        ];
        let ranks = shared_board_ranks(&live(&subs), &[1, 2, 3, 4], false, 20);
        assert_eq!(ranks[&1], 1);
        assert_eq!(ranks[&2], 1);
        assert_eq!(ranks[&3], 3);
        assert_eq!(ranks[&4], 4, "a team with nothing solved still ranks last");
    }

    #[test]
    fn shared_board_ranks_ignore_every_submission_inside_the_freeze() {
        // Team 2 solves two problems inside the freeze; on the frozen board
        // every viewer shares, team 1's earlier solve still leads.
        let subs = [
            accepted(1, 1, 100, 10),
            accepted(2, 2, 100, 50),
            accepted(3, 2, 101, 55),
        ];
        let ranks = shared_board_ranks(&frozen_board(&subs, 40 * 60_000), &[1, 2], false, 20);
        assert_eq!((ranks[&1], ranks[&2]), (1, 2));
    }

    #[test]
    fn current_wrong_judgement_overrides_stale_solved_storage_shape() {
        let states = compute_problem_states(
            &live(&[SealedSubmission::judged_as(
                1,
                1,
                100,
                10 * 60_000,
                SubmissionLifecycle::Judged,
                Some(Verdict::WrongAnswer),
            )]),
            false,
        );

        let state = states.get(&(1, 100)).expect("state should exist");
        assert!(!state.solved);
        assert_eq!(state.attempts, 1);
        assert_eq!(state.solve_time_ms, None);
    }

    #[test]
    fn accepted_penalty_uses_submission_elapsed_time_and_prior_attempts() {
        let states = compute_problem_states(
            &live(&[
                SealedSubmission::judged_as(
                    1,
                    1,
                    100,
                    3 * 60_000,
                    SubmissionLifecycle::Judged,
                    Some(Verdict::WrongAnswer),
                ),
                SealedSubmission::judged_as(
                    2,
                    1,
                    100,
                    10 * 60_000,
                    SubmissionLifecycle::Judged,
                    Some(Verdict::Accepted),
                ),
                SealedSubmission::judged_as(
                    3,
                    1,
                    100,
                    20 * 60_000,
                    SubmissionLifecycle::Judged,
                    Some(Verdict::WrongAnswer),
                ),
            ]),
            false,
        );

        let state = states.get(&(1, 100)).expect("state should exist");
        assert!(state.solved);
        assert_eq!(state.attempts, 1);
        assert_eq!(state.solve_time_ms, Some(10 * 60_000));
    }

    #[test]
    fn compile_errors_follow_contest_counting_config() {
        let row = SealedSubmission::judged_as(
            1,
            1,
            100,
            60_000,
            SubmissionLifecycle::CompilationError,
            None,
        );

        let ignored = compute_problem_states(&live(std::slice::from_ref(&row)), false);
        assert_eq!(ignored.get(&(1, 100)).unwrap().attempts, 0);

        let counted = compute_problem_states(&live(&[row]), true);
        assert_eq!(counted.get(&(1, 100)).unwrap().attempts, 1);
    }

    #[test]
    fn pending_counts_only_unsolved_and_ignores_system_error() {
        // pre-freeze: user 1 already solved problem 100.
        let pre = compute_problem_states(
            &live(&[SealedSubmission::judged_as(
                1,
                1,
                100,
                5 * 60_000,
                SubmissionLifecycle::Judged,
                Some(Verdict::Accepted),
            )]),
            false,
        );
        // during freeze: one sub on the solved 100 (ignored), and on unsolved 200 a
        // WA and a SystemError (both count).
        let freeze = vec![
            SealedSubmission::judged_as(
                2,
                1,
                100,
                290 * 60_000,
                SubmissionLifecycle::Judged,
                Some(Verdict::WrongAnswer),
            ),
            SealedSubmission::judged_as(
                3,
                1,
                200,
                291 * 60_000,
                SubmissionLifecycle::Judged,
                Some(Verdict::WrongAnswer),
            ),
            SealedSubmission::judged_as(
                4,
                1,
                200,
                292 * 60_000,
                SubmissionLifecycle::SystemError,
                Some(Verdict::SystemError),
            ),
        ];
        let pending = compute_pending(&frozen_board(&freeze, 240 * 60_000), &pre);
        assert_eq!(pending.get(&(1, 100)), None, "solved problem: no pending");
        assert_eq!(
            pending.get(&(1, 200)),
            Some(&2),
            "two pending (the WA and the SystemError)"
        );
    }

    #[test]
    fn a_frozen_window_freezes_the_viewers_own_submissions_too() {
        let gate = BoardGate::frozen_from(240 * 60_000);
        let during = SealedSubmission::judged_as(
            7,
            7,
            1,
            250 * 60_000,
            SubmissionLifecycle::Judged,
            Some(Verdict::Accepted),
        );
        // Whoever views the board, a submission inside the window is pending.
        assert!(during.open(gate).result.is_none());
        // A submission before the window counts.
        let pre = SealedSubmission {
            elapsed_ms: 100 * 60_000,
            ..during.clone()
        };
        assert!(pre.open(gate).result.is_some());
        // An unfrozen board counts everything.
        assert!(during.open(BoardGate::LIVE).result.is_some());
    }

    #[test]
    fn first_solver_is_the_globally_earliest_accepted() {
        // Two teams solved problem 100; user 8 solved it earlier than user 7.
        let first = compute_first_solvers(
            &live(&[
                SealedSubmission::judged_as(
                    1,
                    7,
                    100,
                    30 * 60_000,
                    SubmissionLifecycle::Judged,
                    Some(Verdict::Accepted),
                ),
                SealedSubmission::judged_as(
                    2,
                    8,
                    100,
                    10 * 60_000,
                    SubmissionLifecycle::Judged,
                    Some(Verdict::Accepted),
                ),
                // user 7 also solved problem 200 (only solver) -> first there.
                SealedSubmission::judged_as(
                    3,
                    7,
                    200,
                    40 * 60_000,
                    SubmissionLifecycle::Judged,
                    Some(Verdict::Accepted),
                ),
            ]),
            i64::MAX,
            false,
            false,
        );

        assert_eq!(first.get(&100), Some(&8), "user 8 solved 100 first");
        assert_eq!(
            first.get(&200),
            Some(&7),
            "user 7 is the only solver of 200"
        );
    }

    #[test]
    fn a_first_solve_waits_until_every_contestants_clock_has_passed_it() {
        // Solved at minute 20. A contestant 30 minutes late is at their own
        // minute 15 when the contest is at minute 45: they could still solve
        // it earlier, so nobody is first yet. Five minutes on, it stands.
        let solve = [SealedSubmission::judged_as(
            1,
            7,
            100,
            20 * 60_000,
            SubmissionLifecycle::Judged,
            Some(Verdict::Accepted),
        )];
        let held = compute_first_solvers(&live(&solve), 15 * 60_000, false, false);
        assert!(held.is_empty(), "{held:?}");
        let stands = compute_first_solvers(&live(&solve), 20 * 60_000, false, false);
        assert_eq!(stands.get(&100), Some(&7));
    }

    #[test]
    fn restricted_view_never_flags_a_first_solve() {
        // The private-standings restricted view loaded only the viewer's (user 7)
        // own submissions. Even though user 7 solved problem 100, first-solve is a
        // global property that someone else may already own - so the restricted
        // path must NOT crown the viewer. Suppressed entirely -> empty map.
        let first = compute_first_solvers(
            &live(&[SealedSubmission::judged_as(
                1,
                7,
                100,
                30 * 60_000,
                SubmissionLifecycle::Judged,
                Some(Verdict::Accepted),
            )]),
            i64::MAX,
            false,
            true,
        );
        assert!(
            first.is_empty(),
            "restricted view must not flag any first solve, got {first:?}"
        );
    }

    #[test]
    fn an_in_freeze_solve_earns_no_balloon_while_frozen() {
        let accepted = |submission_id, user_id, elapsed_ms| {
            SealedSubmission::judged_as(
                submission_id,
                user_id,
                100,
                elapsed_ms,
                SubmissionLifecycle::Judged,
                Some(Verdict::Accepted),
            )
        };
        let freeze_start = 240 * 60_000;
        // The viewer (user 7) solved inside the freeze, and its own solve is in
        // its live set; user 8 solved earlier, also inside the freeze.
        let viewers_live = [accepted(2, 7, 250 * 60_000)];
        let frozen = compute_first_solvers(
            &frozen_board(&viewers_live, freeze_start),
            i64::MAX,
            false,
            false,
        );
        assert!(frozen.is_empty(), "no balloon while frozen: {frozen:?}");

        // Revealed: everyone's solves count and the true first solver wins.
        let all = [accepted(1, 8, 245 * 60_000), accepted(2, 7, 250 * 60_000)];
        let revealed = compute_first_solvers(&live(&all), i64::MAX, false, false);
        assert_eq!(revealed.get(&100), Some(&8));
    }

    /// What one submission may turn out as, by status and verdict.
    fn every_outcome() -> Vec<(SubmissionLifecycle, Option<Verdict>)> {
        vec![
            (SubmissionLifecycle::Judged, Some(Verdict::Accepted)),
            (SubmissionLifecycle::Judged, Some(Verdict::WrongAnswer)),
            (SubmissionLifecycle::CompilationError, None),
            (SubmissionLifecycle::SystemError, None),
            (SubmissionLifecycle::Running, None),
        ]
    }

    /// Everything a board split at minute 240 shows of `subs`, as the
    /// `/standings`, `/cell` and `/runs` routes compute it.
    fn shown_on_the_frozen_board(subs: &[SealedSubmission]) -> String {
        let subs = &frozen_board(subs, 240 * 60_000);
        let states = compute_problem_states(subs, false);
        let pending = compute_pending(subs, &states);
        let first = compute_first_solvers(subs, i64::MAX, false, false);
        let ranks = shared_board_ranks(subs, &[1, 2], false, 20);
        let mut shown = format!("{first:?} {:?}", feed_of(subs, &first, 10));
        for team in [1, 2] {
            let own: Vec<_> = subs.iter().filter(|s| s.user_id == team).cloned().collect();
            let key = (team, 10);
            let cell = problem_cell(
                &states.get(&key).cloned().unwrap_or_default(),
                pending.get(&key).copied(),
                first.get(&10) == Some(&team),
                20,
            );
            shown += &format!("{cell:?} {} {:?}", ranks[&team], cell_attempts(&own, false));
        }
        shown
    }

    /// A try that ended without a verdict says why it was rejected, and one
    /// that was judged gives its own verdict.
    #[test]
    fn a_shown_try_names_the_verdict_it_ended_with() {
        for (status, verdict, shown) in [
            (
                SubmissionLifecycle::CompilationError,
                None,
                Some(Verdict::CompileError),
            ),
            (
                SubmissionLifecycle::SystemError,
                None,
                Some(Verdict::SystemError),
            ),
            (
                SubmissionLifecycle::Judged,
                Some(Verdict::WrongAnswer),
                Some(Verdict::WrongAnswer),
            ),
            (SubmissionLifecycle::Judged, None, None),
        ] {
            let row = with_result(tried(1, 10, Verdict::Accepted), status, verdict, None);
            let attempts = cell_attempts(&live(&[row]), false);
            assert_eq!(attempts[0].result, AttemptResult::Rejected, "{status:?}");
            assert_eq!(attempts[0].verdict, shown, "{status:?}");
        }
    }

    /// Whatever a team's tries before the freeze came to, the result of a try
    /// inside it changes nothing any viewer of the frozen board is shown.
    #[test]
    fn no_result_inside_the_freeze_shows_on_the_frozen_board() {
        let outcomes = every_outcome();
        let at =
            |id: i32, team: i32, minute: i64, outcome: &(SubmissionLifecycle, Option<Verdict>)| {
                let sealed = SealedSubmission {
                    user_id: team,
                    ..tried(id, minute, Verdict::Accepted)
                };
                with_result(
                    sealed,
                    outcome.0,
                    outcome.1.clone(),
                    (outcome.0 != SubmissionLifecycle::Running).then_some(i64::from(id)),
                )
            };
        for a in &outcomes {
            for b in &outcomes {
                let boards: Vec<String> = outcomes
                    .iter()
                    .flat_map(|c| outcomes.iter().map(move |d| (c, d)))
                    .map(|(c, d)| {
                        shown_on_the_frozen_board(&[
                            at(1, 1, 100, a),
                            at(2, 2, 200, b),
                            at(3, 1, 240, c),
                            at(4, 2, 250, d),
                        ])
                    })
                    .collect();
                for board in &boards {
                    assert_eq!(board, &boards[0], "after {a:?} and {b:?}");
                }
            }
        }
    }
}
