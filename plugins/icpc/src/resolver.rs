//! The order a frozen board is revealed in at an awards ceremony.
//!
//! The ceremony starts from the frozen board every contestant saw and opens
//! its pending cells one by one, from the team at the bottom upwards. The
//! team at the cursor opens its leftmost pending cell; a solve can lift it
//! above other teams, and the team that falls to the cursor goes next. A team
//! at the cursor with nothing left pending is final: every team below it is
//! final and every team above it can only climb, so its place no longer
//! changes, and the cursor moves up one.
//!
//! The sequence is computed here, from the same states and [`Score`] the
//! board ranks by, so the ceremony ends on exactly the final board.

use serde::{Deserialize, Serialize};

use crate::config::ProblemState;
use crate::standings::{
    BoardGate, ProblemCell, Score, SealedSubmission, StandingsSubmission, compute_first_solvers,
    compute_pending, compute_problem_states, problem_cell, shared_board_ranks,
};

/// A team on the board, as the ceremony orders ties: by username.
#[derive(Debug, Clone)]
pub struct ResolverTeam {
    pub user_id: i32,
    pub username: String,
}

/// One team's row on the frozen board the ceremony starts from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct InitialRow {
    /// Index of the team in the teams the ceremony was computed for.
    pub team: usize,
    pub score: Score,
    /// One cell per problem, in the contest's order; `None` for a problem
    /// never tried.
    pub cells: Vec<Option<ProblemCell>>,
}

/// One step of the ceremony.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Step {
    /// The team at board position `from` opens the pending cell of problem
    /// `problem`, which becomes `cell` (`None`: no attempt counts after
    /// all), and the team moves to position `to` (`to <= from`) with
    /// `score`.
    Reveal {
        team: usize,
        problem: usize,
        from: usize,
        to: usize,
        cell: Option<ProblemCell>,
        score: Score,
    },
    /// The team at board position `position` has nothing left pending: its
    /// place is final, and so is its `rank` on the final board.
    Finalize {
        team: usize,
        position: usize,
        rank: usize,
    },
}

/// The ceremony: the frozen board in board order and the steps that turn it
/// into the final one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resolution {
    pub initial: Vec<InitialRow>,
    pub steps: Vec<Step>,
}

/// What the ceremony is computed from.
pub struct ResolverInput<'a> {
    pub teams: &'a [ResolverTeam],
    pub problem_ids: &'a [i32],
    /// Every contest submission, frozen or not. One still being judged is
    /// left out: it is no try yet.
    pub submissions: &'a [SealedSubmission],
    /// Elapsed time at which the freeze window opened.
    pub freeze_start_ms: i64,
    pub count_compile_error: bool,
    pub penalty_minutes: i32,
}

/// Computes the ceremony that reveals the board frozen at `freeze_start_ms`.
pub fn resolve(input: &ResolverInput<'_>) -> Resolution {
    let ResolverInput {
        teams,
        problem_ids,
        submissions,
        freeze_start_ms,
        count_compile_error,
        penalty_minutes,
    } = *input;
    // The board as contestants read it, and the one the ceremony ends on.
    let gate = BoardGate::frozen_from(freeze_start_ms);
    let (frozen, revealed): (Vec<StandingsSubmission>, Vec<StandingsSubmission>) = submissions
        .iter()
        .map(|s| (s.open(gate), s.open(BoardGate::LIVE)))
        .filter(|(_, revealed)| revealed.result.is_some())
        .unzip();
    let frozen_states = compute_problem_states(&frozen, count_compile_error);
    let pending = compute_pending(&frozen, &frozen_states);
    let final_states = compute_problem_states(&revealed, count_compile_error);
    // The first solver of the final board: no solve inside the freeze can be
    // earlier than one before it, so the frozen board's balloons stay put.
    // The ceremony runs after the contest ended, which waits for its latest
    // starter, so every contestant's clock has passed every solve.
    let first_solvers = compute_first_solvers(&revealed, i64::MAX, count_compile_error, false);
    let user_ids: Vec<i32> = teams.iter().map(|t| t.user_id).collect();
    let final_ranks =
        shared_board_ranks(&revealed, &user_ids, count_compile_error, penalty_minutes);

    struct Live {
        states: Vec<ProblemState>,
        cells: Vec<Option<ProblemCell>>,
        score: Score,
        /// Problem indices still pending, leftmost last (popped first).
        pending: Vec<usize>,
    }

    let mut live: Vec<Live> = teams
        .iter()
        .map(|team| {
            let states: Vec<ProblemState> = problem_ids
                .iter()
                .map(|&pid| {
                    frozen_states
                        .get(&(team.user_id, pid))
                        .cloned()
                        .unwrap_or_default()
                })
                .collect();
            let cells = problem_ids
                .iter()
                .zip(&states)
                .map(|(&pid, state)| {
                    problem_cell(
                        state,
                        pending.get(&(team.user_id, pid)).copied(),
                        first_solvers.get(&pid) == Some(&team.user_id),
                        penalty_minutes,
                    )
                })
                .collect();
            let mut team_pending: Vec<usize> = problem_ids
                .iter()
                .enumerate()
                .filter(|(_, pid)| pending.contains_key(&(team.user_id, **pid)))
                .map(|(index, _)| index)
                .collect();
            team_pending.reverse();
            Live {
                score: Score::from_states(&states, penalty_minutes),
                states,
                cells,
                pending: team_pending,
            }
        })
        .collect();

    let before_in_order = |live: &[Live], a: usize, b: usize| -> bool {
        (&live[a].score, &teams[a].username) < (&live[b].score, &teams[b].username)
    };

    let mut order: Vec<usize> = (0..teams.len()).collect();
    order.sort_by(|&a, &b| {
        (&live[a].score, &teams[a].username).cmp(&(&live[b].score, &teams[b].username))
    });

    let initial = order
        .iter()
        .map(|&team| InitialRow {
            team,
            score: live[team].score.clone(),
            cells: live[team].cells.clone(),
        })
        .collect();

    let mut steps = Vec::new();
    let mut cursor = order.len();
    while cursor > 0 {
        let at = cursor - 1;
        let team = order[at];
        let Some(problem) = live[team].pending.pop() else {
            steps.push(Step::Finalize {
                team,
                position: at,
                rank: final_ranks
                    .get(&teams[team].user_id)
                    .copied()
                    .unwrap_or(at + 1),
            });
            cursor -= 1;
            continue;
        };
        let user_id = teams[team].user_id;
        let pid = problem_ids[problem];
        let state = final_states
            .get(&(user_id, pid))
            .cloned()
            .unwrap_or_default();
        let cell = problem_cell(
            &state,
            None,
            first_solvers.get(&pid) == Some(&user_id),
            penalty_minutes,
        );
        let entry = &mut live[team];
        entry.states[problem] = state;
        entry.cells[problem] = cell.clone();
        entry.score = Score::from_states(&entry.states, penalty_minutes);

        order.remove(at);
        let to = order[..at].partition_point(|&other| before_in_order(&live, other, team));
        order.insert(to, team);
        steps.push(Step::Reveal {
            team,
            problem,
            from: at,
            to,
            cell,
            score: live[team].score.clone(),
        });
    }

    Resolution { initial, steps }
}

#[cfg(test)]
mod tests {
    use broccoli_server_sdk::prelude::{SubmissionLifecycle, Verdict};

    use super::*;
    use crate::standings::open_all;

    const FREEZE: i64 = 240 * 60_000;

    fn sub(
        id: i32,
        user_id: i32,
        problem_id: i32,
        minute: i64,
        verdict: Verdict,
    ) -> SealedSubmission {
        SealedSubmission::judged_as(
            id,
            user_id,
            problem_id,
            minute * 60_000,
            SubmissionLifecycle::Judged,
            Some(verdict),
        )
    }

    fn teams(n: i32) -> Vec<ResolverTeam> {
        (1..=n)
            .map(|user_id| ResolverTeam {
                user_id,
                username: format!("team{user_id:04}"),
            })
            .collect()
    }

    fn run(teams: &[ResolverTeam], problems: &[i32], subs: &[SealedSubmission]) -> Resolution {
        resolve(&ResolverInput {
            teams,
            problem_ids: problems,
            submissions: subs,
            freeze_start_ms: FREEZE,
            count_compile_error: false,
            penalty_minutes: 20,
        })
    }

    /// Replays the steps over the initial board, checking each `from` is
    /// where the team stands, and returns the final order and the finalize
    /// steps' positions.
    fn replay(resolution: &Resolution) -> (Vec<usize>, Vec<(usize, usize, usize)>) {
        let mut order: Vec<usize> = resolution.initial.iter().map(|r| r.team).collect();
        let mut finals = Vec::new();
        for step in &resolution.steps {
            match step {
                Step::Reveal { team, from, to, .. } => {
                    assert_eq!(order[*from], *team, "a reveal starts where its team stands");
                    assert!(to <= from, "a reveal never moves a team down");
                    order.remove(*from);
                    order.insert(*to, *team);
                }
                Step::Finalize {
                    team,
                    position,
                    rank,
                } => {
                    assert_eq!(order[*position], *team);
                    finals.push((*team, *position, *rank));
                }
            }
        }
        (order, finals)
    }

    #[test]
    fn the_frozen_board_hides_every_freeze_window_result() {
        let teams = teams(2);
        let subs = [
            sub(1, 1, 10, 30, Verdict::Accepted),
            sub(2, 2, 10, 250, Verdict::Accepted),
            sub(3, 2, 11, 100, Verdict::WrongAnswer),
        ];
        let resolution = run(&teams, &[10, 11], &subs);
        let team2 = resolution.initial.iter().find(|r| r.team == 1).unwrap();
        assert_eq!(team2.score, Score::default());
        let pending = team2.cells[0].as_ref().unwrap();
        assert_eq!((pending.solved, pending.pending), (false, Some(1)));
        assert_eq!(team2.cells[1].as_ref().unwrap().attempts, 1);
    }

    #[test]
    fn a_solve_lifts_the_team_and_the_next_team_takes_the_cursor() {
        // team1 solved A early; team2 and team3 each solve inside the freeze,
        // team3 (bottom by username) solves two and overtakes everyone.
        let teams = teams(3);
        let subs = [
            sub(1, 1, 10, 30, Verdict::Accepted),
            sub(2, 2, 10, 245, Verdict::Accepted),
            sub(3, 3, 10, 246, Verdict::Accepted),
            sub(4, 3, 11, 247, Verdict::Accepted),
        ];
        let resolution = run(&teams, &[10, 11], &subs);
        // Frozen: team1 first, then team2, team3 by username.
        assert_eq!(
            resolution
                .initial
                .iter()
                .map(|r| r.team)
                .collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        let (order, finals) = replay(&resolution);
        assert_eq!(order, vec![2, 0, 1], "team3 two solves, team1 then team2");
        // The first step opens the bottom team's leftmost pending cell.
        assert!(matches!(
            resolution.steps[0],
            Step::Reveal {
                team: 2,
                problem: 0,
                from: 2,
                ..
            }
        ));
        // Positions finalize bottom up, each exactly once.
        let positions: Vec<usize> = finals.iter().map(|f| f.1).collect();
        assert_eq!(positions, vec![2, 1, 0]);
    }

    #[test]
    fn a_failed_reveal_keeps_the_team_in_place_and_counts_its_attempts() {
        let teams = teams(2);
        let subs = [
            sub(1, 1, 10, 30, Verdict::Accepted),
            sub(2, 2, 10, 245, Verdict::WrongAnswer),
            sub(3, 2, 10, 246, Verdict::TimeLimitExceeded),
        ];
        let resolution = run(&teams, &[10], &subs);
        match &resolution.steps[0] {
            Step::Reveal { from, to, cell, .. } => {
                assert_eq!((from, to), (&1, &1));
                let cell = cell.as_ref().unwrap();
                assert_eq!((cell.solved, cell.attempts, cell.pending), (false, 2, None));
            }
            other => panic!("expected a reveal, got {other:?}"),
        }
    }

    #[test]
    fn the_ceremony_ends_on_the_final_board_with_its_ranks() {
        // A deterministic spread of teams and results, frozen and not.
        let n = 300;
        let teams = teams(n);
        let problems: Vec<i32> = (100..108).collect();
        let mut subs = Vec::new();
        let mut id = 0;
        for user in 1..=n {
            for (index, &pid) in problems.iter().enumerate() {
                let seed = (user * 31 + index as i32 * 17) % 23;
                if seed < 6 {
                    continue;
                }
                let minute = i64::from((seed * 13 + user) % 300);
                let verdict = if seed % 3 == 0 {
                    Verdict::WrongAnswer
                } else {
                    Verdict::Accepted
                };
                id += 1;
                subs.push(sub(id, user, pid, minute, Verdict::WrongAnswer));
                id += 1;
                subs.push(sub(id, user, pid, minute + 1, verdict));
            }
        }
        let resolution = run(&teams, &problems, &subs);
        let (order, finals) = replay(&resolution);

        let user_ids: Vec<i32> = teams.iter().map(|t| t.user_id).collect();
        let final_board = open_all(&subs, BoardGate::LIVE);
        let final_ranks = shared_board_ranks(&final_board, &user_ids, false, 20);
        let final_states = compute_problem_states(&final_board, false);
        let mut expected: Vec<usize> = (0..teams.len()).collect();
        expected.sort_by_key(|&t| {
            (
                Score::of(&final_states, teams[t].user_id, 20),
                teams[t].username.clone(),
            )
        });
        assert_eq!(order, expected, "the ceremony ends on the final board");
        assert_eq!(finals.len(), teams.len(), "every team is finalized once");
        for (team, position, rank) in finals {
            assert_eq!(order[position], team, "a finalized place never changes");
            assert_eq!(rank, final_ranks[&teams[team].user_id]);
        }
        // Every pending cell is opened exactly once.
        let pending_cells: usize = resolution
            .initial
            .iter()
            .flat_map(|row| &row.cells)
            .filter(|cell| cell.as_ref().is_some_and(|c| c.pending.is_some()))
            .count();
        let reveals = resolution
            .steps
            .iter()
            .filter(|s| matches!(s, Step::Reveal { .. }))
            .count();
        assert_eq!(reveals, pending_cells);
    }

    #[test]
    fn a_first_solve_inside_the_freeze_earns_its_balloon_when_revealed() {
        let teams = teams(2);
        let subs = [
            sub(1, 1, 10, 250, Verdict::Accepted),
            sub(2, 2, 10, 245, Verdict::Accepted),
        ];
        let resolution = run(&teams, &[10], &subs);
        let balloons: Vec<(usize, bool)> = resolution
            .steps
            .iter()
            .filter_map(|step| match step {
                Step::Reveal { team, cell, .. } => Some((
                    *team,
                    cell.as_ref().and_then(|c| c.first_solve).unwrap_or(false),
                )),
                Step::Finalize { .. } => None,
            })
            .collect();
        assert!(
            balloons.contains(&(1, true)),
            "team2 was first: {balloons:?}"
        );
        assert!(
            balloons.contains(&(0, false)),
            "team1 was not: {balloons:?}"
        );
    }

    /// Every board of three teams and two problems where each team did one of
    /// five things on each problem, before and inside the freeze: the
    /// ceremony starts from a board that gives no freeze-window result away,
    /// opens each pending cell once, never moves a team down, and ends on the
    /// final board with every place it finalized.
    #[test]
    fn every_small_ceremony_ends_on_the_final_board() {
        const TRIES: [&[(i64, bool)]; 5] = [
            &[],
            &[(100, true)],
            &[(100, false), (240, true)],
            &[(240, true)],
            &[(250, false), (260, true)],
        ];
        let teams = teams(3);
        let user_ids = [1, 2, 3];
        for board in 0..TRIES.len().pow(6) {
            let subs = |frozen_solves: bool| -> Vec<SealedSubmission> {
                let mut left = board;
                let mut subs = Vec::new();
                for user_id in user_ids {
                    for problem_id in [10, 11] {
                        for &(minute, solves) in TRIES[left % TRIES.len()] {
                            let id = subs.len() as i32 + 1;
                            let hidden = minute * 60_000 >= FREEZE && !frozen_solves;
                            let verdict = if solves && !hidden {
                                Verdict::Accepted
                            } else {
                                Verdict::WrongAnswer
                            };
                            subs.push(sub(id, user_id, problem_id, minute, verdict));
                        }
                        left /= TRIES.len();
                    }
                }
                subs
            };
            let sealed = subs(true);
            let resolution = run(&teams, &[10, 11], &sealed);
            let results = open_all(&sealed, BoardGate::LIVE);
            assert_eq!(
                resolution.initial,
                run(&teams, &[10, 11], &subs(false)).initial,
                "board {board}"
            );

            let (order, finals) = replay(&resolution);
            let states = compute_problem_states(&results, false);
            let mut expected = vec![0, 1, 2];
            expected.sort_by_key(|&t: &usize| (Score::of(&states, user_ids[t], 20), t));
            assert_eq!(order, expected, "board {board}");
            let ranks = shared_board_ranks(&results, &user_ids, false, 20);
            let expected: Vec<_> = (0..3)
                .rev()
                .map(|at| (order[at], at, ranks[&user_ids[order[at]]]))
                .collect();
            assert_eq!(finals, expected, "board {board}");

            // Once every cell is opened they are the final board's, first
            // solves included.
            let first = compute_first_solvers(&results, i64::MAX, false, false);
            let mut cells = resolution.initial.clone();
            cells.sort_by_key(|row| row.team);
            for step in &resolution.steps {
                if let Step::Reveal {
                    team,
                    problem,
                    cell,
                    ..
                } = step
                {
                    cells[*team].cells[*problem] = cell.clone();
                }
            }
            for (user_id, row) in user_ids.iter().zip(&cells) {
                for (pid, cell) in [10, 11].iter().zip(&row.cells) {
                    let state = states.get(&(*user_id, *pid)).cloned().unwrap_or_default();
                    let solved_first = first.get(pid) == Some(user_id);
                    let expected = problem_cell(&state, None, solved_first, 20);
                    assert_eq!(*cell, expected, "board {board}");
                }
            }

            let mut opened: Vec<(usize, usize)> = resolution
                .steps
                .iter()
                .filter_map(|step| match step {
                    Step::Reveal { team, problem, .. } => Some((*team, *problem)),
                    Step::Finalize { .. } => None,
                })
                .collect();
            opened.sort_unstable();
            let mut pending = Vec::new();
            for row in &resolution.initial {
                for (problem, cell) in row.cells.iter().enumerate() {
                    if cell.as_ref().is_some_and(|c| c.pending.is_some()) {
                        pending.push((row.team, problem));
                    }
                }
            }
            pending.sort_unstable();
            assert_eq!(opened, pending, "board {board}");
        }
    }
}
