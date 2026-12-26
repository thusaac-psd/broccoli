//! The board a contest plugin serves for broadcast overlays: every team's
//! row in board order, in one shape whatever the contest's rules, so an
//! overlay draws any contest's board without knowing its type.
//!
//! A plugin builds a [`BoardFeed`] and serves it as its route's JSON body,
//! beside its run feed ([`crate::run_feed`]). A field the plugin does not
//! know, or the viewer may not see, is left out of the JSON rather than sent
//! as `null`.

use serde::{Deserialize, Serialize};

/// A contest's board, as one viewer may see it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardFeed {
    /// The board is holding results back from this viewer right now: it is
    /// frozen, so a try made in the freeze shows only as
    /// [`CellStatus::Pending`].
    pub held_back: bool,
    /// Where the board holds results back from, in whole seconds of
    /// contest time, while a hold is on or still to come: a scoreboard freeze
    /// before its reveal. An overlay counts down to it, and names it while
    /// [`held_back`](Self::held_back) is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holds_from_seconds: Option<i64>,
    /// `rows` holds every team. When false `rows` holds at most the
    /// viewer's own row: the contest keeps its board to itself.
    pub full: bool,
    /// The board shows this viewer no problem's result, only what the rows
    /// carry themselves (a total, or nothing): every cell reads
    /// [`CellStatus::Untried`] whatever its team did, so an overlay says the
    /// results are hidden instead of counting the cells.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub problem_results_hidden: bool,
    /// The contest's problems, in board order. Every row's `cells` follows
    /// this order.
    pub problems: Vec<BoardProblem>,
    /// Every team, in board order: ranked teams by rank, then the unranked.
    pub rows: Vec<BoardRow>,
    /// What a rejected try costs, in a contest that ranks by time and
    /// penalty. A reader that ranks the runs itself needs it to reach the
    /// board's own order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub penalty: Option<TryPenalty>,
}

/// The time a rejected try adds to a solved problem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TryPenalty {
    /// Minutes added for each rejected try before the solve.
    pub minutes_per_try: i64,
    /// A try that did not compile counts as a rejected try.
    pub compile_error_counts: bool,
}

/// Whether a board read by this reader names its problems
/// ([`BoardProblem::name`]): once the contest has started, and only for a
/// reader who may read its problem list anyway: staff (`staff`), a
/// participant, or a broadcast key. A board can be public while the problem
/// list is not, so an anonymous spectator or a signed-in non-participant
/// reads labels only.
pub fn names_problems(contest: &crate::types::RouteContest, staff: bool) -> bool {
    contest.phase.stage() != crate::types::ContestStage::Before
        && (staff || contest.participant || contest.broadcast.is_some())
}

/// One problem column of a [`BoardFeed`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardProblem {
    pub id: i32,
    /// The problem's label in the contest.
    pub label: String,
    /// The problem's title, for a reader who may read the contest's problem
    /// list once it has started ([`names_problems`]); any other reader gets
    /// the label alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The most a cell of this problem can score, in a contest that scores
    /// problems.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_score: Option<f64>,
}

/// One team's row of a [`BoardFeed`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardRow {
    /// The team's place; absent for a team the board does not rank (a
    /// disqualified one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<u32>,
    pub user_id: i32,
    pub username: String,
    /// The name the contest shows for the team.
    pub display_name: String,
    /// The people the team's account stands for, in roster order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<String>,
    /// The school or organisation the team comes from
    /// (`contest_user.organization`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    /// The team's name where its full one does not fit: a tight column, a
    /// lower third (`contest_user.short_name`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_name: Option<String>,
    /// The content hash of the team's school logo (`contest_user.logo_hash`);
    /// the host serves it at `/api/v1/contests/{id}/team-images/{hash}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo_hash: Option<String>,
    /// The content hash of the team's photo (`contest_user.photo_hash`),
    /// served the same way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photo_hash: Option<String>,
    /// Problems solved, in a contest that counts them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solved: Option<u32>,
    /// Penalty time in minutes, in a contest that charges it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub penalty_minutes: Option<i64>,
    /// Total score, in a contest that scores problems.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    /// The team stands disqualified: shown, unranked, counted nowhere.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disqualified: bool,
    /// One cell per problem, in [`BoardFeed::problems`] order.
    pub cells: Vec<BoardCell>,
}

/// Where a team stands on one problem, as a board draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellStatus {
    /// Never tried.
    Untried,
    /// Solved.
    Solved,
    /// Scored, but not in full, in a contest that scores problems.
    Partial,
    /// Tried and not solved, every result shown.
    Rejected,
    /// Not solved, with tries whose result the viewer is not shown: held
    /// back, or still being judged.
    Pending,
}

/// One cell of a [`BoardRow`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardCell {
    pub status: CellStatus,
    /// The cell is the problem's first solve in the contest.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first_solve: bool,
    /// Tries rejected (before the solve, on a solved cell) whose results
    /// the viewer is shown.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rejected: u32,
    /// Tries whose results the viewer is not shown.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pending: u32,
    /// The contest minute of the solve, on the team's own clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solved_minute: Option<i64>,
    /// The problem's score on the board, in a contest that scores problems.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
}

impl BoardCell {
    /// A problem never tried.
    pub fn untried() -> Self {
        Self {
            status: CellStatus::Untried,
            first_solve: false,
            rejected: 0,
            pending: 0,
            solved_minute: None,
            score: None,
        }
    }
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A field unknown or hidden is left out, never `null`, and counts of
    /// nothing say nothing.
    #[test]
    fn a_board_leaves_out_what_it_does_not_show() {
        let feed = BoardFeed {
            held_back: true,
            holds_from_seconds: Some(14_400),
            full: true,
            problem_results_hidden: false,
            problems: vec![
                BoardProblem {
                    id: 10,
                    label: "A".into(),
                    name: None,
                    max_score: None,
                },
                BoardProblem {
                    id: 11,
                    label: "B".into(),
                    name: None,
                    max_score: Some(100.0),
                },
            ],
            rows: vec![BoardRow {
                rank: Some(1),
                user_id: 3,
                username: "ana".into(),
                display_name: "Ana".into(),
                members: vec![],
                organization: Some("Tsinghua University".into()),
                short_name: None,
                logo_hash: Some("ab12".into()),
                photo_hash: None,
                solved: Some(1),
                penalty_minutes: Some(41),
                score: None,
                disqualified: false,
                cells: vec![BoardCell {
                    status: CellStatus::Solved,
                    first_solve: true,
                    rejected: 1,
                    solved_minute: Some(21),
                    ..BoardCell::untried()
                }],
            }],
            penalty: None,
        };
        assert_eq!(
            serde_json::to_value(&feed).unwrap(),
            serde_json::json!({
                "held_back": true,
                "holds_from_seconds": 14_400,
                "full": true,
                "problems": [
                    { "id": 10, "label": "A" },
                    { "id": 11, "label": "B", "max_score": 100.0 },
                ],
                "rows": [{
                    "rank": 1, "user_id": 3, "username": "ana", "display_name": "Ana",
                    "organization": "Tsinghua University", "logo_hash": "ab12",
                    "solved": 1, "penalty_minutes": 41,
                    "cells": [{
                        "status": "solved", "first_solve": true, "rejected": 1,
                        "solved_minute": 21,
                    }],
                }],
            })
        );
        assert_eq!(
            serde_json::to_value(BoardCell::untried()).unwrap(),
            serde_json::json!({ "status": "untried" })
        );
        let back: BoardFeed = serde_json::from_value(serde_json::to_value(&feed).unwrap()).unwrap();
        assert_eq!(back, feed);
    }

    /// A board names its problems only once the contest has started, and
    /// only to a reader who may read the problem list anyway.
    #[test]
    fn a_problem_is_named_only_to_who_may_read_the_problem_list() {
        use crate::types::{BroadcastScope, ContestPhase, RouteContest};
        let contest = |phase, participant, broadcast| RouteContest {
            id: 1,
            contest_type: None,
            is_public: true,
            phase,
            participant,
            broadcast,
            results_held: None,
            results_hold: None,
        };
        let running = ContestPhase::Running;
        // An anonymous spectator, or a signed-in non-participant.
        assert!(!names_problems(&contest(running, false, None), false));
        assert!(names_problems(&contest(running, true, None), false));
        assert!(names_problems(&contest(running, false, None), true));
        assert!(names_problems(
            &contest(running, false, Some(BroadcastScope::Overlay)),
            false
        ));
        assert!(names_problems(
            &contest(ContestPhase::Ended, true, None),
            false
        ));
        // Before the start, no one.
        assert!(!names_problems(
            &contest(ContestPhase::Upcoming, true, None),
            true
        ));
    }

    /// A started contest names its problems, and a contest that ranks by
    /// time says what a rejected try costs.
    #[test]
    fn a_board_names_its_problems_and_the_cost_of_a_try() {
        let feed = BoardFeed {
            held_back: false,
            holds_from_seconds: None,
            full: true,
            problem_results_hidden: false,
            problems: vec![BoardProblem {
                id: 10,
                label: "A".into(),
                name: Some("Apples".into()),
                max_score: None,
            }],
            rows: vec![],
            penalty: Some(TryPenalty {
                minutes_per_try: 20,
                compile_error_counts: false,
            }),
        };
        let value = serde_json::to_value(&feed).unwrap();
        assert_eq!(value["problems"][0]["name"], "Apples");
        assert_eq!(
            value["penalty"],
            serde_json::json!({ "minutes_per_try": 20, "compile_error_counts": false })
        );
        let back: BoardFeed = serde_json::from_value(value).unwrap();
        assert_eq!(back, feed);
    }
}
