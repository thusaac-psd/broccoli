#[cfg(target_arch = "wasm32")]
use std::collections::HashMap;

#[cfg(target_arch = "wasm32")]
use broccoli_server_sdk::prelude::*;
#[cfg(target_arch = "wasm32")]
use serde::{Deserialize, Serialize};

#[cfg(target_arch = "wasm32")]
use crate::config::{ContestConfig, round_score};
// Used by both the wasm32 handlers below and subtask_scores_access_decision,
// which is deliberately reachable under `#[cfg(test)]` too (see its doc
// comment) so `cargo test` can exercise the feedback-level access matrix.
#[cfg(any(target_arch = "wasm32", test))]
use crate::config::FeedbackLevel;
#[cfg(target_arch = "wasm32")]
use crate::feedback::viewer_has_token_feedback_for_submission;
#[cfg(any(target_arch = "wasm32", test))]
use crate::refusal::Refusal;
#[cfg(target_arch = "wasm32")]
use crate::score::load_current_judged_subtasks;
#[cfg(target_arch = "wasm32")]
use crate::scoreboard::{
    BoardView, combined_score_time_seconds, compare_scoreboard_entries, competition_ranks,
};
#[cfg(target_arch = "wasm32")]
use crate::scoreboard::{ScoreboardCells, load_scoreboard_cells};
#[cfg(target_arch = "wasm32")]
use crate::subtasks::{member_ids_and_weights, problem_max_score, shown_members};
#[cfg(target_arch = "wasm32")]
use crate::tokens::{TokenState, available_tokens, next_regen_elapsed_min};
#[cfg(target_arch = "wasm32")]
use crate::{load_effective_subtasks, load_task_config, load_token_state};

// Only ever queried by the wasm32-gated token handlers below; gated the same
// way so a native (test/clippy) build -- which never calls those handlers --
// doesn't see these as dead code.
#[cfg(target_arch = "wasm32")]
#[derive(Deserialize)]
struct NextRegenAtRow {
    next_regen_at: Option<String>,
}

#[cfg(target_arch = "wasm32")]
fn tokens_enabled(config: &ContestConfig) -> bool {
    config.tokens.mode != crate::config::TokenMode::None
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn handle_use_token(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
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
        return Ok(PluginHttpResponse::refuse(
            403,
            Refusal::NotYourSubmission,
            "Submission does not belong to you",
        ));
    }
    if sub_info.contest_id != Some(contest_id) {
        return Ok(PluginHttpResponse::refuse(
            400,
            Refusal::SubmissionNotInContest,
            "Submission does not belong to this contest",
        ));
    }
    // A token reveals a judged result; spent on anything else it would buy
    // nothing.
    if sub_info.status != SubmissionStatus::Judged {
        return Ok(PluginHttpResponse::refuse(
            409,
            Refusal::SubmissionNotJudged,
            "Tokens can only be used on a judged submission",
        ));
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
        return Ok(PluginHttpResponse::refuse(
            403,
            Refusal::ContestNotRunning,
            "Tokens can only be used during your contest time",
        ));
    }

    let contest_config: ContestConfig = contest::load_config(host, contest_id)?;

    if !tokens_enabled(&contest_config) {
        return Ok(PluginHttpResponse::refuse(
            400,
            Refusal::TokensDisabled,
            "Tokens are disabled for this contest",
        ));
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
            return Ok(PluginHttpResponse::refuse(
                400,
                Refusal::NoTokensAvailable,
                "No tokens available",
            ));
        }
        Err(SdkError::Other(ref msg)) if msg == "ALREADY_TOKENED" => {
            return Ok(PluginHttpResponse::refuse(
                400,
                Refusal::AlreadyTokened,
                "Submission already has a token",
            ));
        }
        Err(e) => return Err(e.into()),
    };

    let remaining = available_tokens(&contest_config.tokens, &token_state, elapsed_min);

    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::json!({
            "remaining_tokens": remaining,
        })),
        per_viewer: false,
    })
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn handle_contest_info(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = req.contest()?.id;
    let contest_config: ContestConfig = contest::load_config(host, contest_id)?;

    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::json!({
            "scoring_mode": contest_config.scoring_mode,
            "feedback_level": contest_config.feedback_level,
            "scoreboard_visibility": contest_config.scoreboard_visibility,
            "scoreboard_tiebreaker": contest_config.scoreboard_tiebreaker,
            "token_mode": contest_config.tokens.mode,
        })),
        per_viewer: false,
    })
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn handle_task_config(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = req.contest()?.id;
    let problem_id = req.problem_id()?;

    let contest_config: ContestConfig = contest::load_config(host, contest_id)?;
    let task_config = load_task_config(host, contest_id, problem_id)?;
    let (test_cases_list, effective_subtasks) =
        load_effective_subtasks(host, problem_id, &task_config)?;

    let staff = req.is_staff();
    let expose_full_task_feedback = staff
        || (tokens_enabled(&contest_config) && req.user_id().is_some())
        || contest_config.feedback_level == FeedbackLevel::Full;

    let subtasks = match (contest_config.feedback_level, expose_full_task_feedback) {
        (_, true) => Some(
            effective_subtasks
                .iter()
                .map(|s| {
                    serde_json::json!({
                        "name": s.name,
                        "scoring_method": s.scoring_method,
                        "max_score": s.max_score,
                        "test_cases": shown_members(s, &test_cases_list, staff),
                        "depends_on": s.depends_on,
                    })
                })
                .collect::<Vec<_>>(),
        ),
        (FeedbackLevel::SubtaskScores, false) => Some(
            effective_subtasks
                .iter()
                .map(|s| {
                    serde_json::json!({
                        "name": s.name,
                        "scoring_method": s.scoring_method,
                        "max_score": s.max_score,
                        "depends_on": s.depends_on,
                    })
                })
                .collect::<Vec<_>>(),
        ),
        (FeedbackLevel::None | FeedbackLevel::TotalOnly, false) => None,
        (FeedbackLevel::Full, false) => unreachable!(),
    };

    let (label_map, test_case_max_scores) = if expose_full_task_feedback {
        let (ids, weights) = member_ids_and_weights(&effective_subtasks, &test_cases_list);
        (Some(ids), Some(weights))
    } else {
        (None, None)
    };

    // The problem's maximum is public at every level, as on the scoreboard.
    let mut body = serde_json::json!({
        "scoring_mode": contest_config.scoring_mode,
        "feedback_level": contest_config.feedback_level,
        "max_score": problem_max_score(&effective_subtasks, &test_cases_list),
    });

    if let Some(subtasks) = subtasks {
        body["subtasks"] = serde_json::json!(subtasks);
    }
    if let Some(label_map) = label_map {
        body["label_map"] = serde_json::json!(label_map);
    }
    if let Some(test_case_max_scores) = test_case_max_scores {
        body["test_case_max_scores"] = serde_json::json!(test_case_max_scores);
    }

    Ok(PluginHttpResponse {
        status: 200,
        body: Some(body),
        per_viewer: false,
    })
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn handle_submission_status(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let user_id = req.require_user_id()?;
    let info = req.contest()?;
    let contest_id = info.id;
    let phase = info.phase.stage();
    let problem_id = req.problem_id()?;

    #[derive(Deserialize)]
    struct LastVerdict {
        id: i32,
        verdict: Option<String>,
        score: Option<f64>,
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
    let (last_submission_id, last_verdict, last_score) = host
        .db
        .query_one_with_args::<LastVerdict>(&sql, &p.into_args())?
        .map(|r| (Some(r.id), r.verdict, r.score))
        .unwrap_or((None, None, None));

    let contest_config: ContestConfig = contest::load_config(host, contest_id)?;

    let staff = req.is_staff();
    let tokened = match last_submission_id {
        Some(sid) if !staff && phase != "after" && tokens_enabled(&contest_config) => {
            viewer_has_token_feedback_for_submission(host, req, contest_id, sid)?
        }
        _ => false,
    };
    let (visible_verdict, visible_score) = if contest_config
        .feedback_level
        .for_submission_scores(staff, phase, tokened)
        .shows_total()
    {
        (last_verdict, last_score)
    } else {
        (None, None)
    };

    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::json!({
            "last_submission_verdict": visible_verdict,
            "last_submission_score": visible_score,
        })),
        per_viewer: false,
    })
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn handle_token_status(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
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
        crate::config::TokenMode::None => 0,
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

    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::json!({
            "mode": contest_config.tokens.mode,
            "available": if contest_config.tokens.mode == crate::config::TokenMode::None { 0 } else { avail },
            "used": token_state.used(),
            "total": total,
            "next_regen_at": next_regen_at,
            "tokened_submission_ids": token_state.tokened_submission_ids,
            "usable_submissions": usable_submissions,
        })),
        per_viewer: false,
    })
}

/// A submission a token can be spent on now, with its problem.
#[cfg(target_arch = "wasm32")]
#[derive(Deserialize, Serialize)]
struct UsableSubmission {
    submission_id: i32,
    problem_id: i32,
}

/// The viewer's submissions in the contest a token can be spent on, newest
/// first: judged (the rule `handle_use_token` applies) and not yet tokened.
/// The panel offers a token from this list, never from the submission's
/// status, which feedback may withhold from its owner.
#[cfg(target_arch = "wasm32")]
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

/// The contest's participants in registration order, or only `only_user`
/// when it is one of them.
///
/// The same query is in `plugins/icpc/src/lib.rs` (`load_participants`) and
/// inline in `plugins/codelink-qualifier/src/api.rs` (`handle_standings`);
/// `docs/plans/dedup-backlog.md` says when to extract it.
#[cfg(target_arch = "wasm32")]
pub(crate) fn load_participants(
    host: &Host,
    contest_id: i32,
    only_user: Option<i32>,
) -> Result<Vec<UserIdentity>, ApiError> {
    let mut p = Params::new();
    let user_filter = match only_user {
        Some(uid) => format!(" AND cu.user_id = {}", p.bind(uid)),
        None => String::new(),
    };
    let sql = format!(
        "SELECT cu.user_id, u.username, u.display_name \
         FROM contest_user cu \
         JOIN \"user\" u ON u.id = cu.user_id \
         WHERE cu.contest_id = {}{user_filter} \
         ORDER BY cu.registered_at ASC",
        p.bind(contest_id)
    );
    Ok(host.db.query_with_args(&sql, &p.into_args())?)
}

#[cfg(target_arch = "wasm32")]
#[derive(Serialize)]
pub(crate) struct ProblemScore {
    pub(crate) problem_id: i32,
    pub(crate) score: f64,
    /// The maximum this cell's score was judged against.
    pub(crate) max_score: f64,
    /// Whether the participant has a judged submission to the problem: a
    /// cell of 0 they tried is rejected, one they did not is untried.
    #[serde(skip)]
    pub(crate) tried: bool,
}

/// A row's score. Absent when the viewer's feedback level shows no
/// total, which withholds the row's place on the board as well.
#[cfg(target_arch = "wasm32")]
#[derive(Serialize)]
pub(crate) struct RankScore {
    pub(crate) total_score: f64,
    pub(crate) total_time_seconds: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) problems: Option<Vec<ProblemScore>>,
}

#[cfg(target_arch = "wasm32")]
#[derive(Serialize)]
pub(crate) struct RankEntry {
    /// `None` on a board restricted to the viewer's own row, which cannot
    /// place that row among the others, and on a board without scores.
    pub(crate) rank: Option<usize>,
    pub(crate) user_id: i32,
    pub(crate) username: String,
    pub(crate) display_name: String,
    #[serde(flatten)]
    pub(crate) score: Option<RankScore>,
}

/// The board a viewer reads, as `/scoreboard` and `/board` both serve it.
#[cfg(target_arch = "wasm32")]
pub(crate) struct Scoreboard {
    pub(crate) phase: &'static str,
    pub(crate) live: bool,
    pub(crate) config: ContestConfig,
    pub(crate) max_scores: HashMap<i32, f64>,
    pub(crate) problems: Vec<contest::ContestProblem>,
    /// Whether `entries` holds every participant, rather than only the
    /// viewer's own row (or nothing, for a viewer with none).
    pub(crate) full: bool,
    pub(crate) entries: Vec<RankEntry>,
}

#[cfg(target_arch = "wasm32")]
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

    let entry = |participant: &UserIdentity, rank, score| RankEntry {
        rank,
        user_id: participant.user_id,
        username: participant.username.clone(),
        display_name: participant.display_label().to_owned(),
        score,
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
    let mut visible_participants: Vec<&UserIdentity> = participants.iter().collect();
    let level = view.level;

    let entries: Vec<RankEntry> = if level.shows_total() {
        let visible_user_ids: Vec<i32> = visible_participants.iter().map(|p| p.user_id).collect();
        let ScoreboardCells {
            cells: scoreboard_cells,
            undecided,
        } = load_scoreboard_cells(
            host,
            &contest_config,
            contest_id,
            &visible_user_ids,
            &problem_ids,
        )?;

        let mut scored: Vec<(RankScore, &UserIdentity)> = visible_participants
            .iter()
            .filter(|participant| !undecided.contains(&participant.user_id))
            .map(|participant| {
                let mut total = 0.0;
                let mut problem_score_times = Vec::with_capacity(problem_ids.len());
                let mut prob_scores = Vec::with_capacity(problem_ids.len());
                for &pid in &problem_ids {
                    let stored = scoreboard_cells.get(&(participant.user_id, pid)).copied();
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
                    problems: level.shows_subtask_scores().then_some(prob_scores),
                };
                (score, *participant)
            })
            .collect();

        // Sort: total desc, optional configured score-time tiebreaker, then username asc.
        scored.sort_by(|(a, a_user), (b, b_user)| {
            compare_scoreboard_entries(
                a.total_score,
                a.total_time_seconds,
                &a_user.username,
                b.total_score,
                b.total_time_seconds,
                &b_user.username,
                contest_config.scoreboard_tiebreaker,
            )
        });

        let ranks: Vec<Option<usize>> = if full_scoreboard_visible {
            let keys: Vec<(f64, i64)> = scored
                .iter()
                .map(|(score, _)| (score.total_score, score.total_time_seconds))
                .collect();
            competition_ranks(&keys, contest_config.scoreboard_tiebreaker)
                .into_iter()
                .map(Some)
                .collect()
        } else {
            vec![None; scored.len()]
        };
        // A contestant whose cells cannot be decided is listed after the
        // ranked rows, unranked and without a score.
        let undecided_rows = visible_participants
            .iter()
            .filter(|participant| undecided.contains(&participant.user_id))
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
        visible_participants.sort_by(|a, b| a.username.cmp(&b.username));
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
        entries,
    }))
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn handle_scoreboard(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let Some(board) = compute_scoreboard(host, req)? else {
        return Ok(PluginHttpResponse::per_viewer());
    };
    let Scoreboard {
        phase,
        live,
        config: contest_config,
        max_scores,
        problems,
        full: full_scoreboard_visible,
        entries,
    } = board;
    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::json!({
            "phase": phase,
            // Whether the board may still change: the contest runs or a
            // submission is still being judged. The board polls while it does.
            "live": live,
            "scoring_mode": contest_config.scoring_mode,
            "feedback_level": contest_config.feedback_level,
            "scoreboard_visibility": contest_config.scoreboard_visibility,
            "scoreboard_tiebreaker": contest_config.scoreboard_tiebreaker,
            "max_scores": max_scores,
            // The contest's problems in its order, with its labels: the
            // board's columns.
            "problems": problems
                .iter()
                .map(|p| serde_json::json!({ "problem_id": p.problem_id, "label": p.label }))
                .collect::<Vec<_>>(),
            // Whether `rankings` holds every participant, rather than only
            // the viewer's own row (or nothing, for a viewer with none).
            "full_board": full_scoreboard_visible,
            "rankings": entries,
        })),
        per_viewer: false,
    })
}

/// A team's roster details a board row carries: who it stands for and where
/// it comes from.
#[cfg(target_arch = "wasm32")]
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
#[cfg(target_arch = "wasm32")]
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
/// no problem's score leaves every cell untried.
#[cfg(target_arch = "wasm32")]
pub(crate) fn handle_board(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    use broccoli_server_sdk::board_feed::{BoardCell, BoardFeed, BoardProblem, BoardRow};

    use crate::scoreboard::board_cell;

    let Some(board) = compute_scoreboard(host, req)? else {
        return Ok(PluginHttpResponse::per_viewer());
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
                let cells = match entry.score.as_ref().and_then(|s| s.problems.as_ref()) {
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
                    score: entry.score.as_ref().map(|s| s.total_score),
                    disqualified: false,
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
    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::to_value(&feed)?),
        per_viewer: false,
    })
}

/// Result of `subtask_scores_access_decision`: either the request must be
/// rejected before any subtask data is computed, or it may proceed with
/// `can_view_subtask_scores` telling the caller whether the per-subtask
/// breakdown itself should be populated or nulled.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SubtaskScoresAccess {
    Denied {
        status: u16,
        code: Refusal,
        message: &'static str,
    },
    Allowed {
        can_view_subtask_scores: bool,
        /// Whether the viewer reads the total, and so the maximum the
        /// judgement was scored against.
        can_view_total: bool,
    },
}

/// Pure access-control core of `handle_submission_subtask_scores`, kept out
/// from behind `#[cfg(target_arch = "wasm32")]` so `cargo test` reaches it.
///
/// Per `feedback.rs`'s `mask_for_level` doc comment, the
/// `can_view_subtask_scores` computation below is the ONLY place
/// `FeedbackLevel::SubtaskScores` is told apart from `FeedbackLevel::TotalOnly`
/// -- the generic submission-DTO mask (`mask_for_level`) treats the two as
/// byte-identical by design, deferring the distinction entirely to this
/// function. A repo-wide grep confirms there is no second enforcement point.
///
/// No host calls or I/O: `tokened_feedback` is the caller's precomputed
/// answer to "does a spent token unlock full feedback for this submission
/// right now", so the wasm shell can skip that storage read entirely when it
/// cannot affect the outcome (the short-circuit of
/// `can_view_all_submissions || phase == "after" || (... token check)`).
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn subtask_scores_access_decision(
    phase: &str,
    viewer_id: Option<i32>,
    submission_owner_id: i32,
    can_view_all_submissions: bool,
    tokened_feedback: bool,
    feedback_level: FeedbackLevel,
    peer_may_view: bool,
) -> SubtaskScoresAccess {
    // Another person's submission shows only to staff, or, once the contest
    // has ended, to a viewer the host would show the submission itself
    // (`peer_may_view`: a participant of a contest whose submissions are
    // visible). Scores never reach further than the submission does.
    let owner = viewer_id == Some(submission_owner_id);
    if !owner && !can_view_all_submissions && !(phase == "after" && peer_may_view) {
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

    let level =
        feedback_level.for_submission_scores(can_view_all_submissions, phase, tokened_feedback);

    SubtaskScoresAccess::Allowed {
        can_view_subtask_scores: level.shows_subtask_scores(),
        can_view_total: level.shows_total(),
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn handle_submission_subtask_scores(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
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
    let tokened_feedback = if !can_view_all_submissions && phase != "after" {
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
        contest_config.feedback_level,
        info.participant && sub_info.submissions_visible,
    );

    let (can_view_subtask_scores, can_view_total) = match access {
        SubtaskScoresAccess::Denied {
            status,
            code,
            message,
        } => {
            return Ok(PluginHttpResponse::refuse(status, code, message));
        }
        SubtaskScoresAccess::Allowed {
            can_view_subtask_scores,
            can_view_total,
        } => (can_view_subtask_scores, can_view_total),
    };

    // What the judgement was scored with, even when the problem's subtasks
    // changed since: its subtasks and the maximum they add up to, which every
    // view shows the judged total against.
    let judged = if can_view_total {
        load_current_judged_subtasks(host, contest_id, submission_id)?
    } else {
        None
    };
    let max_score = judged
        .as_ref()
        .map(|subtasks| round_score(subtasks.iter().map(|s| s.max_score).sum()));
    let subtasks = judged.filter(|_| can_view_subtask_scores);

    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::json!({
            "subtasks": subtasks,
            "max_score": max_score,
        })),
        per_viewer: false,
    })
}

#[cfg(test)]
mod subtask_scores_access_tests {
    use super::*;

    // The owner, mid-contest, with no token spent: the ONLY inputs varying
    // across these two calls are the feedback levels being distinguished.
    #[test]
    fn subtask_scores_are_visible_at_subtask_scores_level_but_not_total_only() {
        let subtask_scores = subtask_scores_access_decision(
            "during",
            Some(2),
            2,
            false,
            false,
            FeedbackLevel::SubtaskScores,
            false,
        );
        assert_eq!(
            subtask_scores,
            SubtaskScoresAccess::Allowed {
                can_view_subtask_scores: true,
                can_view_total: true
            },
            "SubtaskScores level must expose the per-subtask breakdown"
        );

        let total_only = subtask_scores_access_decision(
            "during",
            Some(2),
            2,
            false,
            false,
            FeedbackLevel::TotalOnly,
            false,
        );
        assert_eq!(
            total_only,
            SubtaskScoresAccess::Allowed {
                can_view_subtask_scores: false,
                can_view_total: true
            },
            "TotalOnly level must NOT expose the per-subtask breakdown"
        );
    }

    #[test]
    fn full_feedback_level_always_shows_subtask_scores() {
        let decision = subtask_scores_access_decision(
            "during",
            Some(2),
            2,
            false,
            false,
            FeedbackLevel::Full,
            false,
        );
        assert_eq!(
            decision,
            SubtaskScoresAccess::Allowed {
                can_view_subtask_scores: true,
                can_view_total: true
            }
        );
    }

    #[test]
    fn none_feedback_level_never_shows_subtask_scores_for_the_plain_owner() {
        let decision = subtask_scores_access_decision(
            "during",
            Some(2),
            2,
            false,
            false,
            FeedbackLevel::None,
            false,
        );
        assert_eq!(
            decision,
            SubtaskScoresAccess::Allowed {
                can_view_subtask_scores: false,
                can_view_total: false
            }
        );
    }

    #[test]
    fn can_view_all_submissions_bypasses_the_feedback_level_entirely() {
        // An organiser/view-all viewer sees subtask scores regardless of
        // configured level, even TotalOnly, and even for someone else's
        // submission.
        let decision = subtask_scores_access_decision(
            "during",
            Some(99),
            2,
            true,
            false,
            FeedbackLevel::TotalOnly,
            false,
        );
        assert_eq!(
            decision,
            SubtaskScoresAccess::Allowed {
                can_view_subtask_scores: true,
                can_view_total: true
            }
        );
    }

    #[test]
    fn a_spent_token_bypasses_the_feedback_level_for_the_owner() {
        let decision = subtask_scores_access_decision(
            "during",
            Some(2),
            2,
            false,
            true, // tokened_feedback
            FeedbackLevel::TotalOnly,
            false,
        );
        assert_eq!(
            decision,
            SubtaskScoresAccess::Allowed {
                can_view_subtask_scores: true,
                can_view_total: true
            }
        );
    }

    #[test]
    fn phase_after_shows_subtask_scores_to_a_peer_who_may_see_the_submission() {
        // Once the contest is over, feedback opens up for every viewer the
        // host shows the submission to, whatever the level.
        let decision = subtask_scores_access_decision(
            "after",
            Some(99),
            2,
            false,
            false,
            FeedbackLevel::TotalOnly,
            true,
        );
        assert_eq!(
            decision,
            SubtaskScoresAccess::Allowed {
                can_view_subtask_scores: true,
                can_view_total: true
            }
        );
    }

    #[test]
    fn phase_after_denies_a_peer_the_host_hides_the_submission_from() {
        // A contest that keeps submissions private, or a viewer who did not
        // take part: the scores stay as hidden as the submission.
        for viewer in [Some(99), None] {
            let decision = subtask_scores_access_decision(
                "after",
                viewer,
                2,
                false,
                false,
                FeedbackLevel::Full,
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
            "after",
            Some(2),
            2,
            false,
            false,
            FeedbackLevel::None,
            false,
        );
        assert_eq!(
            decision,
            SubtaskScoresAccess::Allowed {
                can_view_subtask_scores: true,
                can_view_total: true
            }
        );
    }

    #[test]
    fn a_peer_is_denied_before_the_contest_ends() {
        let decision = subtask_scores_access_decision(
            "during",
            Some(99),
            2,
            false,
            false,
            FeedbackLevel::Full,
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
            "during",
            None,
            2,
            false,
            false,
            FeedbackLevel::Full,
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
