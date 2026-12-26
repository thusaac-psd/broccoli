//! The stories the public board and runs tell, each found by its own rule.
//! A story names its team by id and its problem by label: every reader
//! renders the names from the board it reads, in its own language.

use std::collections::{HashMap, HashSet};

use broccoli_server_sdk::board_feed::{BoardFeed, BoardRow, CellStatus};
use broccoli_server_sdk::run_feed::{FeedRun, RunFeed, RunStatus};
use serde::{Deserialize, Serialize};

/// How long a first solve, a new leader or a long-awaited solve stays news,
/// in contest seconds.
pub const FRESH_SECONDS: i64 = 10 * 60;
/// How long a team's climb into the top ten stays news.
pub const CLIMB_FRESH_SECONDS: i64 = 5 * 60;
/// How long any accepted run stays news, and how long any run says a team
/// is working.
pub const SOLVE_FRESH_SECONDS: i64 = 3 * 60;
/// How far ahead the freeze is announced.
pub const FREEZE_AHEAD_SECONDS: i64 = 5 * 60;
/// How long a run waiting for its result in the freeze stays news.
pub const WAITING_FRESH_SECONDS: i64 = 2 * 60;
/// Rejected runs on one unsolved problem that make a story, and how
/// recently the team must have tried it again.
pub const MANY_TRIES: u32 = 5;
pub const TRIES_RECENT_SECONDS: i64 = 10 * 60;
/// Places that count as the top of the board.
pub const TOP: u32 = 10;
/// Places a move into which is high stakes.
pub const PODIUM: u32 = 3;
/// Stories of one kind a busy board offers at once.
pub const PER_KIND: usize = 3;

/// Why a story is worth a cut, as a message key and its values: the
/// console, the tablet and the log each render it in their own language.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(tag = "key", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Reason {
    /// The first team to solve `problem`.
    FirstSolve { team: i32, problem: String },
    /// `team` alone on top of the board.
    NewLeader { team: i32 },
    /// `team`, already in the top ten, moved up from `from` to `place`;
    /// `tied` when another team shares that place, so the move draws level
    /// rather than passes.
    Overtake {
        team: i32,
        place: u32,
        from: u32,
        tied: bool,
    },
    /// `team` solved `problem` after `misses` rejected runs: what older
    /// engines listed before every solve was a story, still read from the
    /// show's log.
    SolveAfterMisses {
        team: i32,
        problem: String,
        misses: u32,
    },
    /// `team` climbed into the top ten, now `place`.
    TopTen { team: i32, place: u32 },
    /// `team` solved `problem` after `misses` rejected runs.
    Solve {
        team: i32,
        problem: String,
        misses: u32,
    },
    /// The board holds results back in `minutes`.
    FreezeSoon { minutes: i64 },
    /// In the freeze, `team`, level with `passes` above it, waits for a run
    /// on `problem` that would put it ahead.
    AboutToPass {
        team: i32,
        problem: String,
        passes: i32,
    },
    /// In the freeze, a team at the top waits for a run on `problem`.
    Waiting { team: i32, problem: String },
    /// `team` keeps trying `problem` after `tries` rejected runs.
    ManyTries {
        team: i32,
        problem: String,
        tries: u32,
    },
    /// `team` sent a run on `problem` lately, whatever its result.
    Working { team: i32, problem: String },
}

impl Reason {
    /// The team the story is about, if one team.
    pub fn team(&self) -> Option<i32> {
        match self {
            Reason::FirstSolve { team, .. }
            | Reason::NewLeader { team }
            | Reason::Overtake { team, .. }
            | Reason::SolveAfterMisses { team, .. }
            | Reason::TopTen { team, .. }
            | Reason::Solve { team, .. }
            | Reason::AboutToPass { team, .. }
            | Reason::Waiting { team, .. }
            | Reason::ManyTries { team, .. }
            | Reason::Working { team, .. } => Some(*team),
            Reason::FreezeSoon { .. } => None,
        }
    }

    /// The problem the story is about, by its label, if one problem.
    pub fn problem(&self) -> Option<&str> {
        match self {
            Reason::FirstSolve { problem, .. }
            | Reason::SolveAfterMisses { problem, .. }
            | Reason::Solve { problem, .. }
            | Reason::AboutToPass { problem, .. }
            | Reason::Waiting { problem, .. }
            | Reason::ManyTries { problem, .. }
            | Reason::Working { problem, .. } => Some(problem),
            Reason::NewLeader { .. }
            | Reason::Overtake { .. }
            | Reason::TopTen { .. }
            | Reason::FreezeSoon { .. } => None,
        }
    }

    /// The kinds in the order they always come in, within one level of
    /// stakes, so the list can be predicted.
    pub(crate) fn order(&self) -> u8 {
        match self {
            Reason::FirstSolve { .. } => 0,
            Reason::NewLeader { .. } => 1,
            Reason::Overtake { .. } => 2,
            Reason::SolveAfterMisses { .. } => 3,
            Reason::FreezeSoon { .. } => 4,
            Reason::TopTen { .. } => 5,
            Reason::Solve { .. } => 6,
            Reason::AboutToPass { .. } => 7,
            Reason::Waiting { .. } => 8,
            Reason::ManyTries { .. } => 9,
            Reason::Working { .. } => 10,
        }
    }
}

/// How much a story matters, coarsely: all a reader needs besides the order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Stakes {
    High,
    Normal,
    Filler,
}

/// One story: why, how much it matters, what is shown for it, how it ranks
/// among its kind, and until when it is news.
#[derive(Debug, Clone, PartialEq)]
pub struct Story {
    pub reason: Reason,
    pub stakes: Stakes,
    pub scene: Scene,
    /// Higher first, among stories of one kind.
    pub weight: i64,
    /// Contest seconds after which it is no news.
    pub until_seconds: i64,
}

/// What a story is shown with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scene {
    /// The team's own shot.
    Team(i32),
    /// The first solve of a problem.
    FirstSolve(String),
    /// The standings.
    Board,
}

/// A team's place, once it has a result: before, every team shares the
/// first, and a place says nothing.
pub fn place(row: &BoardRow) -> Option<u32> {
    let result = row.solved.unwrap_or(0) > 0 || row.score.unwrap_or(0.0) > 0.0;
    if result { row.rank } else { None }
}

/// Whether places at the top of the board mean anything yet: once at least
/// `TOP` teams have a result. Before, a few teams share the first places
/// and every other team is level.
pub fn ranks(board: &BoardFeed) -> bool {
    ranked(board)
        .filter(|row| place(row).is_some())
        .nth(TOP as usize - 1)
        .is_some()
}

fn top(board: &BoardFeed, row: &BoardRow) -> bool {
    place(row).is_some_and(|p| p <= TOP) && ranks(board)
}

/// The rows that rank: a disqualified team is no story.
pub fn ranked(board: &BoardFeed) -> impl Iterator<Item = &BoardRow> {
    board.rows.iter().filter(|row| !row.disqualified)
}

/// The team alone on top of the board, if one team is.
pub fn leader(board: &BoardFeed) -> Option<&BoardRow> {
    let mut rows = ranked(board);
    let first = rows.next()?;
    if place(first) != Some(1) {
        return None;
    }
    match rows.next() {
        Some(second) if place(second) == Some(1) => None,
        _ => Some(first),
    }
}

pub(crate) fn best(mut found: Vec<Story>) -> Vec<Story> {
    found.sort_by_key(|s| std::cmp::Reverse(s.weight));
    found.truncate(PER_KIND);
    found
}

/// First solves of the last `FRESH_SECONDS`, newest first, one a problem.
pub fn first_solves(runs: &RunFeed, now: i64) -> Vec<Story> {
    let mut found: Vec<Story> = Vec::new();
    let mut fresh: Vec<_> = runs
        .runs
        .iter()
        .filter(|run| {
            run.first_solve
                && run.accepted == Some(true)
                && !run.disqualified
                && now - run.at_seconds <= FRESH_SECONDS
        })
        .collect();
    fresh.sort_by_key(|run| std::cmp::Reverse(run.at_seconds));
    for run in fresh {
        if found.iter().any(
            |s| matches!(&s.reason, Reason::FirstSolve { problem, .. } if *problem == run.label),
        ) {
            continue;
        }
        found.push(Story {
            reason: Reason::FirstSolve {
                team: run.user_id,
                problem: run.label.clone(),
            },
            stakes: Stakes::High,
            scene: Scene::FirstSolve(run.label.clone()),
            // Newer first, by the second: the newest first solve leads,
            // and two keep their order however long they stay news.
            weight: run.at_seconds - now,
            until_seconds: run.at_seconds + FRESH_SECONDS,
        });
    }
    found
}

/// The runs that solved a problem, by id: of each team's accepted runs on a
/// problem, the earliest alone. A run after it, sent again, changes nothing
/// on the board and is no news. `runs` is the whole feed, since the solve may
/// be older than any story.
pub fn solving(runs: &RunFeed) -> HashSet<i32> {
    let mut earliest: HashMap<(i32, &str), (i64, i32)> = HashMap::new();
    for run in &runs.runs {
        if run.accepted == Some(true) {
            let at = (run.at_seconds, run.id);
            earliest
                .entry((run.user_id, run.label.as_str()))
                .and_modify(|first| *first = (*first).min(at))
                .or_insert(at);
        }
    }
    earliest.into_values().map(|(_, id)| id).collect()
}

/// When the verdict behind `reason` was given, epoch milliseconds on the
/// server's clock: the run that solved the problem for a solve, or the team's
/// latest judged run for a move on the board, leaving out runs rejected, runs
/// on a problem already solved (`solving`, from [`solving`]) and runs of a
/// disqualified team. None for a story no verdict
/// made, or a verdict the feed holds back.
pub fn verdict_at_ms(reason: &Reason, runs: &RunFeed, solving: &HashSet<i32>) -> Option<i64> {
    let (team, problem) = match reason {
        Reason::FirstSolve { team, problem }
        | Reason::SolveAfterMisses { team, problem, .. }
        | Reason::Solve { team, problem, .. } => (*team, Some(problem)),
        Reason::NewLeader { team }
        | Reason::Overtake { team, .. }
        | Reason::TopTen { team, .. } => (*team, None),
        Reason::FreezeSoon { .. }
        | Reason::AboutToPass { .. }
        | Reason::Waiting { .. }
        | Reason::ManyTries { .. }
        | Reason::Working { .. } => return None,
    };
    runs.runs
        .iter()
        .filter(|run| {
            run.user_id == team
                && run.accepted.is_none_or(|_| solving.contains(&run.id))
                && !run.disqualified
                && problem.is_none_or(|problem| run.label == *problem)
        })
        .filter_map(|run| run.judged_at_ms)
        .max()
}

/// Solves (`solving`, from [`solving`]) of the last `SOLVE_FRESH_SECONDS`, the newest a team,
/// the top ten first: high stakes for a team in the top ten, what viewers
/// come for, and filler for the rest, after misses or not. Each says how
/// many rejected runs came before it. A team's first solve, new lead or
/// overtake outranks its solve, so the engine drops the solve of a team
/// that has one, then keeps the best.
pub fn solves(board: &BoardFeed, runs: &RunFeed, solving: &HashSet<i32>, now: i64) -> Vec<Story> {
    let rows: HashMap<i32, &BoardRow> = ranked(board).map(|r| (r.user_id, r)).collect();
    let mut fresh: Vec<_> = runs
        .runs
        .iter()
        .filter(|run| {
            solving.contains(&run.id)
                && !run.disqualified
                && now - run.at_seconds <= SOLVE_FRESH_SECONDS
        })
        .collect();
    fresh.sort_by_key(|run| (std::cmp::Reverse(run.at_seconds), std::cmp::Reverse(run.id)));
    let mut found: Vec<Story> = Vec::new();
    for run in fresh {
        let Some(row) = rows.get(&run.user_id) else {
            continue;
        };
        if found.iter().any(|s| s.reason.team() == Some(run.user_id)) {
            continue;
        }
        let misses = board
            .problems
            .iter()
            .position(|p| p.label == run.label)
            .and_then(|j| row.cells.get(j))
            .map_or(0, |cell| cell.rejected);
        found.push(Story {
            reason: Reason::Solve {
                team: run.user_id,
                problem: run.label.clone(),
                misses,
            },
            stakes: if top(board, row) {
                Stakes::High
            } else {
                Stakes::Filler
            },
            scene: Scene::Team(run.user_id),
            // A team in the top ten first, then the newer.
            weight: run.at_seconds - now
                + if top(board, row) {
                    2 * SOLVE_FRESH_SECONDS
                } else {
                    0
                },
            until_seconds: run.at_seconds + SOLVE_FRESH_SECONDS,
        });
    }
    found
}

/// Every team with a run in the last `SOLVE_FRESH_SECONDS`, judged or
/// not, by its newest run, newest first: filler, and never a result.
pub fn working(board: &BoardFeed, runs: &RunFeed, now: i64) -> Vec<Story> {
    let rows: HashMap<i32, &BoardRow> = ranked(board).map(|r| (r.user_id, r)).collect();
    let mut newest: HashMap<i32, &FeedRun> = HashMap::new();
    for run in &runs.runs {
        if run.disqualified
            || now - run.at_seconds > SOLVE_FRESH_SECONDS
            || !rows.contains_key(&run.user_id)
        {
            continue;
        }
        let entry = newest.entry(run.user_id).or_insert(run);
        if (run.at_seconds, run.id) > (entry.at_seconds, entry.id) {
            *entry = run;
        }
    }
    let mut found: Vec<Story> = newest
        .into_values()
        .map(|run| Story {
            reason: Reason::Working {
                team: run.user_id,
                problem: run.label.clone(),
            },
            stakes: Stakes::Filler,
            scene: Scene::Team(run.user_id),
            weight: run.at_seconds,
            until_seconds: run.at_seconds + SOLVE_FRESH_SECONDS,
        })
        .collect();
    found.sort_by_key(|s| (std::cmp::Reverse(s.weight), s.reason.team()));
    found
}

/// The freeze, while it is no more than `FREEZE_AHEAD_SECONDS` away.
pub fn freeze_soon(board: &BoardFeed, now: i64) -> Option<Story> {
    let at = board.holds_from_seconds?;
    if board.held_back {
        return None;
    }
    let left = at - now;
    if left <= 0 || left > FREEZE_AHEAD_SECONDS {
        return None;
    }
    Some(Story {
        reason: Reason::FreezeSoon {
            minutes: (left + 59) / 60,
        },
        stakes: Stakes::Normal,
        scene: Scene::Board,
        weight: 0,
        until_seconds: at,
    })
}

/// In the freeze, teams level on solved problems with the team just above
/// them that sent a run in the last `WAITING_FRESH_SECONDS`, still waiting
/// for its result, on a problem they have not solved: accepted, it would put
/// them ahead. Normal stakes when either team is in the top ten, filler
/// otherwise. The story ages with that run, though the cell stays pending
/// for the rest of the freeze. Out of the freeze a run's result lands within
/// seconds, before any cut could show the wait, so there is no story.
pub fn about_to_pass(board: &BoardFeed, runs: &RunFeed, now: i64) -> Vec<Story> {
    if !board.held_back {
        return Vec::new();
    }
    let rows: Vec<&BoardRow> = ranked(board).collect();
    let mut found = Vec::new();
    for pair in rows.windows(2) {
        let (above, row) = (pair[0], pair[1]);
        let (Some(solved), Some(level)) = (row.solved, above.solved) else {
            continue;
        };
        if solved != level || place(row).is_none() {
            continue;
        }
        let newest = runs
            .runs
            .iter()
            .filter(|run| {
                run.user_id == row.user_id
                    && run.status == RunStatus::Pending
                    && !run.disqualified
                    && now - run.at_seconds <= WAITING_FRESH_SECONDS
            })
            .filter(|run| {
                board
                    .problems
                    .iter()
                    .position(|p| p.label == run.label)
                    .and_then(|j| row.cells.get(j))
                    .is_some_and(|c| c.status != CellStatus::Solved && c.pending > 0)
            })
            .max_by_key(|run| (run.at_seconds, run.id));
        let Some(run) = newest else { continue };
        found.push(Story {
            reason: Reason::AboutToPass {
                team: row.user_id,
                problem: run.label.clone(),
                passes: above.user_id,
            },
            // Tension at the top: either team in the top ten. Lower down
            // it is filler, or twenty level teams would fill the list.
            stakes: if top(board, row) || top(board, above) {
                Stakes::Normal
            } else {
                Stakes::Filler
            },
            scene: Scene::Team(row.user_id),
            weight: if top(board, row) { 20 } else { 0 }
                - i64::from(place(row).unwrap_or(u32::MAX).min(1000)) / 100,
            until_seconds: run.at_seconds + WAITING_FRESH_SECONDS,
        });
    }
    best(found)
}

/// In the freeze, teams at the top with a run in the last
/// `WAITING_FRESH_SECONDS` that waits for its result, on a problem they
/// have not solved: a run after a solve changes nothing on the board.
pub fn waiting(board: &BoardFeed, runs: &RunFeed, now: i64) -> Vec<Story> {
    if !runs.held_back {
        return Vec::new();
    }
    let rows: HashMap<i32, &BoardRow> = ranked(board).map(|r| (r.user_id, r)).collect();
    let mut newest: Vec<_> = runs.runs.iter().collect();
    newest.sort_by_key(|run| std::cmp::Reverse(run.at_seconds));
    let mut found: Vec<Story> = Vec::new();
    for run in newest {
        if run.status != RunStatus::Pending
            || run.disqualified
            || now - run.at_seconds > WAITING_FRESH_SECONDS
            || found.iter().any(|s| s.reason.team() == Some(run.user_id))
        {
            continue;
        }
        let Some(row) = rows.get(&run.user_id) else {
            continue;
        };
        if !top(board, row) {
            continue;
        }
        let solved = board
            .problems
            .iter()
            .position(|p| p.label == run.label)
            .and_then(|j| row.cells.get(j))
            .is_some_and(|c| c.status == CellStatus::Solved);
        if solved {
            continue;
        }
        found.push(Story {
            reason: Reason::Waiting {
                team: run.user_id,
                problem: run.label.clone(),
            },
            stakes: Stakes::Normal,
            scene: Scene::Team(run.user_id),
            // Better placed first, by a point a place.
            weight: i64::from(TOP) - i64::from(place(row).unwrap_or(TOP)),
            until_seconds: run.at_seconds + WAITING_FRESH_SECONDS,
        });
    }
    best(found)
}

/// Teams with `MANY_TRIES` or more rejected runs on a problem they have
/// not solved and still try: a run on it in the last
/// `TRIES_RECENT_SECONDS`. One problem a team, its most tried.
pub fn many_tries(board: &BoardFeed, runs: &RunFeed, now: i64) -> Vec<Story> {
    let mut found = Vec::new();
    for row in ranked(board) {
        let mut story: Option<(&str, u32, i64)> = None;
        for (j, cell) in row.cells.iter().enumerate() {
            let Some(problem) = board.problems.get(j) else {
                continue;
            };
            if cell.status == CellStatus::Solved || cell.rejected < MANY_TRIES {
                continue;
            }
            let last = runs
                .runs
                .iter()
                .filter(|r| r.user_id == row.user_id && r.label == problem.label)
                .map(|r| r.at_seconds)
                .max();
            let Some(last) = last.filter(|at| now - at <= TRIES_RECENT_SECONDS) else {
                continue;
            };
            if story.is_none_or(|(_, tries, _)| cell.rejected > tries) {
                story = Some((&problem.label, cell.rejected, last));
            }
        }
        let Some((problem, tries, last)) = story else {
            continue;
        };
        found.push(Story {
            reason: Reason::ManyTries {
                team: row.user_id,
                problem: problem.to_string(),
                tries,
            },
            stakes: if top(board, row) {
                Stakes::Normal
            } else {
                Stakes::Filler
            },
            scene: Scene::Team(row.user_id),
            weight: i64::from(tries.min(20)) + if top(board, row) { 20 } else { 0 },
            until_seconds: last + TRIES_RECENT_SECONDS,
        });
    }
    best(found)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    /// A cell: `(status, rejected, pending)`.
    pub type Cell<'a> = (&'a str, u32, u32);
    /// A row: `(rank, solved, cells)`.
    pub type Row<'a> = (u32, u32, &'a [Cell<'a>]);

    /// A board from rows of `(rank, solved, cells)`, each cell
    /// `(status, rejected, pending)`, on problems A, B, C, with ten more
    /// teams far below, each with a solve, so places at the top count.
    pub fn board(held_back: bool, rows: &[Row]) -> BoardFeed {
        let mut b = few(held_back, rows);
        let below: Vec<BoardRow> = (0..TOP as i32)
            .map(|i| {
                serde_json::from_value(json!({
                    "rank": 500 + i,
                    "user_id": 900 + i,
                    "username": format!("below{i}"),
                    "display_name": format!("Below {i}"),
                    "solved": 1,
                    "cells": [
                        { "status": "solved", "rejected": 0, "pending": 0 },
                        { "status": "untried", "rejected": 0, "pending": 0 },
                        { "status": "untried", "rejected": 0, "pending": 0 },
                    ],
                }))
                .unwrap()
            })
            .collect();
        b.rows.extend(below);
        b
    }

    /// The board of `rows` alone.
    pub fn few(held_back: bool, rows: &[Row]) -> BoardFeed {
        serde_json::from_value(json!({
            "held_back": held_back,
            "full": true,
            "holds_from_seconds": 4 * 3600,
            "problems": [
                { "id": 1, "label": "A" },
                { "id": 2, "label": "B" },
                { "id": 3, "label": "C" },
            ],
            "rows": rows.iter().enumerate().map(|(i, (rank, solved, cells))| json!({
                "rank": rank,
                "user_id": 100 + i,
                "username": format!("t{i}"),
                "display_name": format!("Team {i}"),
                "solved": solved,
                "cells": cells.iter().map(|(status, rejected, pending)| json!({
                    "status": status, "rejected": rejected, "pending": pending,
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        }))
        .unwrap()
    }

    /// Runs of `(id, team, problem, contest seconds, status, accepted, first solve)`.
    pub fn runs(held_back: bool, list: &[(i32, i32, &str, i64, &str, bool, bool)]) -> RunFeed {
        serde_json::from_value(json!({
            "held_back": held_back,
            "more": false,
            "runs": list.iter().map(|(id, team, label, at, status, accepted, first)| json!({
                "id": id, "user_id": team, "username": "t", "display_name": "T",
                "problem_id": 1, "label": label, "contest_seconds": at, "at_seconds": at,
                "submitted_at_ms": 0, "status": status,
                "judged_at_ms": if *status == "judged" { Some(at * 1000 + 500) } else { None },
                "accepted": if *status == "judged" { Some(*accepted) } else { None },
                "first_solve": first,
            })).collect::<Vec<_>>(),
        }))
        .unwrap()
    }

    const UNTRIED: (&str, u32, u32) = ("untried", 0, 0);
    const SOLVED: (&str, u32, u32) = ("solved", 0, 0);

    #[test]
    fn a_story_a_verdict_made_names_when_it_was_given() {
        let feed = runs(
            false,
            &[
                (5, 100, "B", 900, "pending", false, false),
                (4, 100, "A", 800, "judged", false, false),
                (3, 100, "A", 700, "judged", true, false),
                (2, 100, "B", 600, "judged", true, false),
                (1, 101, "A", 650, "judged", true, true),
            ],
        );
        let at = |reason: Reason| verdict_at_ms(&reason, &feed, &solving(&feed));
        // A solve: the run that solved the problem, never one after it.
        assert_eq!(
            at(Reason::Solve {
                team: 100,
                problem: "A".into(),
                misses: 0
            }),
            Some(700_500)
        );
        assert_eq!(
            at(Reason::FirstSolve {
                team: 101,
                problem: "A".into()
            }),
            Some(650_500)
        );
        // A move on the board: the team's latest accepted run; one still
        // being judged tells no time.
        assert_eq!(at(Reason::NewLeader { team: 100 }), Some(700_500));
        assert_eq!(
            at(Reason::Overtake {
                team: 101,
                place: 1,
                from: 2,
                tied: false
            }),
            Some(650_500)
        );
        // No verdict made these.
        assert_eq!(at(Reason::FreezeSoon { minutes: 5 }), None);
        assert_eq!(
            at(Reason::Waiting {
                team: 100,
                problem: "B".into()
            }),
            None
        );
        assert_eq!(at(Reason::NewLeader { team: 102 }), None);
    }

    #[test]
    fn a_problem_solved_again_is_no_solve() {
        let b = board(false, &[(1, 1, &[SOLVED, UNTRIED, UNTRIED])]);
        let feed = runs(
            false,
            &[
                (1, 100, "A", 100, "judged", true, false),
                (9, 100, "A", 3000, "judged", true, false),
            ],
        );
        let solving = solving(&feed);
        assert_eq!(solving, HashSet::from([1]));
        assert!(solves(&b, &feed, &solving, 3010).is_empty());
        assert_eq!(solves(&b, &feed, &solving, 110).len(), 1);
        // Nor does it time a later story of the team.
        let reason = Reason::NewLeader { team: 100 };
        assert_eq!(verdict_at_ms(&reason, &feed, &solving), Some(100_500));
    }

    #[test]
    fn a_run_ages_on_the_contests_clock_not_its_teams_own() {
        let b = board(false, &[(1, 1, &[SOLVED, UNTRIED, UNTRIED])]);
        let mut feed = runs(
            false,
            &[
                (2, 100, "A", 3000, "judged", true, true),
                (1, 100, "B", 2900, "judged", false, false),
            ],
        );
        // The team started forty minutes late.
        feed.runs[0].contest_seconds = 600;
        feed.runs[1].contest_seconds = 500;
        assert_eq!(first_solves(&feed, 3010)[0].until_seconds, 3600);
        assert_eq!(solves(&b, &feed, &solving(&feed), 3010).len(), 1);
        // Its newest run on that clock is the one it works on.
        assert_eq!(working(&b, &feed, 3010)[0].reason.problem(), Some("A"));
    }

    #[test]
    fn a_first_solve_is_news_for_ten_minutes_one_a_problem() {
        let feed = runs(
            false,
            &[
                (1, 100, "A", 600, "judged", true, true),
                (2, 101, "A", 700, "judged", true, false),
                (3, 102, "B", 100, "judged", true, true),
            ],
        );
        let found = first_solves(&feed, 900);
        assert_eq!(found.len(), 1, "B's is over ten minutes old");
        assert_eq!(
            found[0].reason,
            Reason::FirstSolve {
                team: 100,
                problem: "A".into()
            }
        );
        assert_eq!(found[0].until_seconds, 1200);
    }

    #[test]
    fn any_solve_is_news_for_three_minutes_one_a_team_high_in_the_top_ten() {
        let b = board(
            false,
            &[
                (1, 2, &[SOLVED, ("solved", 4, 0), UNTRIED]),
                (20, 1, &[SOLVED, UNTRIED, UNTRIED]),
                (21, 1, &[SOLVED, UNTRIED, UNTRIED]),
            ],
        );
        let feed = runs(
            false,
            &[
                (1, 100, "A", 500, "judged", true, false),
                (2, 100, "B", 550, "judged", true, false),
                (3, 101, "A", 590, "judged", true, false),
                (4, 102, "A", 300, "judged", true, false),
                (5, 102, "B", 595, "judged", false, false),
            ],
        );
        let found = best(solves(&b, &feed, &solving(&feed), 600));
        let told: Vec<_> = found.iter().map(|s| (&s.reason, s.stakes)).collect();
        assert_eq!(
            told,
            [
                (
                    &Reason::Solve {
                        team: 100,
                        problem: "B".into(),
                        misses: 4
                    },
                    Stakes::High
                ),
                (
                    &Reason::Solve {
                        team: 101,
                        problem: "A".into(),
                        misses: 0
                    },
                    Stakes::Filler
                ),
            ],
            "one a team, its newest, with its misses; 102's solve is over three minutes old"
        );
        assert_eq!(found[0].until_seconds, 550 + SOLVE_FRESH_SECONDS);
        assert!(
            found[0].weight > found[1].weight,
            "the top ten before the newer"
        );
    }

    #[test]
    fn about_to_pass_is_normal_only_with_a_top_ten_team() {
        let rows: &[Row] = &[
            (10, 2, &[SOLVED, SOLVED, UNTRIED]),
            (11, 2, &[SOLVED, ("pending", 0, 1), SOLVED]),
            (30, 1, &[SOLVED, UNTRIED, UNTRIED]),
            (31, 1, &[UNTRIED, ("pending", 0, 1), SOLVED]),
        ];
        let pending = &[
            (1, 101, "B", 3000, "pending", false, false),
            (2, 103, "B", 3000, "pending", false, false),
        ];
        let found = about_to_pass(&board(true, rows), &runs(true, pending), 3010);
        let stakes: Vec<(Option<i32>, Stakes)> =
            found.iter().map(|s| (s.reason.team(), s.stakes)).collect();
        assert_eq!(
            stakes,
            [(Some(101), Stakes::Normal), (Some(103), Stakes::Filler)],
            "eleventh could pass tenth; thirty-first could pass thirtieth"
        );
    }

    #[test]
    fn waiting_and_about_to_pass_are_stories_only_in_the_freeze() {
        let rows: &[Row] = &[
            (1, 2, &[SOLVED, SOLVED, UNTRIED]),
            (2, 2, &[SOLVED, ("pending", 0, 1), SOLVED]),
            (3, 2, &[SOLVED, ("rejected", 1, 1), UNTRIED]),
        ];
        let pending = &[
            (9, 102, "B", 3000, "pending", false, false),
            (8, 101, "B", 2990, "pending", false, false),
        ];
        assert!(about_to_pass(&board(false, rows), &runs(false, pending), 3010).is_empty());
        assert!(waiting(&board(false, rows), &runs(false, pending), 3010).is_empty());
        let frozen = board(true, rows);
        let passing = about_to_pass(&frozen, &runs(true, pending), 3010);
        let reasons: Vec<Reason> = passing.into_iter().map(|s| s.reason).collect();
        assert_eq!(
            reasons,
            [
                Reason::AboutToPass {
                    team: 101,
                    problem: "B".into(),
                    passes: 100
                },
                Reason::AboutToPass {
                    team: 102,
                    problem: "B".into(),
                    passes: 101
                },
            ],
            "each solves as many as the team above and waits on B"
        );
        let waits = waiting(&frozen, &runs(true, pending), 3010);
        assert_eq!(waits.len(), 2, "both wait at the top");
        assert_eq!(
            waits[1].reason,
            Reason::Waiting {
                team: 102,
                problem: "B".into()
            }
        );
        assert!(
            waiting(&frozen, &runs(true, pending), 3200).is_empty(),
            "stale"
        );
    }

    #[test]
    fn about_to_pass_ages_with_its_run_though_the_cell_stays_pending() {
        let rows: &[Row] = &[
            (1, 2, &[SOLVED, SOLVED, UNTRIED]),
            (2, 2, &[SOLVED, ("pending", 0, 1), SOLVED]),
        ];
        let frozen = board(true, rows);
        let feed = runs(true, &[(9, 101, "B", 3000, "pending", false, false)]);
        let at = |now| about_to_pass(&frozen, &feed, now);
        assert_eq!(at(3010)[0].until_seconds, 3000 + WAITING_FRESH_SECONDS);
        assert_eq!(at(3000 + WAITING_FRESH_SECONDS).len(), 1);
        for now in (3000 + WAITING_FRESH_SECONDS + 1..3600).step_by(60) {
            assert!(
                at(now).is_empty(),
                "no story at {now}: the cell is still pending"
            );
        }
        // A new run on the problem is news again.
        let again = runs(
            true,
            &[
                (9, 101, "B", 3000, "pending", false, false),
                (12, 101, "B", 3500, "pending", false, false),
            ],
        );
        let story = &about_to_pass(&frozen, &again, 3510)[0];
        assert_eq!(story.until_seconds, 3500 + WAITING_FRESH_SECONDS);
    }

    #[test]
    fn stakes_order_high_first() {
        assert!(Stakes::High < Stakes::Normal && Stakes::Normal < Stakes::Filler);
    }

    #[test]
    fn a_run_after_a_solve_waits_for_nothing() {
        let frozen = board(true, &[(1, 1, &[SOLVED, UNTRIED, UNTRIED])]);
        let again = runs(true, &[(9, 100, "A", 3000, "pending", false, false)]);
        assert!(waiting(&frozen, &again, 3010).is_empty());
    }

    #[test]
    fn many_tries_needs_five_misses_and_a_recent_try() {
        let b = board(
            false,
            &[
                (1, 1, &[SOLVED, ("rejected", 5, 0), UNTRIED]),
                (2, 1, &[SOLVED, ("rejected", 4, 0), UNTRIED]),
            ],
        );
        let recent = runs(
            false,
            &[
                (1, 100, "B", 2000, "judged", false, false),
                (2, 101, "B", 2000, "judged", false, false),
            ],
        );
        let found = many_tries(&b, &recent, 2100);
        assert_eq!(found.len(), 1, "four misses are not enough");
        assert_eq!(
            found[0].reason,
            Reason::ManyTries {
                team: 100,
                problem: "B".into(),
                tries: 5
            }
        );
        assert!(many_tries(&b, &recent, 2000 + TRIES_RECENT_SECONDS + 1).is_empty());
    }

    #[test]
    fn the_freeze_is_announced_in_its_last_five_minutes() {
        let b = board(false, &[(1, 1, &[SOLVED, UNTRIED, UNTRIED])]);
        assert!(freeze_soon(&b, 4 * 3600 - 301).is_none());
        let soon = freeze_soon(&b, 4 * 3600 - 61).unwrap();
        assert_eq!(soon.reason, Reason::FreezeSoon { minutes: 2 });
        assert!(freeze_soon(&board(true, &[]), 4 * 3600 - 61).is_none());
    }

    #[test]
    fn a_team_with_no_result_has_no_place_and_leads_nothing() {
        let zero = board(false, &[(1, 0, &[UNTRIED; 3]), (1, 0, &[UNTRIED; 3])]);
        assert!(leader(&zero).is_none());
        let one = board(
            false,
            &[(1, 1, &[SOLVED, UNTRIED, UNTRIED]), (2, 0, &[UNTRIED; 3])],
        );
        assert_eq!(leader(&one).map(|r| r.user_id), Some(100));
    }
}
