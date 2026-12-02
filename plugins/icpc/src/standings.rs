use std::collections::HashMap;

use broccoli_server_sdk::prelude::Verdict;
use serde::Serialize;

use crate::config::ProblemState;

#[derive(Debug, Clone)]
pub struct StandingsSubmission {
    pub submission_id: i32,
    pub user_id: i32,
    pub problem_id: i32,
    pub verdict: Option<Verdict>,
    pub status: String,
    pub elapsed_ms: i64,
}

pub fn compute_problem_states(
    submissions: &[StandingsSubmission],
    count_compile_error: bool,
) -> HashMap<(i32, i32), ProblemState> {
    let mut grouped: HashMap<(i32, i32), Vec<&StandingsSubmission>> = HashMap::new();
    for submission in submissions {
        grouped
            .entry((submission.user_id, submission.problem_id))
            .or_default()
            .push(submission);
    }

    grouped
        .into_iter()
        .map(|(key, mut rows)| {
            rows.sort_by_key(|row| (row.elapsed_ms, row.submission_id));

            let accepted_index = rows
                .iter()
                .position(|row| row.verdict == Some(Verdict::Accepted));
            let solved = accepted_index.is_some();
            let solve_time_ms = accepted_index.map(|index| rows[index].elapsed_ms.max(0));
            let count_until = accepted_index.unwrap_or(rows.len());
            let attempts = rows
                .iter()
                .take(count_until)
                .filter(|row| is_penalty_attempt(row, count_compile_error))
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

/// Count PENDING submissions per (user, problem) made during the freeze window,
/// for the frozen contestant view. Only problems NOT already solved before the
/// freeze get pending markers (a solved problem stays solved; a frozen submission
/// on it is irrelevant). SystemError submissions are ignored - they are a judge
/// fault, not the team's attempt, and will be re-judged.
pub fn compute_pending(
    freeze_submissions: &[StandingsSubmission],
    pre_freeze_states: &HashMap<(i32, i32), ProblemState>,
) -> HashMap<(i32, i32), i32> {
    let mut pending: HashMap<(i32, i32), i32> = HashMap::new();
    for s in freeze_submissions {
        if s.status == "SystemError" || s.verdict == Some(Verdict::SystemError) {
            continue;
        }
        let key = (s.user_id, s.problem_id);
        let solved = pre_freeze_states
            .get(&key)
            .map(|st| st.solved)
            .unwrap_or(false);
        if !solved {
            *pending.entry(key).or_insert(0) += 1;
        }
    }
    pending
}

/// Whether a submission counts toward a board's results, rather than showing
/// as pending: it was made before the freeze window (`freeze_start_ms`,
/// `i64::MAX` when the board is not frozen). The viewer's own submissions are
/// no exception, as on DOMjudge's team scoreboard: a row's results and its
/// rank come from the same submissions, so a team with a solve inside the
/// window never shows tied with teams on none. A team reads its own
/// frozen-window verdicts in its submission list.
pub fn counts_as_live(sub: &StandingsSubmission, freeze_start_ms: i64) -> bool {
    sub.elapsed_ms < freeze_start_ms
}

/// A team's standing on a board, ordered better first by the ICPC ranking
/// rules (World Finals rules, CCS specification, DOMjudge): more problems
/// solved, then less penalty time, then the earlier time of the last
/// accepted submission, then of the one before it, and so on. Solve times
/// compare in whole minutes from the contest start, the granularity the
/// board shows, so a viewer can check every place from the board itself.
/// Teams equal in all of these share a rank.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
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

/// Each team's rank on the board every viewer of it may see, keyed by user
/// id: submissions made before `freeze_start_ms` (`i64::MAX` when the board
/// is not frozen) only, so a contestant's own frozen-window results, which
/// only they see, never move a rank. Teams rank by [`Score`]; equal teams
/// share a rank and the next rank skips past them.
pub fn shared_board_ranks(
    submissions: &[StandingsSubmission],
    user_ids: &[i32],
    freeze_start_ms: i64,
    count_compile_error: bool,
    penalty_minutes: i32,
) -> HashMap<i32, usize> {
    let visible_to_all: Vec<StandingsSubmission> = submissions
        .iter()
        .filter(|s| s.elapsed_ms < freeze_start_ms)
        .cloned()
        .collect();
    let states = compute_problem_states(&visible_to_all, count_compile_error);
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
    let mut ordered: Vec<&Score> = scores.values().collect();
    ordered.sort();
    scores
        .iter()
        .map(|(&user_id, score)| {
            let better = ordered.partition_point(|other| *other < score);
            (user_id, better + 1)
        })
        .collect()
}

/// One team's cell for one problem, as a board draws it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ProblemCell {
    pub attempts: i32,
    pub solved: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub penalty: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_solve: Option<bool>,
    /// Submissions made during the freeze on a not-yet-solved problem; the
    /// board shows "?" instead of the verdict. Absent when not frozen.
    #[serde(skip_serializing_if = "Option::is_none")]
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

/// Owner of the "first to solve" balloon per problem: the contestant with the
/// earliest accepted solve among submissions made before `freeze_start_ms`
/// (`i64::MAX` when the board is not frozen), ties broken by the smaller
/// `user_id`. Returns `problem_id -> first-solver user_id`.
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
    freeze_start_ms: i64,
    settled_ms: i64,
    count_compile_error: bool,
    restricted: bool,
) -> HashMap<i32, i32> {
    if restricted {
        return HashMap::new();
    }
    let visible_to_all: Vec<StandingsSubmission> = submissions
        .iter()
        .filter(|s| s.elapsed_ms < freeze_start_ms)
        .cloned()
        .collect();
    let states = compute_problem_states(&visible_to_all, count_compile_error);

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

    best.into_iter()
        .filter(|(_, (solve_ms, _))| *solve_ms <= settled_ms)
        .map(|(problem_id, (_, user_id))| (problem_id, user_id))
        .collect()
}

fn is_penalty_attempt(row: &StandingsSubmission, count_compile_error: bool) -> bool {
    if row.status == "SystemError" || row.verdict == Some(Verdict::SystemError) {
        return false;
    }

    if row.status == "CompilationError" || row.verdict == Some(Verdict::CompileError) {
        return count_compile_error;
    }

    // Cancelled joins Skipped as a non-attempt: neither was a real judged
    // attempt, so neither incurs an ICPC penalty (consistent with
    // Verdict::is_skipped_or_cancelled used elsewhere). A submission-level
    // Cancelled is not written on the current ICPC path, so this is hardening
    // against a future change rather than a live bug.
    !matches!(
        row.verdict,
        Some(Verdict::Accepted) | Some(Verdict::Skipped) | Some(Verdict::Cancelled)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accepted(
        submission_id: i32,
        user_id: i32,
        problem_id: i32,
        minute: i64,
    ) -> StandingsSubmission {
        StandingsSubmission {
            submission_id,
            user_id,
            problem_id,
            verdict: Some(Verdict::Accepted),
            status: "Judged".into(),
            elapsed_ms: minute * 60_000,
        }
    }

    fn judged(
        submission_id: i32,
        user_id: i32,
        problem_id: i32,
        elapsed_ms: i64,
        verdict: Verdict,
    ) -> StandingsSubmission {
        StandingsSubmission {
            submission_id,
            user_id,
            problem_id,
            verdict: Some(verdict),
            status: "Judged".into(),
            elapsed_ms,
        }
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
        let ranks = shared_board_ranks(&subs, &[1, 2], i64::MAX, false, 20);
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
        let ranks = shared_board_ranks(&subs, &[2, 1], i64::MAX, false, 20);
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
        let ranks = shared_board_ranks(&subs, &[1, 2], i64::MAX, false, 20);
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
        let ranks = shared_board_ranks(&subs, &[1, 2, 3, 4, 5, 6], i64::MAX, false, 20);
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
        let ranks = shared_board_ranks(&subs, &[10, 11, 12, 13, 14, 15, 16], i64::MAX, false, 20);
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
        let frozen = shared_board_ranks(&subs, &[1, 2], 40 * 60_000, false, 20);
        assert_eq!(order(&frozen), vec![(1, 2), (2, 1)]);
        let revealed = shared_board_ranks(&subs, &[1, 2], i64::MAX, false, 20);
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
        let states = compute_problem_states(&subs, false);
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
            StandingsSubmission {
                status: "SystemError".into(),
                verdict: None,
                ..judged(2, 1, 100, 2 * 60_000, Verdict::SystemError)
            },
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
        let state = &compute_problem_states(&subs, false)[&(1, 100)];
        assert_eq!(state.attempts, 5);
        assert_eq!(state.penalty_minutes(20), 10 + 5 * 20);
    }

    /// Two first solves in the same millisecond: the balloon goes to one
    /// team, the smaller user id, so every viewer sees the same owner.
    #[test]
    fn a_first_solve_tie_goes_to_one_team() {
        let subs = [accepted(1, 9, 100, 10), accepted(2, 4, 100, 10)];
        let first = compute_first_solvers(&subs, i64::MAX, i64::MAX, false, false);
        assert_eq!(first.get(&100), Some(&4));
    }

    #[test]
    fn shared_board_ranks_ties_share_a_rank_and_the_next_rank_skips() {
        let subs = [
            accepted(1, 1, 100, 10),
            accepted(2, 2, 100, 10),
            accepted(3, 3, 100, 30),
        ];
        let ranks = shared_board_ranks(&subs, &[1, 2, 3, 4], i64::MAX, false, 20);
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
        let ranks = shared_board_ranks(&subs, &[1, 2], 40 * 60_000, false, 20);
        assert_eq!((ranks[&1], ranks[&2]), (1, 2));
    }

    #[test]
    fn current_wrong_judgement_overrides_stale_solved_storage_shape() {
        let states = compute_problem_states(
            &[StandingsSubmission {
                submission_id: 1,
                user_id: 1,
                problem_id: 100,
                verdict: Some(Verdict::WrongAnswer),
                status: "Judged".into(),
                elapsed_ms: 10 * 60_000,
            }],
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
            &[
                StandingsSubmission {
                    submission_id: 1,
                    user_id: 1,
                    problem_id: 100,
                    verdict: Some(Verdict::WrongAnswer),
                    status: "Judged".into(),
                    elapsed_ms: 3 * 60_000,
                },
                StandingsSubmission {
                    submission_id: 2,
                    user_id: 1,
                    problem_id: 100,
                    verdict: Some(Verdict::Accepted),
                    status: "Judged".into(),
                    elapsed_ms: 10 * 60_000,
                },
                StandingsSubmission {
                    submission_id: 3,
                    user_id: 1,
                    problem_id: 100,
                    verdict: Some(Verdict::WrongAnswer),
                    status: "Judged".into(),
                    elapsed_ms: 20 * 60_000,
                },
            ],
            false,
        );

        let state = states.get(&(1, 100)).expect("state should exist");
        assert!(state.solved);
        assert_eq!(state.attempts, 1);
        assert_eq!(state.solve_time_ms, Some(10 * 60_000));
    }

    #[test]
    fn compile_errors_follow_contest_counting_config() {
        let row = StandingsSubmission {
            submission_id: 1,
            user_id: 1,
            problem_id: 100,
            verdict: None,
            status: "CompilationError".into(),
            elapsed_ms: 60_000,
        };

        let ignored = compute_problem_states(std::slice::from_ref(&row), false);
        assert_eq!(ignored.get(&(1, 100)).unwrap().attempts, 0);

        let counted = compute_problem_states(&[row], true);
        assert_eq!(counted.get(&(1, 100)).unwrap().attempts, 1);
    }

    #[test]
    fn pending_counts_only_unsolved_and_ignores_system_error() {
        // pre-freeze: user 1 already solved problem 100.
        let pre = compute_problem_states(
            &[StandingsSubmission {
                submission_id: 1,
                user_id: 1,
                problem_id: 100,
                verdict: Some(Verdict::Accepted),
                status: "Judged".into(),
                elapsed_ms: 5 * 60_000,
            }],
            false,
        );
        // during freeze: one sub on the solved 100 (ignored), and on unsolved 200 a
        // WA (counts) + a SystemError (ignored).
        let freeze = vec![
            StandingsSubmission {
                submission_id: 2,
                user_id: 1,
                problem_id: 100,
                verdict: Some(Verdict::WrongAnswer),
                status: "Judged".into(),
                elapsed_ms: 290 * 60_000,
            },
            StandingsSubmission {
                submission_id: 3,
                user_id: 1,
                problem_id: 200,
                verdict: Some(Verdict::WrongAnswer),
                status: "Judged".into(),
                elapsed_ms: 291 * 60_000,
            },
            StandingsSubmission {
                submission_id: 4,
                user_id: 1,
                problem_id: 200,
                verdict: Some(Verdict::SystemError),
                status: "SystemError".into(),
                elapsed_ms: 292 * 60_000,
            },
        ];
        let pending = compute_pending(&freeze, &pre);
        assert_eq!(pending.get(&(1, 100)), None, "solved problem: no pending");
        assert_eq!(
            pending.get(&(1, 200)),
            Some(&1),
            "one pending (WA counts, SystemError ignored)"
        );
    }

    #[test]
    fn a_frozen_window_freezes_the_viewers_own_submissions_too() {
        let freeze_start = 240 * 60_000;
        let during = StandingsSubmission {
            submission_id: 7,
            user_id: 7,
            problem_id: 1,
            verdict: Some(Verdict::Accepted),
            status: "Judged".into(),
            elapsed_ms: 250 * 60_000, // inside the freeze window
        };
        // Whoever views the board, a submission inside the window is pending.
        assert!(!counts_as_live(&during, freeze_start));
        // A submission before the window counts.
        let pre = StandingsSubmission {
            elapsed_ms: 100 * 60_000,
            ..during.clone()
        };
        assert!(counts_as_live(&pre, freeze_start));
        // An unfrozen board counts everything.
        assert!(counts_as_live(&during, i64::MAX));
    }

    #[test]
    fn first_solver_is_the_globally_earliest_accepted() {
        // Two teams solved problem 100; user 8 solved it earlier than user 7.
        let first = compute_first_solvers(
            &[
                StandingsSubmission {
                    submission_id: 1,
                    user_id: 7,
                    problem_id: 100,
                    verdict: Some(Verdict::Accepted),
                    status: "Judged".into(),
                    elapsed_ms: 30 * 60_000,
                },
                StandingsSubmission {
                    submission_id: 2,
                    user_id: 8,
                    problem_id: 100,
                    verdict: Some(Verdict::Accepted),
                    status: "Judged".into(),
                    elapsed_ms: 10 * 60_000,
                },
                // user 7 also solved problem 200 (only solver) -> first there.
                StandingsSubmission {
                    submission_id: 3,
                    user_id: 7,
                    problem_id: 200,
                    verdict: Some(Verdict::Accepted),
                    status: "Judged".into(),
                    elapsed_ms: 40 * 60_000,
                },
            ],
            i64::MAX,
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
        let solve = [StandingsSubmission {
            submission_id: 1,
            user_id: 7,
            problem_id: 100,
            verdict: Some(Verdict::Accepted),
            status: "Judged".into(),
            elapsed_ms: 20 * 60_000,
        }];
        let held = compute_first_solvers(&solve, i64::MAX, 15 * 60_000, false, false);
        assert!(held.is_empty(), "{held:?}");
        let stands = compute_first_solvers(&solve, i64::MAX, 20 * 60_000, false, false);
        assert_eq!(stands.get(&100), Some(&7));
    }

    #[test]
    fn restricted_view_never_flags_a_first_solve() {
        // The private-standings restricted view loaded only the viewer's (user 7)
        // own submissions. Even though user 7 solved problem 100, first-solve is a
        // global property that someone else may already own - so the restricted
        // path must NOT crown the viewer. Suppressed entirely -> empty map.
        let first = compute_first_solvers(
            &[StandingsSubmission {
                submission_id: 1,
                user_id: 7,
                problem_id: 100,
                verdict: Some(Verdict::Accepted),
                status: "Judged".into(),
                elapsed_ms: 30 * 60_000,
            }],
            i64::MAX,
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
        let accepted = |submission_id, user_id, elapsed_ms| StandingsSubmission {
            submission_id,
            user_id,
            problem_id: 100,
            verdict: Some(Verdict::Accepted),
            status: "Judged".into(),
            elapsed_ms,
        };
        let freeze_start = 240 * 60_000;
        // The viewer (user 7) solved inside the freeze, and its own solve is in
        // its live set; user 8 solved earlier, also inside the freeze.
        let viewers_live = [accepted(2, 7, 250 * 60_000)];
        let frozen = compute_first_solvers(&viewers_live, freeze_start, i64::MAX, false, false);
        assert!(frozen.is_empty(), "no balloon while frozen: {frozen:?}");

        // Revealed: everyone's solves count and the true first solver wins.
        let all = [accepted(1, 8, 245 * 60_000), accepted(2, 7, 250 * 60_000)];
        let revealed = compute_first_solvers(&all, i64::MAX, i64::MAX, false, false);
        assert_eq!(revealed.get(&100), Some(&8));
    }
}
