//! The contest's run feed: its latest runs, latest first, for an overlay's
//! "latest runs" ticker. A run shows its score only as the scoreboard the
//! same viewer reads shows it ([`BoardView`]): the problem's score on the
//! board once the run counted, never the run's own score, which the board
//! never shows (a run below the contestant's best leaves the board as it was).

use std::collections::{BTreeSet, HashMap, HashSet};

use broccoli_server_sdk::types::TestCaseRow;
use serde::{Deserialize, Serialize};

use crate::case_ratios::CaseRatios;
use crate::config::{SubtaskDef, round_score};
use crate::scoreboard::BoardView;
use crate::scoring::{score_best_tokened_or_last, score_max_submission};

#[cfg(target_arch = "wasm32")]
use broccoli_server_sdk::prelude::*;

/// One contest submission as the feed reads it: when it was made, whether it
/// holds its standing result, and what its current judgement scored.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct RunRow {
    pub(crate) id: i32,
    pub(crate) user_id: i32,
    pub(crate) problem_id: i32,
    /// When it was made, in epoch ms.
    pub(crate) created_ms: i64,
    /// It holds its standing result (`contest::standing_result`).
    pub(crate) standing: bool,
    /// Its current judgement is of the submission's current epoch.
    pub(crate) epoch_current: bool,
    /// The current judgement's score.
    pub(crate) score: Option<f64>,
    /// The current judgement's case ratios, read only for sum-best-subtask
    /// scoring.
    pub(crate) ratios: Option<CaseRatios>,
}

impl RunRow {
    fn at(&self) -> (i64, i32) {
        (self.created_ms, self.id)
    }
}

/// How the board scores a problem's cell from its contestant's runs, by the
/// contest's scoring mode.
pub(crate) enum CellRule<'a> {
    /// The best score of any run.
    MaxSubmission,
    /// Each subtask's best over every run, added up, under the problem's
    /// current subtasks: per problem, its test cases and subtasks.
    SumBestSubtask(&'a HashMap<i32, (Vec<TestCaseRow>, Vec<SubtaskDef>)>),
    /// The better of the best tokened run and the last run: the runs a token
    /// was spent on.
    BestTokenedOrLast(&'a HashSet<i32>),
}

impl CellRule<'_> {
    /// Whether the board's cell reads `row`, as its loader's query does
    /// (`scoreboard::load_scoreboard_cells`): only a standing result counts.
    fn counts(&self, row: &RunRow) -> bool {
        row.standing
            && match self {
                CellRule::MaxSubmission => row.epoch_current && row.score.is_some(),
                CellRule::SumBestSubtask(_) => row.ratios.is_some(),
                CellRule::BestTokenedOrLast(_) => row.epoch_current,
            }
    }

    /// The cell's score from `runs`, its runs that count, oldest first, by
    /// the board's scoring. A cell with no run scores 0.
    fn score(&self, problem_id: i32, runs: &[&RunRow]) -> f64 {
        match self {
            CellRule::MaxSubmission => runs.iter().fold(0.0, |best, row| {
                score_max_submission(row.score.unwrap_or(0.0), best)
            }),
            CellRule::SumBestSubtask(subtasks) => match subtasks.get(&problem_id) {
                Some((test_cases, defs)) => crate::score::sum_best_subtask_score(
                    defs,
                    test_cases,
                    runs.iter().filter_map(|row| row.ratios.as_ref()),
                ),
                None => 0.0,
            },
            CellRule::BestTokenedOrLast(tokened) => {
                let tokened_best = runs
                    .iter()
                    .filter(|row| tokened.contains(&row.id))
                    .map(|row| row.score.unwrap_or(0.0))
                    .reduce(f64::max)
                    .unwrap_or(0.0);
                let last = runs.last().map_or(0.0, |row| row.score.unwrap_or(0.0));
                score_best_tokened_or_last(tokened_best, last)
            }
        }
    }
}

/// A run's result: still being judged, or holding its standing result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RunResult {
    Pending,
    Scored,
}

/// One run of the feed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct Run {
    /// The submission's id: a key to tell one run from another as its result
    /// arrives. It tells nothing of the result, only that the run exists,
    /// which the feed shows anyway.
    pub(crate) id: i32,
    pub(crate) user_id: i32,
    pub(crate) problem_id: i32,
    /// When it was made, in whole seconds on its contestant's own contest
    /// clock, as the board times a score.
    pub(crate) elapsed_seconds: i64,
    pub(crate) result: RunResult,
    /// The problem's score on the board once this run counted. Absent while
    /// the run is pending, and wherever the viewer's board shows no problem
    /// score: a feedback level that shows a total alone or nothing, or a
    /// contestant whose board row shows no score.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) score: Option<f64>,
}

/// The `limit` latest runs of `rows`, latest first, each with the score the
/// board `view` shows for its problem once it counted ([`Run::score`]).
/// `undecided` are the contestants whose board row shows no score.
pub(crate) fn recent_runs(
    rows: &[RunRow],
    rule: &CellRule,
    view: BoardView,
    undecided: &BTreeSet<i32>,
    elapsed_seconds: impl Fn(&RunRow) -> i64,
    limit: usize,
) -> Vec<Run> {
    let mut cells: HashMap<(i32, i32), Vec<&RunRow>> = HashMap::new();
    if view.shows_problem_scores() {
        for row in rows.iter().filter(|row| rule.counts(row)) {
            cells
                .entry((row.user_id, row.problem_id))
                .or_default()
                .push(row);
        }
        for runs in cells.values_mut() {
            runs.sort_by_key(|row| row.at());
        }
    }
    let mut latest: Vec<&RunRow> = rows.iter().collect();
    latest.sort_by_key(|row| std::cmp::Reverse(row.at()));
    latest
        .into_iter()
        .take(limit)
        .map(|row| {
            let score =
                (row.standing && view.shows_problem_scores() && !undecided.contains(&row.user_id))
                    .then(|| {
                        let runs = cells
                            .get(&(row.user_id, row.problem_id))
                            .map_or(&[][..], Vec::as_slice);
                        let upto = runs.partition_point(|counted| counted.at() <= row.at());
                        round_score(rule.score(row.problem_id, &runs[..upto]))
                    });
            Run {
                id: row.id,
                user_id: row.user_id,
                problem_id: row.problem_id,
                elapsed_seconds: elapsed_seconds(row),
                result: if row.standing {
                    RunResult::Scored
                } else {
                    RunResult::Pending
                },
                score,
            }
        })
        .collect()
}

// -- API: GET /contests/{contest_id}/runs --------------------------------

/// How many runs the feed holds.
#[cfg(target_arch = "wasm32")]
const RUN_FEED_LENGTH: usize = 100;

/// Every participant's submission on a contest problem, oldest first.
#[cfg(target_arch = "wasm32")]
fn load_runs(
    host: &Host,
    contest_id: i32,
    problem_ids: &[i32],
    with_ratios: bool,
) -> Result<Vec<RunRow>, SdkError> {
    if problem_ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut p = Params::new();
    let contest_placeholder = p.bind(contest_id);
    let problem_placeholders: Vec<String> = problem_ids.iter().map(|id| p.bind(*id)).collect();
    let ratios = if with_ratios {
        "cr.ratios"
    } else {
        "NULL::jsonb"
    };
    let sql = format!(
        // A removed contestant's runs and staff's stay off, as off the board.
        "SELECT s.id, s.user_id, s.problem_id, \
                {created} AS created_ms, \
                ({standing}) AS standing, \
                COALESCE(sj.judge_epoch = s.judge_epoch, FALSE) AS epoch_current, \
                sj.score AS score, \
                {ratios} AS ratios \
         FROM submission s \
         JOIN contest_user cu ON cu.contest_id = s.contest_id AND cu.user_id = s.user_id \
         LEFT JOIN submission_judgement sj \
           ON sj.submission_id = s.id AND sj.is_current = TRUE \
         LEFT {join_ratios} \
         WHERE s.contest_id = {contest_placeholder} \
           AND s.problem_id IN ({problems}) \
         ORDER BY s.created_at, s.id",
        created = broccoli_server_sdk::contest::instant_ms_sql("s.created_at"),
        standing = broccoli_server_sdk::contest::standing_result("s"),
        join_ratios = crate::case_ratios::JOIN_JUDGED_RATIOS,
        problems = problem_placeholders.join(","),
    );
    host.db.query_with_args(&sql, &p.into_args())
}

/// The contest's latest runs, latest first, for whoever reads the full
/// scoreboard: each with its problem's score as that viewer's board shows
/// it, or none where the board shows none.
#[cfg(target_arch = "wasm32")]
pub(crate) fn handle_runs(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    use crate::config::{ContestConfig, ScoringMode};
    use crate::scoreboard::{OwnClocks, elapsed_seconds, load_tokened};

    let info = req.contest()?;
    let contest_id = info.id;
    let phase = info.phase.stage();
    let config: ContestConfig = contest::load_config(host, contest_id)?;
    let view = BoardView::for_viewer(
        phase,
        req.is_staff(),
        config.scoreboard_visibility,
        config.feedback_level,
    );
    // A viewer whose board holds only their own row, or none, reads no
    // feed: it would name every contestant who submitted.
    if !view.full {
        return Err(PluginHttpResponse::refuse(
            403,
            crate::refusal::Refusal::RunsHidden,
            "The run feed is shown to whoever reads the full scoreboard",
        )
        .into());
    }

    let problems = contest::problems(host, contest_id)?;
    let problem_ids: Vec<i32> = problems.iter().map(|p| p.problem_id).collect();
    let labels: HashMap<i32, &str> = problems
        .iter()
        .map(|p| (p.problem_id, p.label.as_str()))
        .collect();
    let participants = crate::api::load_participants(host, contest_id, None)?;
    let user_ids: Vec<i32> = participants.iter().map(|p| p.user_id).collect();

    // What the board's cells read, only where the board shows them.
    let scores = view.shows_problem_scores();
    let mut subtasks = HashMap::new();
    let mut tokened = HashSet::new();
    let mut undecided = BTreeSet::new();
    if scores {
        match config.scoring_mode {
            ScoringMode::SumBestSubtask => {
                for &problem_id in &problem_ids {
                    let task_config = crate::load_task_config(host, contest_id, problem_id)?;
                    subtasks.insert(
                        problem_id,
                        crate::load_effective_subtasks(host, problem_id, &task_config)?,
                    );
                }
            }
            ScoringMode::BestTokenedOrLast => {
                let (ids, broken) = load_tokened(host, contest_id, &user_ids)?;
                tokened = ids.into_iter().collect();
                undecided = broken;
            }
            ScoringMode::MaxSubmission => {}
        }
    }
    let rule = match config.scoring_mode {
        ScoringMode::MaxSubmission => CellRule::MaxSubmission,
        ScoringMode::SumBestSubtask => CellRule::SumBestSubtask(&subtasks),
        ScoringMode::BestTokenedOrLast => CellRule::BestTokenedOrLast(&tokened),
    };
    let rows = load_runs(
        host,
        contest_id,
        &problem_ids,
        scores && config.scoring_mode == ScoringMode::SumBestSubtask,
    )?;
    let clocks = OwnClocks::read(host, contest_id)?;
    let names: HashMap<i32, &UserIdentity> = participants.iter().map(|p| (p.user_id, p)).collect();

    let runs: Vec<serde_json::Value> = recent_runs(
        &rows,
        &rule,
        view,
        &undecided,
        |row| elapsed_seconds(&clocks, row.user_id, row.created_ms),
        RUN_FEED_LENGTH,
    )
    .into_iter()
    .map(|run| {
        let who = names.get(&run.user_id);
        let mut value = serde_json::to_value(&run)?;
        if let Some(object) = value.as_object_mut() {
            object.insert(
                "label".into(),
                labels
                    .get(&run.problem_id)
                    .copied()
                    .unwrap_or_default()
                    .into(),
            );
            object.insert(
                "username".into(),
                who.map(|p| p.username.as_str()).unwrap_or_default().into(),
            );
            object.insert(
                "display_name".into(),
                who.map(|p| p.display_label()).unwrap_or_default().into(),
            );
        }
        Ok(value)
    })
    .collect::<Result<_, serde_json::Error>>()?;

    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::json!({
            "phase": phase,
            // Whether a scored run carries its problem's score: the viewer's
            // board shows each problem's score.
            "scores_shown": scores,
            "runs": runs,
        })),
        per_viewer: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{FeedbackLevel, ScoreboardVisibility};

    fn run(id: i32, user_id: i32, problem_id: i32, score: f64) -> RunRow {
        RunRow {
            id,
            user_id,
            problem_id,
            created_ms: i64::from(id) * 1_000,
            standing: true,
            epoch_current: true,
            score: Some(score),
            ratios: None,
        }
    }

    fn pending(row: RunRow) -> RunRow {
        RunRow {
            standing: false,
            score: None,
            ..row
        }
    }

    fn view(
        phase: &str,
        staff: bool,
        visibility: ScoreboardVisibility,
        level: FeedbackLevel,
    ) -> BoardView {
        BoardView::for_viewer(phase, staff, visibility, level)
    }

    fn feed(runs: &[Run]) -> Vec<(i32, RunResult, Option<f64>)> {
        runs.iter().map(|r| (r.id, r.result, r.score)).collect()
    }

    fn latest(rows: &[RunRow], rule: &CellRule, view: BoardView) -> Vec<Run> {
        recent_runs(
            rows,
            rule,
            view,
            &BTreeSet::new(),
            |row| row.created_ms / 1_000,
            100,
        )
    }

    /// A spectator reads the full board only once the contest ends, or
    /// during it when the board is shown to every viewer; staff always.
    #[test]
    fn the_feed_shows_where_the_full_board_does() {
        use ScoreboardVisibility::*;
        let full =
            |phase, staff, visibility| view(phase, staff, visibility, FeedbackLevel::Full).full;
        assert!(!full("before", false, AllContestViewers));
        assert!(!full("during", false, AdminsOnly));
        assert!(full("during", false, AllContestViewers));
        assert!(full("after", false, AdminsOnly));
        assert!(full("during", true, AdminsOnly));
        assert!(full("before", true, AdminsOnly));
    }

    /// A run shows its problem's board score after it counted, never its
    /// own: a run below the best leaves the cell, and so its score, at the
    /// best. A pending run shows no score, and the feed is latest first.
    #[test]
    fn a_run_shows_its_problems_board_score_not_its_own() {
        let rows = vec![
            run(1, 7, 10, 40.0),
            run(2, 7, 10, 70.0),
            run(3, 7, 10, 30.0),
            run(4, 8, 10, 20.0),
            pending(run(5, 7, 10, 0.0)),
        ];
        let open = view(
            "during",
            false,
            ScoreboardVisibility::AllContestViewers,
            FeedbackLevel::Full,
        );
        assert_eq!(
            feed(&latest(&rows, &CellRule::MaxSubmission, open)),
            vec![
                (5, RunResult::Pending, None),
                (4, RunResult::Scored, Some(20.0)),
                (3, RunResult::Scored, Some(70.0)),
                (2, RunResult::Scored, Some(70.0)),
                (1, RunResult::Scored, Some(40.0)),
            ]
        );
        let runs = latest(&rows, &CellRule::MaxSubmission, open);
        assert_eq!(
            (runs[1].user_id, runs[1].problem_id, runs[1].elapsed_seconds),
            (8, 10, 4)
        );
    }

    /// At a feedback level whose board shows no problem's score, the feed
    /// shows none either, until the contest ends; staff always read them.
    #[test]
    fn a_level_that_hides_the_boards_problem_scores_hides_every_runs() {
        let rows = vec![run(1, 7, 10, 40.0), pending(run(2, 7, 10, 0.0))];
        for level in [FeedbackLevel::TotalOnly, FeedbackLevel::None] {
            let spectator = view(
                "during",
                false,
                ScoreboardVisibility::AllContestViewers,
                level,
            );
            assert!(!spectator.shows_problem_scores());
            assert_eq!(
                feed(&latest(&rows, &CellRule::MaxSubmission, spectator)),
                vec![(2, RunResult::Pending, None), (1, RunResult::Scored, None)],
                "{level:?}"
            );
            for open in [
                view("after", false, ScoreboardVisibility::AdminsOnly, level),
                view("during", true, ScoreboardVisibility::AdminsOnly, level),
            ] {
                assert_eq!(
                    feed(&latest(&rows, &CellRule::MaxSubmission, open)),
                    vec![
                        (2, RunResult::Pending, None),
                        (1, RunResult::Scored, Some(40.0))
                    ],
                    "{level:?}"
                );
            }
        }
        let subtasks = view(
            "during",
            false,
            ScoreboardVisibility::AllContestViewers,
            FeedbackLevel::SubtaskScores,
        );
        assert!(subtasks.shows_problem_scores());
    }

    /// The board's cell reads only standing results of the current epoch: a
    /// run still being judged, or one whose judgement is of an older epoch,
    /// leaves the later runs' scores as if it were not there.
    #[test]
    fn a_run_the_board_does_not_read_moves_no_score() {
        let rows = vec![
            pending(run(1, 7, 10, 0.0)),
            RunRow {
                epoch_current: false,
                ..run(2, 7, 10, 90.0)
            },
            run(3, 7, 10, 30.0),
        ];
        let open = view(
            "after",
            false,
            ScoreboardVisibility::AdminsOnly,
            FeedbackLevel::Full,
        );
        assert_eq!(
            feed(&latest(&rows, &CellRule::MaxSubmission, open)),
            vec![
                (3, RunResult::Scored, Some(30.0)),
                (2, RunResult::Scored, Some(0.0)),
                (1, RunResult::Pending, None),
            ]
        );
    }

    /// Best tokened or last: the board shows the better of the best tokened
    /// run and the last, so a lower last run lowers it unless a token holds
    /// the better one. A contestant whose board row shows no score shows
    /// none in the feed.
    #[test]
    fn best_tokened_or_last_follows_the_last_run_and_the_tokens() {
        let rows = vec![
            run(1, 7, 10, 80.0),
            run(2, 7, 10, 30.0),
            run(3, 8, 10, 50.0),
        ];
        let open = view(
            "after",
            false,
            ScoreboardVisibility::AdminsOnly,
            FeedbackLevel::Full,
        );
        let none = HashSet::new();
        assert_eq!(
            feed(&latest(&rows, &CellRule::BestTokenedOrLast(&none), open)),
            vec![
                (3, RunResult::Scored, Some(50.0)),
                (2, RunResult::Scored, Some(30.0)),
                (1, RunResult::Scored, Some(80.0)),
            ]
        );
        let tokened = HashSet::from([1]);
        let undecided = BTreeSet::from([8]);
        let runs = recent_runs(
            &rows,
            &CellRule::BestTokenedOrLast(&tokened),
            open,
            &undecided,
            |_| 0,
            100,
        );
        assert_eq!(
            feed(&runs),
            vec![
                (3, RunResult::Scored, None),
                (2, RunResult::Scored, Some(80.0)),
                (1, RunResult::Scored, Some(80.0)),
            ]
        );
    }

    /// Sum of best subtasks: each run shows the subtasks' bests over it and
    /// the runs before it, under the problem's current subtasks.
    #[test]
    fn sum_best_subtask_adds_each_subtasks_best_so_far() {
        use broccoli_server_sdk::types::TestCaseBodyRef;
        let case = |id: i32, label: &str| TestCaseRow {
            id,
            score: 50.0,
            is_sample: false,
            position: id,
            description: None,
            label: Some(label.into()),
            input: TestCaseBodyRef::Missing,
            expected_output: TestCaseBodyRef::Missing,
            is_custom: false,
        };
        let subtask = |name: &str, case: &str| SubtaskDef {
            name: name.into(),
            scoring_method: crate::config::SubtaskScoringMethod::GroupMin,
            max_score: 50.0,
            test_cases: vec![case.into()],
            depends_on: vec![],
        };
        let problems = HashMap::from([(
            10,
            (
                vec![case(1, "a"), case(2, "b")],
                vec![subtask("s1", "a"), subtask("s2", "b")],
            ),
        )]);
        let scored = |id: i32, ratios: &[(i32, f64)]| RunRow {
            ratios: Some(ratios.iter().copied().collect()),
            ..run(id, 7, 10, 0.0)
        };
        let rows = vec![
            scored(1, &[(1, 1.0), (2, 0.0)]),
            scored(2, &[(1, 0.0), (2, 1.0)]),
            // Its ratios were never stored: the board reads it as no run.
            run(3, 7, 10, 100.0),
        ];
        let open = view(
            "after",
            false,
            ScoreboardVisibility::AdminsOnly,
            FeedbackLevel::Full,
        );
        assert_eq!(
            feed(&latest(&rows, &CellRule::SumBestSubtask(&problems), open)),
            vec![
                (3, RunResult::Scored, Some(100.0)),
                (2, RunResult::Scored, Some(100.0)),
                (1, RunResult::Scored, Some(50.0)),
            ]
        );
    }

    /// The feed holds the `limit` latest runs, a later id first among runs
    /// made at the same instant.
    #[test]
    fn the_feed_holds_the_latest_runs() {
        let rows = vec![
            run(1, 7, 10, 10.0),
            RunRow {
                created_ms: 1_000,
                ..run(2, 8, 10, 20.0)
            },
            run(3, 7, 10, 30.0),
        ];
        let open = view(
            "after",
            false,
            ScoreboardVisibility::AdminsOnly,
            FeedbackLevel::Full,
        );
        let runs = recent_runs(
            &rows,
            &CellRule::MaxSubmission,
            open,
            &BTreeSet::new(),
            |_| 0,
            2,
        );
        assert_eq!(
            feed(&runs),
            vec![
                (3, RunResult::Scored, Some(30.0)),
                (2, RunResult::Scored, Some(20.0)),
            ]
        );
    }
}
