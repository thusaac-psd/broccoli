use std::collections::HashMap;

use broccoli_server_sdk::board_feed::{BoardCell, BoardFeed, BoardProblem, BoardRow};
use broccoli_server_sdk::prelude::*;
use broccoli_server_sdk::sealed::{ResultsGate, Sealed};
use serde::{Deserialize, Serialize};

use crate::config::{
    ContestConfig, FeedbackLevel, ScoreDetail, ScoreboardTiebreaker, ScoreboardVisibility,
    ScoringMode, ShownLevel, SubtaskScoringMethod, TokenMode, round_score,
};
use crate::feedback::viewer_has_token_feedback_for_submission;
use crate::refusal::Refusal;
use crate::score::{SubtaskScoreDetail, load_current_judged_subtasks};
use crate::scoreboard::{
    BoardView, board_cell, combined_score_time_seconds, compare_scoreboard_entries,
    competition_ranks, peer_level,
};
use crate::scoreboard::{ScoreboardCells, load_scoreboard_cells};
use crate::subtasks::{member_ids_and_weights, problem_max_score, shown_members};
use crate::tokens::{TokenState, available_tokens, next_regen_elapsed_min};
use crate::{load_effective_subtasks, load_task_config, load_token_state};

/// What is left of the contestant's tokens once one is spent.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TokensLeft {
    remaining_tokens: u32,
}

/// The contest's settings its pages explain.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ContestInfo {
    scoring_mode: ScoringMode,
    feedback_level: FeedbackLevel,
    scoreboard_visibility: ScoreboardVisibility,
    scoreboard_tiebreaker: ScoreboardTiebreaker,
    token_mode: TokenMode,
}

/// How a problem scores, as far as the viewer's feedback level shows it.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TaskInfo {
    scoring_mode: ScoringMode,
    /// The level this viewer reads results at now: the contest's own while
    /// it runs, everything for staff and once it has ended. A token they
    /// spent on one submission shows more of that one.
    feedback_level: FeedbackLevel,
    /// The problem's maximum, public at every level, as on the scoreboard.
    max_score: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    subtasks: Option<Vec<SubtaskInfo>>,
    /// Each test case's id by its label, for a viewer who may see which test
    /// cases a subtask holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    label_map: Option<HashMap<String, i32>>,
    /// Each test case's maximum by its label, for the same viewer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    test_case_max_scores: Option<HashMap<String, f64>>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SubtaskInfo {
    name: String,
    scoring_method: SubtaskScoringMethod,
    max_score: f64,
    /// For a viewer who may see which test cases it holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    test_cases: Option<Vec<String>>,
    depends_on: Vec<String>,
}

/// The viewer's last judged submission to a problem; each is null where
/// their feedback level withholds it.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SubmissionStatusView {
    last_submission_verdict: Option<String>,
    last_submission_score: Option<f64>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TokenStatus {
    mode: TokenMode,
    available: u32,
    used: u32,
    total: u32,
    next_regen_at: Option<String>,
    tokened_submission_ids: Vec<i32>,
    /// The viewer's submissions a token can be spent on now, newest first:
    /// judged and not yet tokened. A submission's own status cannot say so,
    /// since feedback may withhold it from its owner.
    usable_submissions: Vec<UsableSubmission>,
}

/// The scoreboard as the viewer reads it.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ScoreboardView {
    phase: ContestStage,
    /// Whether the board may still change: the contest runs or a submission
    /// is still being judged. The board polls while it does.
    live: bool,
    scoring_mode: ScoringMode,
    feedback_level: FeedbackLevel,
    scoreboard_visibility: ScoreboardVisibility,
    scoreboard_tiebreaker: ScoreboardTiebreaker,
    /// Each problem's maximum under its current subtasks.
    max_scores: HashMap<i32, f64>,
    /// The contest's problems in its order, with its labels: the board's
    /// columns.
    problems: Vec<BoardColumn>,
    /// Whether `rankings` holds every participant, rather than only the
    /// viewer's own row (or nothing, for a viewer with none).
    full_board: bool,
    /// The rows, in board order.
    rankings: Vec<RankEntry>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct BoardColumn {
    problem_id: i32,
    label: String,
}

/// The subtask results a judgement was scored with.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SubtaskScores {
    /// Null where the viewer reads no subtask's score.
    subtasks: Option<Vec<SubtaskScoreDetail>>,
    /// The maximum the judgement was scored against; null until it stands,
    /// or where the viewer reads no total.
    max_score: Option<f64>,
}

#[derive(Deserialize)]
struct NextRegenAtRow {
    next_regen_at: Option<String>,
}

fn tokens_enabled(config: &ContestConfig) -> bool {
    config.tokens.mode != TokenMode::None
}

pub fn handle_use_token(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<TokensLeft>, ApiError> {
    let user_id = req.require_user_id()?;
    let info = req.contest()?;
    let contest_id = info.id;
    let submission_id: i32 = req.param("submission_id")?;

    #[derive(Deserialize)]
    struct SubmissionInfo {
        user_id: i32,
        contest_id: Option<i32>,
        status: SubmissionStatus,
    }
    let mut p = Params::new();
    let sql = format!(
        "SELECT user_id, contest_id, status FROM submission WHERE id = {}",
        p.bind(submission_id)
    );
    let sub_info = host
        .db
        .query_one_with_args::<SubmissionInfo>(&sql, &p.into_args())?
        .ok_or_else(|| {
            PluginHttpResponse::refuse(404, Refusal::SubmissionNotFound, "Submission not found")
        })?;
    if sub_info.user_id != user_id {
        return Err(PluginHttpResponse::refuse(
            403,
            Refusal::NotYourSubmission,
            "Submission does not belong to you",
        )
        .into());
    }
    if sub_info.contest_id != Some(contest_id) {
        return Err(PluginHttpResponse::refuse(
            400,
            Refusal::SubmissionNotInContest,
            "Submission does not belong to this contest",
        )
        .into());
    }
    // A token reveals a judged result; spent on anything else it would buy
    // nothing.
    if sub_info.status != SubmissionStatus::Judged {
        return Err(PluginHttpResponse::refuse(
            409,
            Refusal::SubmissionNotJudged,
            "Tokens can only be used on a judged submission",
        )
        .into());
    }

    // Tokens may only be spent WHILE the contestant's own contest time runs.
    // Without this gate a participant could POST to this endpoint after their
    // end and, under best_tokened_or_last scoring, rewrite their final task
    // score (and rank): `elapsed_minutes` keeps growing past the end so the
    // regenerating budget usually still shows tokens available. The phase is
    // the contest's, which runs on while a later starter competes, so the
    // contestant's own window decides (`participant_clock`).
    // Tokens regenerate on the same clock: a pause holds them back, and a
    // late start counts from the contestant's start.
    // Nobody spends one while their clock stands: a contest pause or one of
    // theirs alone, as the host refuses a submission then.
    let time = contest::participant_clock(host, contest_id, user_id)?;
    if info.phase != ContestPhase::Running || !time.may_act() {
        return Err(PluginHttpResponse::refuse(
            403,
            Refusal::ContestNotRunning,
            "Tokens can only be used during your contest time",
        )
        .into());
    }

    let contest_config: ContestConfig = contest::load_config(host, contest_id)?;

    if !tokens_enabled(&contest_config) {
        return Err(PluginHttpResponse::refuse(
            400,
            Refusal::TokensDisabled,
            "Tokens are disabled for this contest",
        )
        .into());
    }

    let elapsed_min = (time.now_elapsed_ms().max(0) / 60_000) as u64;

    let token_key = format!("tokens:{contest_id}:{user_id}");
    let tokens_config = contest_config.tokens.clone();
    let token_state = host.storage.modify::<TokenState, _>(&token_key, |state| {
        if available_tokens(&tokens_config, state, elapsed_min) == 0 {
            return Err(SdkError::Other("NO_TOKENS_AVAILABLE".into()));
        }
        if state.tokened_submission_ids.contains(&submission_id) {
            return Err(SdkError::Other("ALREADY_TOKENED".into()));
        }
        state.tokened_submission_ids.push(submission_id);
        Ok(())
    });

    let token_state = match token_state {
        Ok(state) => state,
        Err(SdkError::Other(ref msg)) if msg == "NO_TOKENS_AVAILABLE" => {
            return Err(PluginHttpResponse::refuse(
                400,
                Refusal::NoTokensAvailable,
                "No tokens available",
            )
            .into());
        }
        Err(SdkError::Other(ref msg)) if msg == "ALREADY_TOKENED" => {
            return Err(PluginHttpResponse::refuse(
                400,
                Refusal::AlreadyTokened,
                "Submission already has a token",
            )
            .into());
        }
        Err(e) => return Err(e.into()),
    };

    Ok(Answer(TokensLeft {
        remaining_tokens: available_tokens(&contest_config.tokens, &token_state, elapsed_min),
    }))
}

pub fn handle_contest_info(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<ContestInfo>, ApiError> {
    let contest_id = req.contest()?.id;
    let contest_config: ContestConfig = contest::load_config(host, contest_id)?;

    Ok(Answer(ContestInfo {
        scoring_mode: contest_config.scoring_mode,
        feedback_level: contest_config.feedback_level,
        scoreboard_visibility: contest_config.scoreboard_visibility,
        scoreboard_tiebreaker: contest_config.scoreboard_tiebreaker,
        token_mode: contest_config.tokens.mode,
    }))
}

pub fn handle_task_config(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<TaskInfo>, ApiError> {
    let info = req.contest()?;
    let contest_id = info.id;
    let problem_id = req.problem_id()?;

    let contest_config: ContestConfig = contest::load_config(host, contest_id)?;
    let task_config = load_task_config(host, contest_id, problem_id)?;
    let (test_cases_list, effective_subtasks) =
        load_effective_subtasks(host, problem_id, &task_config)?;

    let staff = req.is_staff();
    let shown = contest_config
        .feedback_level
        .for_scores(staff, info.phase.stage());
    let expose_full_task_feedback = (tokens_enabled(&contest_config) && req.user_id().is_some())
        || shown.level() == FeedbackLevel::Full;

    let shows_subtasks = expose_full_task_feedback || shown.shows(&ScoreDetail::Parts);
    let subtasks = shows_subtasks.then(|| {
        effective_subtasks
            .iter()
            .map(|s| SubtaskInfo {
                name: s.name.clone(),
                scoring_method: s.scoring_method,
                max_score: s.max_score,
                test_cases: expose_full_task_feedback.then(|| {
                    shown_members(s, &test_cases_list, staff)
                        .into_iter()
                        .map(str::to_owned)
                        .collect()
                }),
                depends_on: s.depends_on.clone(),
            })
            .collect()
    });
    let (label_map, test_case_max_scores) = expose_full_task_feedback
        .then(|| member_ids_and_weights(&effective_subtasks, &test_cases_list))
        .unzip();

    Ok(Answer(TaskInfo {
        scoring_mode: contest_config.scoring_mode,
        feedback_level: shown.level(),
        max_score: problem_max_score(&effective_subtasks, &test_cases_list),
        subtasks,
        label_map,
        test_case_max_scores,
    }))
}

pub fn handle_submission_status(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<SubmissionStatusView>, ApiError> {
    let user_id = req.require_user_id()?;
    let info = req.contest()?;
    let contest_id = info.id;
    let phase = info.phase.stage();
    let problem_id = req.problem_id()?;

    #[derive(Deserialize)]
    struct LastResult {
        verdict: Option<String>,
        score: Option<f64>,
    }
    #[derive(Deserialize)]
    struct LastSubmission {
        id: i32,
        #[serde(flatten)]
        result: Sealed<LastResult>,
    }
    let mut p = Params::new();
    let sql = format!(
        "SELECT s.id, sj.verdict, sj.score \
         FROM submission s \
         JOIN submission_judgement sj \
           ON sj.submission_id = s.id \
          AND sj.is_current = TRUE \
          AND sj.judge_epoch = s.judge_epoch \
         WHERE s.user_id = {} AND s.problem_id = {} AND s.contest_id = {} \
         AND s.status = 'Judged' AND sj.verdict IS NOT NULL \
         ORDER BY s.created_at DESC LIMIT 1",
        p.bind(user_id),
        p.bind(problem_id),
        p.bind(contest_id)
    );
    let last = host
        .db
        .query_one_with_args::<LastSubmission>(&sql, &p.into_args())?;

    let contest_config: ContestConfig = contest::load_config(host, contest_id)?;

    let staff = req.is_staff();
    let tokened = match &last {
        Some(last) if !staff && phase != ContestStage::After && tokens_enabled(&contest_config) => {
            viewer_has_token_feedback_for_submission(host, req, contest_id, last.id)?
        }
        _ => false,
    };
    let level = contest_config
        .feedback_level
        .for_submission_scores(staff, phase, tokened);
    let shown = last
        .as_ref()
        .and_then(|last| last.result.open(&level, &ScoreDetail::Total));

    Ok(Answer(SubmissionStatusView {
        last_submission_verdict: shown.and_then(|result| result.verdict.clone()),
        last_submission_score: shown.and_then(|result| result.score),
    }))
}

pub fn handle_token_status(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<TokenStatus>, ApiError> {
    let user_id = req.require_user_id()?;
    let info = req.contest()?;
    let contest_id = info.id;

    let contest_config: ContestConfig = contest::load_config(host, contest_id)?;

    let token_state = load_token_state(host, contest_id, user_id)?;
    // Tokens regenerate on the contestant's own clock: a pause holds them
    // back, and a late start counts from the contestant's start. They are
    // offered only in the contestant's own window, as `handle_use_token`
    // spends them.
    let time = contest::participant_clock(host, contest_id, user_id)?;
    let usable_submissions =
        if info.phase == ContestPhase::Running && time.may_act() && tokens_enabled(&contest_config)
        {
            load_usable_submissions(host, contest_id, user_id, &token_state)?
        } else {
            Vec::new()
        };

    // Query elapsed minutes for regenerating mode
    let elapsed_min = (time.now_elapsed_ms().max(0) / 60_000) as u64;

    let avail = available_tokens(&contest_config.tokens, &token_state, elapsed_min);
    // Derive total from avail + used to guarantee available <= total
    let total = match contest_config.tokens.mode {
        TokenMode::None => 0,
        _ => avail + token_state.used(),
    };
    let next_regen_at = match next_regen_elapsed_min(&contest_config.tokens, elapsed_min) {
        Some(next_elapsed_min) => {
            let at_ms = time.wall_ms(next_elapsed_min as i64 * 60_000);
            let mut p = Params::new();
            let sql = format!(
                "SELECT TO_CHAR(TO_TIMESTAMP({}::float8 / 1000) AT TIME ZONE 'UTC', \
                 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') as next_regen_at",
                p.bind(at_ms),
            );
            host.db
                .query_one_with_args::<NextRegenAtRow>(&sql, &p.into_args())?
                .and_then(|r| r.next_regen_at)
        }
        None => None,
    };

    Ok(Answer(TokenStatus {
        mode: contest_config.tokens.mode,
        available: if tokens_enabled(&contest_config) {
            avail
        } else {
            0
        },
        used: token_state.used(),
        total,
        next_regen_at,
        tokened_submission_ids: token_state.tokened_submission_ids,
        usable_submissions,
    }))
}

/// A submission a token can be spent on now, with its problem.
#[derive(Deserialize, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct UsableSubmission {
    submission_id: i32,
    problem_id: i32,
}

/// The viewer's submissions in the contest a token can be spent on, newest
/// first: judged (the rule `handle_use_token` applies) and not yet tokened.
/// The panel offers a token from this list, never from the submission's
/// status, which feedback may withhold from its owner.
fn load_usable_submissions(
    host: &Host,
    contest_id: i32,
    user_id: i32,
    token_state: &TokenState,
) -> Result<Vec<UsableSubmission>, ApiError> {
    let mut p = Params::new();
    let sql = format!(
        "SELECT id AS submission_id, problem_id FROM submission \
         WHERE contest_id = {} AND user_id = {} AND status = {} \
         ORDER BY id DESC",
        p.bind(contest_id),
        p.bind(user_id),
        p.bind(SubmissionStatus::Judged.as_str()),
    );
    let rows = host
        .db
        .query_with_args::<UsableSubmission>(&sql, &p.into_args())?;
    Ok(rows
        .into_iter()
        .filter(|row| {
            !token_state
                .tokened_submission_ids
                .contains(&row.submission_id)
        })
        .collect())
}

/// A participant as the board lists them.
#[derive(Deserialize)]
pub(crate) struct Contestant {
    #[serde(flatten)]
    who: UserIdentity,
    /// While organizers have them disqualified
    /// (`contest_user.disqualified_at` set) the board shows them unranked.
    disqualified: bool,
    disqualified_reason: Option<String>,
}

/// The contest's participants in registration order, or only `only_user`
/// when it is one of them.
///
/// The same query is in `plugins/icpc/src/lib.rs` (`load_participants`) and
/// inline in `plugins/codelink-qualifier/src/api.rs` (`handle_standings`);
/// `docs/plans/dedup-backlog.md` says when to extract it.
pub(crate) fn load_participants(
    host: &Host,
    contest_id: i32,
    only_user: Option<i32>,
) -> Result<Vec<Contestant>, ApiError> {
    let mut p = Params::new();
    let user_filter = match only_user {
        Some(uid) => format!(" AND cu.user_id = {}", p.bind(uid)),
        None => String::new(),
    };
    let sql = format!(
        "SELECT cu.user_id, u.username, u.display_name, \
                cu.disqualified_at IS NOT NULL AS disqualified, cu.disqualified_reason \
         FROM contest_user cu \
         JOIN \"user\" u ON u.id = cu.user_id \
         WHERE cu.contest_id = {}{user_filter} \
         ORDER BY cu.registered_at ASC",
        p.bind(contest_id)
    );
    Ok(host.db.query_with_args(&sql, &p.into_args())?)
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProblemScore {
    pub(crate) problem_id: i32,
    pub(crate) score: f64,
    /// The maximum this cell's score was judged against.
    pub(crate) max_score: f64,
    /// Whether the participant has a judged submission to the problem: a
    /// cell of 0 they tried is rejected, one they did not is untried.
    pub(crate) tried: bool,
}

/// A row's score. Absent when the viewer's feedback level shows no
/// total, which withholds the row's place on the board as well.
struct RankScore {
    total_score: f64,
    total_time_seconds: i64,
    problems: Option<Vec<ProblemScore>>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct RankEntry {
    /// Null on a board restricted to the viewer's own row, which cannot
    /// place that row among the others, and on a board without scores.
    pub(crate) rank: Option<usize>,
    pub(crate) user_id: i32,
    pub(crate) username: String,
    pub(crate) display_name: String,
    /// Absent, with the time, when the viewer's feedback level shows no
    /// total, and for a contestant whose score cannot be decided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) total_score: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) total_time_seconds: Option<i64>,
    /// Absent when the viewer's feedback level shows no problem's score.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) problems: Option<Vec<ProblemScore>>,
    /// The contestant is disqualified: shown with their scores, last and
    /// unranked, so those below them move up.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
    pub(crate) disqualified: bool,
    /// Why, for viewers who may read every submission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub(crate) disqualified_reason: Option<String>,
}

/// The board a viewer reads, as `/scoreboard` and `/board` both serve it.
pub(crate) struct Scoreboard {
    pub(crate) phase: ContestStage,
    pub(crate) live: bool,
    pub(crate) config: ContestConfig,
    pub(crate) max_scores: HashMap<i32, f64>,
    pub(crate) problems: Vec<contest::ContestProblem>,
    /// Whether `entries` holds every participant, rather than only the
    /// viewer's own row (or nothing, for a viewer with none).
    pub(crate) full: bool,
    /// Whether the viewer's feedback level shows each problem's score.
    pub(crate) shows_problem_scores: bool,
    pub(crate) entries: Vec<RankEntry>,
}

fn compute_scoreboard(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Option<Scoreboard>, ApiError> {
    let info = req.contest()?;
    let contest_id = info.id;
    let phase = info.phase.stage();

    let contest_config: ContestConfig = contest::load_config(host, contest_id)?;

    let problems = contest::problems(host, contest_id)?;
    let problem_ids: Vec<i32> = problems.iter().map(|p| p.problem_id).collect();

    let mut max_scores: HashMap<i32, f64> = HashMap::new();
    for &pid in &problem_ids {
        let task_config = load_task_config(host, contest_id, pid)?;
        let (test_cases, subtasks) = load_effective_subtasks(host, pid, &task_config)?;
        max_scores.insert(pid, problem_max_score(&subtasks, &test_cases));
    }

    let entry = |participant: &Contestant, rank, score: Option<RankScore>| RankEntry {
        rank,
        user_id: participant.who.user_id,
        username: participant.who.username.clone(),
        display_name: participant.who.display_label().to_owned(),
        disqualified: participant.disqualified,
        disqualified_reason: participant
            .disqualified_reason
            .clone()
            .filter(|_| participant.disqualified && req.is_staff()),
        total_score: score.as_ref().map(|s| s.total_score),
        total_time_seconds: score.as_ref().map(|s| s.total_time_seconds),
        problems: score.and_then(|s| s.problems),
    };

    // Before the contest ends, full scoreboard visibility is controlled by
    // contest config; staff always retain full visibility for supervision.
    let view = BoardView::for_viewer(
        phase,
        req.is_staff(),
        contest_config.scoreboard_visibility,
        contest_config.feedback_level,
    );
    let full_scoreboard_visible = view.full;
    // A board restricted to the viewer's own row names its viewer, which a
    // shared read does not: a signed-in viewer is asked again with their own
    // request.
    if !full_scoreboard_visible && req.is_shared() && req.is_signed_in() {
        return Ok(None);
    }
    // A board restricted to the viewer's own row reads only that row: on a
    // contest-day board every signed-in viewer asks for theirs, and reading
    // every participant to keep one is the whole table per request.
    let participants = if full_scoreboard_visible {
        load_participants(host, contest_id, None)?
    } else if let Some(viewer) = req.user_id() {
        load_participants(host, contest_id, Some(viewer))?
    } else {
        Vec::new()
    };
    let mut visible_participants: Vec<&Contestant> = participants.iter().collect();
    let level = view.level;

    // Read only for a viewer they open for.
    let cells = if level.shows(&ScoreDetail::Total) {
        let visible_user_ids: Vec<i32> =
            visible_participants.iter().map(|p| p.who.user_id).collect();
        Some(load_scoreboard_cells(
            host,
            &contest_config,
            contest_id,
            &visible_user_ids,
            &problem_ids,
        )?)
    } else {
        None
    };
    let cells = cells
        .as_ref()
        .and_then(|cells| cells.open(&level, &ScoreDetail::Total));

    let entries: Vec<RankEntry> = if let Some(ScoreboardCells {
        cells: scoreboard_cells,
        undecided,
    }) = cells
    {
        let mut scored: Vec<(RankScore, &Contestant)> = visible_participants
            .iter()
            .filter(|participant| !undecided.contains(&participant.who.user_id))
            .map(|participant| {
                let mut total = 0.0;
                let mut problem_score_times = Vec::with_capacity(problem_ids.len());
                let mut prob_scores = Vec::with_capacity(problem_ids.len());
                for &pid in &problem_ids {
                    let stored = scoreboard_cells
                        .get(&(participant.who.user_id, pid))
                        .copied();
                    let tried = stored.is_some();
                    let cell = stored.unwrap_or_default();
                    total += cell.score;
                    problem_score_times.push(cell.score_time_seconds);
                    prob_scores.push(ProblemScore {
                        problem_id: pid,
                        tried,
                        score: round_score(cell.score),
                        max_score: round_score(
                            cell.judged_max_score
                                .unwrap_or_else(|| max_scores.get(&pid).copied().unwrap_or(0.0)),
                        ),
                    });
                }
                let score = RankScore {
                    total_score: round_score(total),
                    total_time_seconds: combined_score_time_seconds(
                        contest_config.scoreboard_tiebreaker,
                        &problem_score_times,
                    ),
                    problems: level.shows(&ScoreDetail::Parts).then_some(prob_scores),
                };
                (score, *participant)
            })
            .collect();

        // Ranked rows, then disqualified ones; within each, total desc, the
        // configured score-time tiebreaker, then username asc.
        scored.sort_by(|(a, a_user), (b, b_user)| {
            let by_score = compare_scoreboard_entries(
                a.total_score,
                a.total_time_seconds,
                &a_user.who.username,
                b.total_score,
                b.total_time_seconds,
                &b_user.who.username,
                contest_config.scoreboard_tiebreaker,
            );
            a_user.disqualified.cmp(&b_user.disqualified).then(by_score)
        });

        let ranks: Vec<Option<usize>> = if full_scoreboard_visible {
            let keys: Vec<(f64, i64)> = scored
                .iter()
                .take_while(|(_, participant)| !participant.disqualified)
                .map(|(score, _)| (score.total_score, score.total_time_seconds))
                .collect();
            competition_ranks(&keys, contest_config.scoreboard_tiebreaker)
                .into_iter()
                .map(Some)
                .chain(std::iter::repeat(None))
                .take(scored.len())
                .collect()
        } else {
            vec![None; scored.len()]
        };
        // A contestant whose cells cannot be decided is listed after the
        // ranked rows, unranked and without a score.
        let undecided_rows = visible_participants
            .iter()
            .filter(|participant| undecided.contains(&participant.who.user_id))
            .map(|participant| entry(participant, None, None));
        scored
            .into_iter()
            .zip(ranks)
            .map(|((score, participant), rank)| entry(participant, rank, Some(score)))
            .chain(undecided_rows)
            .collect()
    } else {
        // No scores to rank by: list the rows by name, so their order says
        // nothing about their scores either.
        visible_participants.sort_by(|a, b| {
            (a.disqualified, &a.who.username).cmp(&(b.disqualified, &b.who.username))
        });
        visible_participants
            .into_iter()
            .map(|participant| entry(participant, None, None))
            .collect()
    };

    Ok(Some(Scoreboard {
        phase,
        live: contest::results_may_change(host, contest_id, info.phase)?,
        config: contest_config,
        max_scores,
        problems,
        full: full_scoreboard_visible,
        shows_problem_scores: view.shows_problem_scores(),
        entries,
    }))
}

pub fn handle_scoreboard(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<SharedAnswer<ScoreboardView>, ApiError> {
    let Some(board) = compute_scoreboard(host, req)? else {
        return Ok(SharedAnswer::PerViewer);
    };
    Ok(SharedAnswer::Everyone(ScoreboardView {
        phase: board.phase,
        live: board.live,
        scoring_mode: board.config.scoring_mode,
        feedback_level: board.config.feedback_level,
        scoreboard_visibility: board.config.scoreboard_visibility,
        scoreboard_tiebreaker: board.config.scoreboard_tiebreaker,
        max_scores: board.max_scores,
        problems: board
            .problems
            .into_iter()
            .map(|p| BoardColumn {
                problem_id: p.problem_id,
                label: p.label,
            })
            .collect(),
        full_board: board.full,
        rankings: board.entries,
    }))
}

/// A team's roster details a board row carries: who it stands for and where
/// it comes from.
#[derive(Default, Deserialize)]
struct TeamProfile {
    user_id: i32,
    members: Vec<String>,
    organization: Option<String>,
    short_name: Option<String>,
    logo_hash: Option<String>,
    photo_hash: Option<String>,
}

/// Every participant's [`TeamProfile`], by user id.
fn load_team_profiles(host: &Host, contest_id: i32) -> Result<HashMap<i32, TeamProfile>, ApiError> {
    let mut p = Params::new();
    let sql = format!(
        "SELECT user_id, members, organization, short_name, logo_hash, photo_hash \
         FROM contest_user WHERE contest_id = {}",
        p.bind(contest_id)
    );
    let rows: Vec<TeamProfile> = host.db.query_with_args(&sql, &p.into_args())?;
    Ok(rows.into_iter().map(|row| (row.user_id, row)).collect())
}

/// The board in the contest-neutral shape broadcast overlays read
/// (`broccoli_server_sdk::board_feed`): the rows, ranks and scores
/// `/scoreboard` gives the same viewer, so the two never disagree. An IOI
/// board holds nothing back for a later reveal; a board this viewer may not
/// read whole is `full: false` with no rows, and a feedback level that shows
/// no problem's score says so (`problem_results_hidden`), its cells saying
/// nothing.
pub fn handle_board(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<SharedAnswer<BoardFeed>, ApiError> {
    let Some(board) = compute_scoreboard(host, req)? else {
        return Ok(SharedAnswer::PerViewer);
    };
    let columns = board.problems.len();
    // Titled for a reader who may read the problem list
    // (`board_feed::names_problems`).
    let named = broccoli_server_sdk::board_feed::names_problems(req.contest()?, req.is_staff());
    let rows = if board.full {
        let mut teams = load_team_profiles(host, req.contest()?.id)?;
        board
            .entries
            .into_iter()
            .map(|entry| {
                let cells = match &entry.problems {
                    Some(problems) => problems
                        .iter()
                        .map(|p| board_cell(p.tried, p.score, p.max_score))
                        .collect(),
                    None => vec![BoardCell::untried(); columns],
                };
                let team = teams.remove(&entry.user_id).unwrap_or_default();
                BoardRow {
                    rank: entry.rank.map(|rank| rank as u32),
                    user_id: entry.user_id,
                    username: entry.username,
                    display_name: entry.display_name,
                    members: team.members,
                    organization: team.organization,
                    short_name: team.short_name,
                    logo_hash: team.logo_hash,
                    photo_hash: team.photo_hash,
                    solved: None,
                    penalty_minutes: None,
                    score: entry.total_score,
                    disqualified: entry.disqualified,
                    cells,
                }
            })
            .collect()
    } else {
        Vec::new()
    };
    let feed = BoardFeed {
        held_back: false,
        holds_from_seconds: None,
        full: board.full,
        problem_results_hidden: !board.shows_problem_scores,
        problems: board
            .problems
            .iter()
            .map(|p| BoardProblem {
                id: p.problem_id,
                label: p.label.clone(),
                name: named.then(|| p.title.clone()),
                // A problem with no scored tests has no ceiling to draw.
                max_score: board
                    .max_scores
                    .get(&p.problem_id)
                    .copied()
                    .filter(|max| *max > 0.0),
            })
            .collect(),
        rows,
        penalty: None,
    };
    Ok(SharedAnswer::Everyone(feed))
}

/// Result of `subtask_scores_access_decision`: either the request must be
/// rejected before any subtask data is computed, or it may proceed at the
/// level that opens the submission's scores for this viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SubtaskScoresAccess {
    Denied {
        status: u16,
        code: Refusal,
        message: &'static str,
    },
    Allowed {
        level: ShownLevel,
    },
}

/// Pure access-control core of `handle_submission_subtask_scores`.
///
/// Per `feedback.rs`'s `mask_for_level` doc comment, the
/// level this returns is the ONLY place
/// `FeedbackLevel::SubtaskScores` is told apart from `FeedbackLevel::TotalOnly`
/// -- the generic submission-DTO mask (`mask_for_level`) treats the two as
/// byte-identical by design, deferring the distinction entirely to this
/// function. A repo-wide grep confirms there is no second enforcement point.
///
/// No host calls or I/O: `tokened_feedback` is the caller's precomputed
/// answer to "does a spent token unlock full feedback for this submission
/// right now", so the wasm shell can skip that storage read entirely when it
/// cannot affect the outcome (the short-circuit of
/// `can_view_all_submissions || phase == ContestStage::After || (... token check)`).
pub(crate) fn subtask_scores_access_decision(
    phase: ContestStage,
    viewer_id: Option<i32>,
    submission_owner_id: i32,
    can_view_all_submissions: bool,
    tokened_feedback: bool,
    config: &ContestConfig,
    peer_may_view: bool,
) -> SubtaskScoresAccess {
    // Another person's submission shows only to staff, or, at the level its
    // result shows to a peer (`peer_level`), to a viewer the host would show
    // the submission itself (`peer_may_view`: a participant of a contest
    // whose submissions are visible). Scores never reach further than the
    // submission does.
    let owner = viewer_id == Some(submission_owner_id);
    if !owner && !can_view_all_submissions {
        let level = peer_level(config, phase);
        if peer_may_view && level.shows(&ScoreDetail::Total) {
            return SubtaskScoresAccess::Allowed { level };
        }
        return match viewer_id {
            Some(_) => SubtaskScoresAccess::Denied {
                status: 403,
                code: Refusal::NotYourSubmission,
                message: "Cannot view another user's subtask scores",
            },
            None => SubtaskScoresAccess::Denied {
                status: 403,
                code: Refusal::SignInToSeeScores,
                message: "Sign in to see subtask scores",
            },
        };
    }

    SubtaskScoresAccess::Allowed {
        level: config.feedback_level.for_submission_scores(
            can_view_all_submissions,
            phase,
            tokened_feedback,
        ),
    }
}

pub fn handle_submission_subtask_scores(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<SubtaskScores>, ApiError> {
    let info = req.contest()?;
    let contest_id = info.id;
    let phase = info.phase.stage();
    let submission_id: i32 = req.param("submission_id")?;

    let contest_config: ContestConfig = contest::load_config(host, contest_id)?;

    #[derive(Deserialize)]
    struct SubInfo {
        user_id: i32,
        submissions_visible: bool,
    }
    let mut p = Params::new();
    let sql = format!(
        "SELECT s.user_id, c.submissions_visible FROM submission s \
         JOIN contest c ON c.id = s.contest_id WHERE s.id = {} AND s.contest_id = {}",
        p.bind(submission_id),
        p.bind(contest_id)
    );
    let sub_info = host
        .db
        .query_one_with_args::<SubInfo>(&sql, &p.into_args())?
        .ok_or_else(|| {
            PluginHttpResponse::refuse(404, Refusal::SubmissionNotFound, "Submission not found")
        })?;

    let can_view_all_submissions = req.is_staff();

    // Only spend the storage read on a token lookup when it could actually
    // change the outcome for `subtask_scores_access_decision` below.
    let tokened_feedback = if !can_view_all_submissions && phase != ContestStage::After {
        tokens_enabled(&contest_config)
            && viewer_has_token_feedback_for_submission(host, req, contest_id, submission_id)?
    } else {
        false
    };

    let access = subtask_scores_access_decision(
        phase,
        req.user_id(),
        sub_info.user_id,
        can_view_all_submissions,
        tokened_feedback,
        &contest_config,
        info.participant && sub_info.submissions_visible,
    );

    let level = match access {
        SubtaskScoresAccess::Denied {
            status,
            code,
            message,
        } => {
            return Err(PluginHttpResponse::refuse(status, code, message).into());
        }
        SubtaskScoresAccess::Allowed { level } => level,
    };

    // What the judgement was scored with, even when the problem's subtasks
    // changed since: its subtasks and the maximum they add up to, which every
    // view shows the judged total against.
    let judged = load_current_judged_subtasks(host, contest_id, submission_id)?;
    let max_score = judged
        .open(&level, &ScoreDetail::Total)
        .and_then(Option::as_ref)
        .map(|subtasks| round_score(subtasks.iter().map(|s| s.max_score).sum()));
    let subtasks = judged
        .open(&level, &ScoreDetail::Parts)
        .and_then(Option::as_ref);

    Ok(Answer(SubtaskScores {
        subtasks: subtasks.cloned(),
        max_score,
    }))
}

#[cfg(test)]
mod subtask_scores_access_tests {
    use super::*;
    use crate::config::ScoreDetail;
    use broccoli_server_sdk::sealed::ResultsGate;

    /// Whether the viewer reads the total, and the subtask scores below it;
    /// `None` when they are refused.
    fn reads(access: &SubtaskScoresAccess) -> Option<(bool, bool)> {
        match access {
            SubtaskScoresAccess::Allowed { level } => Some((
                level.shows(&ScoreDetail::Total),
                level.shows(&ScoreDetail::Parts),
            )),
            SubtaskScoresAccess::Denied { .. } => None,
        }
    }

    /// The default contest at feedback `level`: its board is the staff's
    /// alone while it runs.
    fn at(level: FeedbackLevel) -> ContestConfig {
        ContestConfig {
            feedback_level: level,
            ..ContestConfig::schema_defaults()
        }
    }

    /// While the contest runs, a peer the host shows the submission reads its
    /// subtask scores exactly where the submission itself shows its result:
    /// on a contest whose open board shows every problem's score.
    #[test]
    fn a_peer_reads_subtask_scores_while_the_board_shows_problem_scores() {
        for (level, visibility, reaches) in [
            (
                FeedbackLevel::Full,
                ScoreboardVisibility::AllContestViewers,
                true,
            ),
            (
                FeedbackLevel::SubtaskScores,
                ScoreboardVisibility::AllContestViewers,
                true,
            ),
            (
                FeedbackLevel::TotalOnly,
                ScoreboardVisibility::AllContestViewers,
                false,
            ),
            (
                FeedbackLevel::None,
                ScoreboardVisibility::AllContestViewers,
                false,
            ),
            (FeedbackLevel::Full, ScoreboardVisibility::AdminsOnly, false),
        ] {
            let config = ContestConfig {
                scoreboard_visibility: visibility,
                ..at(level)
            };
            let decide = |peer_may_view| {
                subtask_scores_access_decision(
                    ContestStage::During,
                    Some(99),
                    2,
                    false,
                    false,
                    &config,
                    peer_may_view,
                )
            };
            assert_eq!(
                reads(&decide(true)),
                reaches.then_some((true, true)),
                "{level:?} {visibility:?}"
            );
            assert_eq!(reads(&decide(false)), None, "{level:?} {visibility:?}");
        }
    }

    // The owner, mid-contest, with no token spent: the ONLY inputs varying
    // across these two calls are the feedback levels being distinguished.
    #[test]
    fn subtask_scores_are_visible_at_subtask_scores_level_but_not_total_only() {
        let subtask_scores = subtask_scores_access_decision(
            ContestStage::During,
            Some(2),
            2,
            false,
            false,
            &at(FeedbackLevel::SubtaskScores),
            false,
        );
        assert_eq!(
            reads(&subtask_scores),
            Some((true, true)),
            "SubtaskScores level must expose the per-subtask breakdown"
        );

        let total_only = subtask_scores_access_decision(
            ContestStage::During,
            Some(2),
            2,
            false,
            false,
            &at(FeedbackLevel::TotalOnly),
            false,
        );
        assert_eq!(
            reads(&total_only),
            Some((true, false)),
            "TotalOnly level must NOT expose the per-subtask breakdown"
        );
    }

    #[test]
    fn full_feedback_level_always_shows_subtask_scores() {
        let decision = subtask_scores_access_decision(
            ContestStage::During,
            Some(2),
            2,
            false,
            false,
            &at(FeedbackLevel::Full),
            false,
        );
        assert_eq!(reads(&decision), Some((true, true)));
    }

    #[test]
    fn none_feedback_level_never_shows_subtask_scores_for_the_plain_owner() {
        let decision = subtask_scores_access_decision(
            ContestStage::During,
            Some(2),
            2,
            false,
            false,
            &at(FeedbackLevel::None),
            false,
        );
        assert_eq!(reads(&decision), Some((false, false)));
    }

    #[test]
    fn can_view_all_submissions_bypasses_the_feedback_level_entirely() {
        // An organiser/view-all viewer sees subtask scores regardless of
        // configured level, even TotalOnly, and even for someone else's
        // submission.
        let decision = subtask_scores_access_decision(
            ContestStage::During,
            Some(99),
            2,
            true,
            false,
            &at(FeedbackLevel::TotalOnly),
            false,
        );
        assert_eq!(reads(&decision), Some((true, true)));
    }

    #[test]
    fn a_spent_token_bypasses_the_feedback_level_for_the_owner() {
        let decision = subtask_scores_access_decision(
            ContestStage::During,
            Some(2),
            2,
            false,
            true, // tokened_feedback
            &at(FeedbackLevel::TotalOnly),
            false,
        );
        assert_eq!(reads(&decision), Some((true, true)));
    }

    #[test]
    fn phase_after_shows_subtask_scores_to_a_peer_who_may_see_the_submission() {
        // Once the contest is over, feedback opens up for every viewer the
        // host shows the submission to, whatever the level.
        let decision = subtask_scores_access_decision(
            ContestStage::After,
            Some(99),
            2,
            false,
            false,
            &at(FeedbackLevel::TotalOnly),
            true,
        );
        assert_eq!(reads(&decision), Some((true, true)));
    }

    #[test]
    fn phase_after_denies_a_peer_the_host_hides_the_submission_from() {
        // A contest that keeps submissions private, or a viewer who did not
        // take part: the scores stay as hidden as the submission.
        for viewer in [Some(99), None] {
            let decision = subtask_scores_access_decision(
                ContestStage::After,
                viewer,
                2,
                false,
                false,
                &at(FeedbackLevel::Full),
                false,
            );
            assert!(
                matches!(decision, SubtaskScoresAccess::Denied { status: 403, .. }),
                "{viewer:?}: {decision:?}"
            );
        }
    }

    #[test]
    fn phase_after_shows_the_owner_their_own_scores() {
        let decision = subtask_scores_access_decision(
            ContestStage::After,
            Some(2),
            2,
            false,
            false,
            &at(FeedbackLevel::None),
            false,
        );
        assert_eq!(reads(&decision), Some((true, true)));
    }

    #[test]
    fn a_peer_is_denied_before_the_contest_ends() {
        let decision = subtask_scores_access_decision(
            ContestStage::During,
            Some(99),
            2,
            false,
            false,
            &at(FeedbackLevel::Full),
            false,
        );
        assert_eq!(
            decision,
            SubtaskScoresAccess::Denied {
                status: 403,
                code: Refusal::NotYourSubmission,
                message: "Cannot view another user's subtask scores",
            }
        );
    }

    #[test]
    fn an_unauthenticated_viewer_is_denied_before_the_contest_ends() {
        let decision = subtask_scores_access_decision(
            ContestStage::During,
            None,
            2,
            false,
            false,
            &at(FeedbackLevel::Full),
            false,
        );
        assert_eq!(
            decision,
            SubtaskScoresAccess::Denied {
                status: 403,
                code: Refusal::SignInToSeeScores,
                message: "Sign in to see subtask scores",
            }
        );
    }
}

#[cfg(test)]
mod task_config_tests {
    use super::*;

    /// The task config a contestant reads at `phase` of a contest that
    /// shows only totals while it runs.
    fn read_at(phase: &str) -> serde_json::Value {
        let host = Host::mock();
        host.config.seed(
            "contest",
            "10",
            "contest",
            serde_json::json!({ "feedback_level": "total_only" }),
        );
        host.submission.add_test_case(7, 100.0);
        let req: PluginHttpRequest = serde_json::from_value(serde_json::json!({
            "method": "GET",
            "auth": { "user_id": 2, "username": "alice", "permissions": [] },
            "contest": {
                "id": 10, "contest_type": "ioi", "is_public": true,
                "phase": phase, "participant": true,
            },
            "problem_id": 3,
        }))
        .expect("a request");
        let answer = handle_task_config(&host, &req).unwrap_or_else(|_| panic!("the config"));
        serde_json::to_value(answer.0).expect("the answer")
    }

    /// The result page shows what this route says the viewer reads, so the
    /// end of the contest opens the level and the subtasks with it.
    #[test]
    fn the_shown_level_opens_once_the_contest_has_ended() {
        let running = read_at("running");
        assert_eq!(running["feedback_level"], "total_only");
        assert!(running.get("subtasks").is_none(), "{running}");
        assert!(running.get("label_map").is_none(), "{running}");

        let ended = read_at("ended");
        assert_eq!(ended["feedback_level"], "full");
        assert_eq!(ended["subtasks"][0]["test_cases"][0], "7", "{ended}");
        assert_eq!(ended["label_map"]["7"], 7, "{ended}");
    }
}

#[cfg(test)]
mod contract_tests {
    use super::*;

    #[test]
    fn the_frontend_contract_is_current() {
        broccoli_server_sdk::testing::Contract::new()
            .route("api_use_token", handle_use_token)
            .route("api_scoreboard", handle_scoreboard)
            .not_for_the_frontend("api_board")
            .not_for_the_frontend("api_runs")
            .route("api_contest_info", handle_contest_info)
            .route("api_task_config", handle_task_config)
            .route("api_submission_status", handle_submission_status)
            .route("api_token_status", handle_token_status)
            .route(
                "api_submission_subtask_scores",
                handle_submission_subtask_scores,
            )
            .check();
    }
}
