//! The contest's run feed: its latest runs, latest first, for an overlay's
//! "latest runs" ticker, in the run-feed shape every contest plugin serves
//! (`broccoli_server_sdk::run_feed`). A run shows its score only as the
//! scoreboard the same viewer reads shows it (`BoardView`): the problem's
//! score on the board once the run counted, never the run's own score, which
//! the board never shows (a run below the contestant's best leaves the board
//! as it was).
//!
//! Its cost is bounded by the feed's length, not the contest's size: it reads
//! the latest runs first, then only the history of the cells those runs
//! touch, through the board's own rule for which runs a cell reads
//! (`scoreboard::counted_runs_sql`).

use std::collections::{BTreeSet, HashMap, HashSet};

use broccoli_server_sdk::run_feed::{FeedRun, RunFeed, RunStatus};
use broccoli_server_sdk::sealed::Sealed;
use broccoli_server_sdk::types::{ContestClock, ParticipantTime, TestCaseRow, UserIdentity};
use serde::Deserialize;

use crate::case_ratios::CaseRatios;
use crate::config::{ScoreDetail, SubtaskDef, round_score};
use crate::scoreboard::{BoardView, SCORE_EPSILON};
use crate::scoring::{score_best_tokened_or_last, score_max_submission};

use broccoli_server_sdk::prelude::*;

/// Whether a run's result has landed, which a board that holds scores back
/// does not tell either.
#[derive(Debug, Clone, Copy, Deserialize)]
pub(crate) struct Landed {
    /// It holds its standing result (`contest::standing_result`).
    pub(crate) standing: bool,
    /// When, in epoch ms; `None` while it waits.
    pub(crate) judged_ms: Option<i64>,
}

/// One of the contest's latest runs, as the feed lists it.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct LatestRun {
    pub(crate) id: i32,
    pub(crate) problem_id: i32,
    /// When it was made, in epoch ms.
    pub(crate) created_ms: i64,
    /// The language it is written in.
    pub(crate) language: String,
    #[serde(flatten)]
    pub(crate) landed: Sealed<Landed>,
    #[serde(flatten)]
    pub(crate) who: UserIdentity,
    /// Its contestant is disqualified: the feed marks the run.
    pub(crate) disqualified: bool,
    /// Its contestant's own time (`contest::participant_time_sql`), which
    /// the handler places the run on.
    pub(crate) participant_time: ParticipantTime,
}

impl LatestRun {
    fn at(&self) -> (i64, i32) {
        (self.created_ms, self.id)
    }
}

/// A run a board cell reads (`scoreboard::counted_runs_sql`), with what the
/// cell's scoring reads of it.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct CountedRun {
    pub(crate) id: i32,
    pub(crate) user_id: i32,
    pub(crate) problem_id: i32,
    pub(crate) created_ms: i64,
    /// Its judgement's score.
    pub(crate) score: f64,
    /// Its judgement's case ratios, read only for sum-best-subtask scoring.
    pub(crate) ratios: Option<CaseRatios>,
    /// The maximum its judgement was scored against (`JUDGED_MAX_SCORE`).
    pub(crate) max_score: Option<f64>,
}

impl CountedRun {
    fn at(&self) -> (i64, i32) {
        (self.created_ms, self.id)
    }
}

/// How the board scores a problem's cell from the runs it reads, by the
/// contest's scoring mode, with the same arithmetic as the board's loaders.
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
    /// The cell's score from `runs`, the runs it reads, oldest first. A cell
    /// with no run scores 0.
    fn score(&self, problem_id: i32, runs: &[&CountedRun]) -> f64 {
        match self {
            CellRule::MaxSubmission => runs
                .iter()
                .fold(0.0, |best, row| score_max_submission(row.score, best)),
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
                    .map(|row| row.score)
                    .reduce(f64::max)
                    .unwrap_or(0.0);
                let last = runs.last().map_or(0.0, |row| row.score);
                score_best_tokened_or_last(tokened_best, last)
            }
        }
    }

    /// The maximum the board shows the cell against, as its loaders pick
    /// it: the one the earliest run holding the cell's `score` was judged
    /// against, else (and always for the sum of best subtasks, scored now)
    /// the problem's current maximum, `None` when that is unknown.
    fn max_score(&self, runs: &[&CountedRun], score: f64, problem_max: Option<f64>) -> Option<f64> {
        let holds = |row: &&&CountedRun| row.score >= score - SCORE_EPSILON;
        let holder = match self {
            CellRule::MaxSubmission => runs.iter().find(holds),
            CellRule::BestTokenedOrLast(tokened) => {
                let last = runs.len().checked_sub(1);
                runs.iter()
                    .enumerate()
                    .filter(|(i, row)| tokened.contains(&row.id) || Some(*i) == last)
                    .map(|(_, row)| row)
                    .find(holds)
            }
            CellRule::SumBestSubtask(_) => None,
        };
        holder.and_then(|row| row.max_score).or(problem_max)
    }

    /// Whether the cell's judged maximum may be missing, so the problem's
    /// current maximum is needed for `run`'s problem.
    pub(crate) fn needs_problem_max(&self, run: &CountedRun) -> bool {
        matches!(self, CellRule::SumBestSubtask(_)) || run.max_score.is_none()
    }
}

/// What the feed shows of each run, besides its runs.
pub(crate) struct FeedView<'a> {
    /// The board the viewer reads.
    pub(crate) view: BoardView,
    pub(crate) rule: CellRule<'a>,
    /// The contestants whose board row shows no score.
    pub(crate) undecided: &'a BTreeSet<i32>,
    /// Each problem's current maximum, where a cell may need it.
    pub(crate) problem_max: &'a HashMap<i32, f64>,
    /// Each problem's label in the contest.
    pub(crate) labels: &'a HashMap<i32, String>,
}

/// The run feed of `latest`, latest first, each run with the score the
/// board shows for its problem once it counted ([`FeedRun::score`]), from
/// `counted`, the runs the cells of `latest` read. A run is pending while it
/// is judged and wherever the viewer's board holds problem scores back
/// (`held_back`): a feedback level that shows a total alone or nothing.
/// `contest_seconds` places a run on its contestant's clock, `clock` on the
/// contest's own.
pub(crate) fn run_feed(
    latest: &[LatestRun],
    counted: &[CountedRun],
    feed: &FeedView,
    contest_seconds: impl Fn(&LatestRun) -> i64,
    clock: &ContestClock,
) -> RunFeed {
    let held_back = !feed.view.shows_problem_scores();
    let mut cells: HashMap<(i32, i32), Vec<&CountedRun>> = HashMap::new();
    for row in counted {
        cells
            .entry((row.user_id, row.problem_id))
            .or_default()
            .push(row);
    }
    for runs in cells.values_mut() {
        runs.sort_by_key(|row| row.at());
    }
    let mut rows: Vec<&LatestRun> = latest.iter().collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.at()));
    let runs = rows
        .into_iter()
        .map(|row| {
            let landed = row
                .landed
                .open(&feed.view.level, &ScoreDetail::Parts)
                .filter(|landed| landed.standing);
            let cell =
                (landed.is_some() && !feed.undecided.contains(&row.who.user_id)).then(|| {
                    let runs = cells
                        .get(&(row.who.user_id, row.problem_id))
                        .map_or(&[][..], Vec::as_slice);
                    let upto = &runs[..runs.partition_point(|counted| counted.at() <= row.at())];
                    let score = round_score(feed.rule.score(row.problem_id, upto));
                    let max = feed
                        .rule
                        .max_score(upto, score, feed.problem_max.get(&row.problem_id).copied())
                        .map(round_score);
                    let accepted = max.map(|max| max > 0.0 && score >= max - SCORE_EPSILON);
                    (score, accepted)
                });
            FeedRun {
                id: row.id,
                user_id: row.who.user_id,
                username: row.who.username.clone(),
                display_name: row.who.display_label().to_owned(),
                problem_id: row.problem_id,
                label: feed
                    .labels
                    .get(&row.problem_id)
                    .cloned()
                    .unwrap_or_default(),
                language: Some(row.language.clone()),
                contest_seconds: contest_seconds(row),
                at_seconds: clock.elapsed_ms(row.created_ms).max(0).div_euclid(1_000),
                status: if landed.is_some() {
                    RunStatus::Judged
                } else {
                    RunStatus::Pending
                },
                accepted: cell.and_then(|(_, accepted)| accepted),
                verdict: None,
                score: cell.map(|(score, _)| score),
                first_solve: false,
                disqualified: row.disqualified,
                submitted_at_ms: row.created_ms,
                judged_at_ms: landed.and_then(|landed| landed.judged_ms),
            }
        })
        .collect();
    RunFeed {
        held_back,
        runs,
        more: false,
    }
}

// -- API: GET /contests/{contest_id}/runs --------------------------------

/// How many runs the feed holds.
const RUN_FEED_LENGTH: i64 = 100;

/// The contest's `RUN_FEED_LENGTH` latest runs on `problem_ids`, or
/// `TEAM_RUNS` of `team`'s alone, latest first; or, for a page (`after`),
/// one more than `PAGE_RUNS` of those with ids above it, lowest first, so
/// the page knows whether more follow. Each comes with its contestant's
/// name and own time: one statement. A removed contestant's runs and
/// staff's stay off, as off the board.
fn load_latest_runs(
    host: &Host,
    contest_id: i32,
    problem_ids: &[i32],
    team: Option<i32>,
    after: Option<i32>,
) -> Result<Vec<LatestRun>, SdkError> {
    if problem_ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut p = Params::new();
    let contest_placeholder = p.bind(contest_id);
    let problem_placeholders: Vec<String> = problem_ids.iter().map(|id| p.bind(*id)).collect();
    let team_filter = match team {
        Some(user_id) => format!(" AND s.user_id = {}", p.bind(user_id)),
        None => String::new(),
    };
    let (after_filter, order) = match after {
        Some(id) => (format!(" AND s.id > {}", p.bind(id)), "s.id ASC"),
        None => (String::new(), "s.created_at DESC, s.id DESC"),
    };
    let limit_placeholder = p.bind(match (after, team) {
        (Some(_), _) => broccoli_server_sdk::run_feed::PAGE_RUNS as i64 + 1,
        (None, Some(_)) => broccoli_server_sdk::run_feed::TEAM_RUNS as i64,
        (None, None) => RUN_FEED_LENGTH,
    });
    let sql = format!(
        "SELECT s.id, s.user_id, s.problem_id, s.language, \
                {created} AS created_ms, {judged} AS judged_ms, \
                ({standing}) AS standing, \
                u.username, u.display_name, \
                cu.disqualified_at IS NOT NULL AS disqualified, \
                {participant_time} AS participant_time \
         FROM submission s \
         JOIN contest_user cu ON cu.contest_id = s.contest_id AND cu.user_id = s.user_id \
         JOIN \"user\" u ON u.id = s.user_id \
         WHERE s.contest_id = {contest_placeholder} \
           AND s.problem_id IN ({problems}){team_filter}{after_filter} \
         ORDER BY {order} \
         LIMIT {limit_placeholder}",
        created = broccoli_server_sdk::contest::instant_ms_sql("s.created_at"),
        judged = broccoli_server_sdk::contest::instant_ms_sql("s.judged_at"),
        standing = broccoli_server_sdk::contest::standing_result("s"),
        participant_time = broccoli_server_sdk::contest::participant_time_sql("cu"),
        problems = problem_placeholders.join(","),
    );
    host.db.query_with_args(&sql, &p.into_args())
}

/// Every run the board's cells of `latest` read under `mode`
/// (`scoreboard::counted_runs_sql`): one statement, over those cells only.
/// A cell's runs newer than the feed's latest run of it may be read too (a
/// page stops before them); [`run_feed`] counts only those up to each run.
fn load_counted_runs(
    host: &Host,
    contest_id: i32,
    mode: crate::config::ScoringMode,
    latest: &[LatestRun],
) -> Result<Sealed<Vec<CountedRun>>, SdkError> {
    use crate::case_ratios::JUDGED_MAX_SCORE;
    use crate::config::ScoringMode;

    let cells: BTreeSet<(i32, i32)> = latest
        .iter()
        .map(|row| (row.who.user_id, row.problem_id))
        .collect();
    if cells.is_empty() {
        return Ok(Sealed::new(Vec::new()));
    }
    let users: BTreeSet<i32> = cells.iter().map(|(user_id, _)| *user_id).collect();
    let problems: BTreeSet<i32> = cells.iter().map(|(_, problem_id)| *problem_id).collect();
    let mut p = Params::new();
    let contest_placeholder = p.bind(contest_id);
    let user_placeholders: Vec<String> = users.iter().map(|id| p.bind(*id)).collect();
    let problem_placeholders: Vec<String> = problems.iter().map(|id| p.bind(*id)).collect();
    let cell_placeholders: Vec<String> = cells
        .iter()
        .map(|(user_id, problem_id)| format!("({}, {})", p.bind(*user_id), p.bind(*problem_id)))
        .collect();
    let ratios = if mode == ScoringMode::SumBestSubtask {
        "cr.ratios"
    } else {
        "NULL::jsonb"
    };
    let sql = format!(
        "SELECT s.id, s.user_id, s.problem_id, \
                {created} AS created_ms, \
                COALESCE(sj.score, 0.0) AS score, \
                {ratios} AS ratios, \
                {JUDGED_MAX_SCORE} AS max_score \
         FROM {counted} \
           AND s.contest_id = {contest_placeholder} \
           AND s.user_id IN ({users}) \
           AND s.problem_id IN ({problems}) \
           AND (s.user_id, s.problem_id) IN ({cells})",
        created = broccoli_server_sdk::contest::instant_ms_sql("s.created_at"),
        counted = crate::scoreboard::counted_runs_sql(mode),
        users = user_placeholders.join(","),
        problems = problem_placeholders.join(","),
        cells = cell_placeholders.join(","),
    );
    host.db
        .query_with_args(&sql, &p.into_args())
        .map(Sealed::new)
}

/// The contest's latest runs, latest first, for whoever reads the full
/// scoreboard: each with its problem's score as that viewer's board shows
/// it, or pending where the board holds scores back.
pub fn handle_runs(host: &Host, req: &PluginHttpRequest) -> Result<Answer<RunFeed>, ApiError> {
    use crate::config::{ContestConfig, ScoringMode};
    use crate::scoreboard::{OwnClocks, elapsed_seconds, load_tokened};

    let team = broccoli_server_sdk::run_feed::team_of(&req.query).map_err(|_| -> ApiError {
        PluginHttpResponse::refuse(
            400,
            crate::refusal::Refusal::BadTeam,
            "user_id names no user",
        )
        .into()
    })?;
    let after = broccoli_server_sdk::run_feed::after_of(&req.query).map_err(|_| -> ApiError {
        PluginHttpResponse::refuse(
            400,
            crate::refusal::Refusal::BadCursor,
            "after names no run",
        )
        .into()
    })?;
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
    // feed: it would name every contestant who submitted. With the board
    // shown to organizers only, that is every viewer but staff, a broadcast
    // key included, until the contest ends.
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
    let labels: HashMap<i32, String> = problems
        .into_iter()
        .map(|p| (p.problem_id, p.label))
        .collect();
    let latest = load_latest_runs(host, contest_id, &problem_ids, team, after)?;

    // What the board's cells read, only where the board shows them, and only
    // for the cells, contestants and problems of the latest runs.
    let scores = view.shows_problem_scores() && !latest.is_empty();
    let touched_problems: BTreeSet<i32> = latest.iter().map(|row| row.problem_id).collect();
    let touched_users: Vec<i32> = latest
        .iter()
        .map(|row| row.who.user_id)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut subtasks = HashMap::new();
    let mut tokened = HashSet::new();
    let mut undecided = BTreeSet::new();
    if scores {
        match config.scoring_mode {
            ScoringMode::SumBestSubtask => {
                for &problem_id in &touched_problems {
                    let task_config = crate::load_task_config(host, contest_id, problem_id)?;
                    subtasks.insert(
                        problem_id,
                        crate::load_effective_subtasks(host, problem_id, &task_config)?,
                    );
                }
            }
            ScoringMode::BestTokenedOrLast => {
                let (ids, broken) = load_tokened(host, contest_id, &touched_users)?;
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
    let counted = if scores {
        load_counted_runs(host, contest_id, config.scoring_mode, &latest)?
    } else {
        Sealed::new(Vec::new())
    };
    let counted = counted
        .open(&view.level, &ScoreDetail::Parts)
        .map_or(&[][..], Vec::as_slice);
    // A problem's current maximum, only where a cell may be shown against
    // it: under the sum of best subtasks (its subtasks are loaded), or a
    // judgement that stored no maximum of its own.
    let mut problem_max = HashMap::new();
    let needs_max: BTreeSet<i32> = counted
        .iter()
        .filter(|row| rule.needs_problem_max(row))
        .map(|row| row.problem_id)
        .collect();
    for problem_id in needs_max {
        let max = match subtasks.get(&problem_id) {
            Some((test_cases, defs)) => crate::subtasks::problem_max_score(defs, test_cases),
            None => {
                let task_config = crate::load_task_config(host, contest_id, problem_id)?;
                let (test_cases, defs) =
                    crate::load_effective_subtasks(host, problem_id, &task_config)?;
                crate::subtasks::problem_max_score(&defs, &test_cases)
            }
        };
        problem_max.insert(problem_id, max);
    }

    let clock = contest::clock(host, contest_id)?.clock;
    let times: HashMap<i32, ParticipantTime> = latest
        .iter()
        .map(|row| (row.who.user_id, row.participant_time.clone()))
        .collect();
    let clocks = OwnClocks::new(clock.clone(), &times);
    let feed = run_feed(
        &latest,
        counted,
        &FeedView {
            view,
            rule,
            undecided: &undecided,
            problem_max: &problem_max,
            labels: &labels,
        },
        |row| elapsed_seconds(&clocks, row.who.user_id, row.created_ms),
        &clock,
    );
    Ok(Answer(match after {
        Some(after) => feed.page_after(after),
        None => feed,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{FeedbackLevel, ScoreboardVisibility};

    fn latest(id: i32, user_id: i32, problem_id: i32) -> LatestRun {
        LatestRun {
            id,
            problem_id,
            created_ms: i64::from(id) * 1_000,
            language: "cpp".into(),
            landed: Sealed::new(Landed {
                standing: true,
                judged_ms: Some(i64::from(id) * 1_000 + 500),
            }),
            disqualified: false,
            who: UserIdentity {
                user_id,
                username: format!("u{user_id}"),
                display_name: None,
            },
            participant_time: ParticipantTime::default(),
        }
    }

    fn pending(row: LatestRun) -> LatestRun {
        LatestRun {
            landed: Sealed::new(Landed {
                standing: false,
                judged_ms: None,
            }),
            ..row
        }
    }

    fn counted(id: i32, user_id: i32, problem_id: i32, score: f64) -> CountedRun {
        CountedRun {
            id,
            user_id,
            problem_id,
            created_ms: i64::from(id) * 1_000,
            score,
            ratios: None,
            max_score: Some(100.0),
        }
    }

    fn view(
        phase: ContestStage,
        staff: bool,
        visibility: ScoreboardVisibility,
        level: FeedbackLevel,
    ) -> BoardView {
        BoardView::for_viewer(phase, staff, visibility, level)
    }

    fn open() -> BoardView {
        view(
            ContestStage::After,
            false,
            ScoreboardVisibility::AdminsOnly,
            FeedbackLevel::Full,
        )
    }

    fn shown(feed: &RunFeed) -> Vec<(i32, RunStatus, Option<f64>, Option<bool>)> {
        feed.runs
            .iter()
            .map(|r| (r.id, r.status, r.score, r.accepted))
            .collect()
    }

    /// Each run as `(id, submitted, judged)`.
    fn times(feed: &RunFeed) -> Vec<(i32, i64, Option<i64>)> {
        feed.runs
            .iter()
            .map(|r| (r.id, r.submitted_at_ms, r.judged_at_ms))
            .collect()
    }

    fn feed_of(
        latest: &[LatestRun],
        counted: &[CountedRun],
        rule: CellRule,
        view: BoardView,
        undecided: &BTreeSet<i32>,
    ) -> RunFeed {
        let labels = HashMap::from([(10, "A".to_owned())]);
        let problem_max = HashMap::from([(10, 100.0)]);
        run_feed(
            latest,
            counted,
            &FeedView {
                view,
                rule,
                undecided,
                problem_max: &problem_max,
                labels: &labels,
            },
            |row| row.created_ms / 1_000,
            &ContestClock::new(0, 3_600_000, Vec::new()),
        )
    }

    /// A spectator reads the full board only once the contest ends, or
    /// during it when the board is shown to every viewer; staff always.
    #[test]
    fn the_feed_shows_where_the_full_board_does() {
        use ScoreboardVisibility::*;
        let full =
            |phase, staff, visibility| view(phase, staff, visibility, FeedbackLevel::Full).full;
        assert!(!full(ContestStage::Before, false, AllContestViewers));
        assert!(!full(ContestStage::During, false, AdminsOnly));
        assert!(full(ContestStage::During, false, AllContestViewers));
        assert!(full(ContestStage::After, false, AdminsOnly));
        assert!(full(ContestStage::During, true, AdminsOnly));
        assert!(full(ContestStage::Before, true, AdminsOnly));
    }

    /// A run shows its problem's board score after it counted, never its
    /// own: a run below the best leaves the cell, and so its score, at the
    /// best. A pending run shows no score, and the feed is latest first.
    #[test]
    fn a_run_shows_its_problems_board_score_not_its_own() {
        let rows = vec![
            latest(1, 7, 10),
            latest(2, 7, 10),
            latest(3, 7, 10),
            latest(4, 8, 10),
            pending(latest(5, 7, 10)),
        ];
        let cells = vec![
            counted(1, 7, 10, 40.0),
            counted(2, 7, 10, 100.0),
            counted(3, 7, 10, 30.0),
            counted(4, 8, 10, 20.0),
        ];
        let during = view(
            ContestStage::During,
            false,
            ScoreboardVisibility::AllContestViewers,
            FeedbackLevel::Full,
        );
        let feed = feed_of(
            &rows,
            &cells,
            CellRule::MaxSubmission,
            during,
            &BTreeSet::new(),
        );
        assert!(!feed.held_back);
        assert_eq!(
            shown(&feed),
            vec![
                (5, RunStatus::Pending, None, None),
                (4, RunStatus::Judged, Some(20.0), Some(false)),
                (3, RunStatus::Judged, Some(100.0), Some(true)),
                (2, RunStatus::Judged, Some(100.0), Some(true)),
                (1, RunStatus::Judged, Some(40.0), Some(false)),
            ]
        );
        let run = &feed.runs[1];
        assert_eq!(
            (
                run.user_id,
                run.username.as_str(),
                run.label.as_str(),
                run.contest_seconds
            ),
            (8, "u8", "A", 4)
        );
    }

    /// At a feedback level whose board shows no problem's score, the feed
    /// holds every result back: each run pending, without a score or a
    /// judged time, until the contest ends; staff always read them.
    #[test]
    fn a_level_that_hides_the_boards_problem_scores_holds_every_run_back() {
        let rows = vec![latest(1, 7, 10), pending(latest(2, 7, 10))];
        let cells = vec![counted(1, 7, 10, 40.0)];
        for level in [FeedbackLevel::TotalOnly, FeedbackLevel::None] {
            let spectator = view(
                ContestStage::During,
                false,
                ScoreboardVisibility::AllContestViewers,
                level,
            );
            let feed = feed_of(
                &rows,
                &cells,
                CellRule::MaxSubmission,
                spectator,
                &BTreeSet::new(),
            );
            assert!(feed.held_back, "{level:?}");
            assert_eq!(
                shown(&feed),
                vec![
                    (2, RunStatus::Pending, None, None),
                    (1, RunStatus::Pending, None, None)
                ],
                "{level:?}"
            );
            assert_eq!(times(&feed), vec![(2, 2_000, None), (1, 1_000, None)]);
            for open in [
                view(
                    ContestStage::After,
                    false,
                    ScoreboardVisibility::AdminsOnly,
                    level,
                ),
                view(
                    ContestStage::During,
                    true,
                    ScoreboardVisibility::AdminsOnly,
                    level,
                ),
            ] {
                let feed = feed_of(
                    &rows,
                    &cells,
                    CellRule::MaxSubmission,
                    open,
                    &BTreeSet::new(),
                );
                assert!(!feed.held_back, "{level:?}");
                assert_eq!(
                    shown(&feed),
                    vec![
                        (2, RunStatus::Pending, None, None),
                        (1, RunStatus::Judged, Some(40.0), Some(false))
                    ],
                    "{level:?}"
                );
                assert_eq!(
                    times(&feed),
                    vec![(2, 2_000, None), (1, 1_000, Some(1_500))]
                );
            }
        }
    }

    /// A run the board's cell does not read (still judged, or no counted
    /// row) moves no score: the later runs score as if it were not there.
    #[test]
    fn a_run_the_board_does_not_read_moves_no_score() {
        let rows = vec![
            pending(latest(1, 7, 10)),
            latest(2, 7, 10),
            latest(3, 7, 10),
        ];
        let cells = vec![counted(3, 7, 10, 30.0)];
        assert_eq!(
            shown(&feed_of(
                &rows,
                &cells,
                CellRule::MaxSubmission,
                open(),
                &BTreeSet::new()
            )),
            vec![
                (3, RunStatus::Judged, Some(30.0), Some(false)),
                (2, RunStatus::Judged, Some(0.0), Some(false)),
                (1, RunStatus::Pending, None, None),
            ]
        );
    }

    /// Best tokened or last: the board shows the better of the best tokened
    /// run and the last, so a lower last run lowers it unless a token holds
    /// the better one. A contestant whose board row shows no score shows
    /// none in the feed.
    #[test]
    fn best_tokened_or_last_follows_the_last_run_and_the_tokens() {
        let rows = vec![latest(1, 7, 10), latest(2, 7, 10), latest(3, 8, 10)];
        let cells = vec![
            counted(1, 7, 10, 100.0),
            counted(2, 7, 10, 30.0),
            counted(3, 8, 10, 50.0),
        ];
        let none = HashSet::new();
        assert_eq!(
            shown(&feed_of(
                &rows,
                &cells,
                CellRule::BestTokenedOrLast(&none),
                open(),
                &BTreeSet::new()
            )),
            vec![
                (3, RunStatus::Judged, Some(50.0), Some(false)),
                (2, RunStatus::Judged, Some(30.0), Some(false)),
                (1, RunStatus::Judged, Some(100.0), Some(true)),
            ]
        );
        let tokened = HashSet::from([1]);
        let undecided = BTreeSet::from([8]);
        assert_eq!(
            shown(&feed_of(
                &rows,
                &cells,
                CellRule::BestTokenedOrLast(&tokened),
                open(),
                &undecided
            )),
            vec![
                (3, RunStatus::Judged, None, None),
                (2, RunStatus::Judged, Some(100.0), Some(true)),
                (1, RunStatus::Judged, Some(100.0), Some(true)),
            ]
        );
    }

    /// A cell is full against the maximum its holding judgement was scored
    /// against, else the problem's current one.
    #[test]
    fn a_full_cell_is_accepted_against_the_boards_maximum() {
        let rows = vec![latest(1, 7, 10), latest(2, 7, 10)];
        let cells = vec![
            CountedRun {
                max_score: Some(60.0),
                ..counted(1, 7, 10, 60.0)
            },
            CountedRun {
                max_score: None,
                ..counted(2, 7, 10, 60.0)
            },
        ];
        assert_eq!(
            shown(&feed_of(
                &rows,
                &cells,
                CellRule::MaxSubmission,
                open(),
                &BTreeSet::new()
            )),
            vec![
                (2, RunStatus::Judged, Some(60.0), Some(true)),
                (1, RunStatus::Judged, Some(60.0), Some(true)),
            ]
        );
        let unknown = vec![CountedRun {
            max_score: None,
            ..counted(1, 7, 10, 60.0)
        }];
        assert_eq!(
            shown(&feed_of(
                &rows[..1],
                &unknown,
                CellRule::MaxSubmission,
                open(),
                &BTreeSet::new()
            )),
            vec![(1, RunStatus::Judged, Some(60.0), Some(false))]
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
        let scored = |id: i32, ratios: &[(i32, f64)]| CountedRun {
            ratios: Some(ratios.iter().copied().collect()),
            max_score: None,
            ..counted(id, 7, 10, 0.0)
        };
        let rows = vec![latest(1, 7, 10), latest(2, 7, 10), latest(3, 7, 10)];
        // Run 3 stored no ratios: the board reads no row of it.
        let cells = vec![
            scored(1, &[(1, 1.0), (2, 0.0)]),
            scored(2, &[(1, 0.0), (2, 1.0)]),
        ];
        assert_eq!(
            shown(&feed_of(
                &rows,
                &cells,
                CellRule::SumBestSubtask(&problems),
                open(),
                &BTreeSet::new()
            )),
            vec![
                (3, RunStatus::Judged, Some(100.0), Some(true)),
                (2, RunStatus::Judged, Some(100.0), Some(true)),
                (1, RunStatus::Judged, Some(50.0), Some(false)),
            ]
        );
    }

    /// The feed is latest first, a later id first among runs made at the
    /// same instant.
    #[test]
    fn the_feed_is_latest_first() {
        let rows = vec![
            latest(1, 7, 10),
            LatestRun {
                created_ms: 3_000,
                ..latest(2, 8, 10)
            },
            latest(3, 7, 10),
        ];
        let feed = feed_of(
            &rows,
            &[],
            CellRule::MaxSubmission,
            open(),
            &BTreeSet::new(),
        );
        let ids: Vec<i32> = feed.runs.iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![3, 2, 1]);
    }
}
