//! The four routes not already covered by `setup.rs` (`/setup`) and
//! `ordering.rs` (`/matches/{id}/order`):
//!
//! - `POST /matches/{id}/start` -- staff only, begins a match once both
//!   players have ranked each other's problems and the round has opened.
//! - `POST /matches/{id}/force-decide` -- staff only: without a winner it
//!   re-evaluates the match now ("force expiry"); with one it awards the
//!   match, which no evidence-driven tick can do.
//! - `GET /bracket` -- the whole bracket, visibility-filtered per viewer.
//! - `GET /matches/{id}` -- one match, visibility-filtered per viewer.
//!
//! Kept off the WASM ABI, like `setup::handle_setup` and
//! `ordering::handle_order` -- the `api_*` wrappers in `lib.rs` adapt these.

use std::collections::HashMap;

use broccoli_server_sdk::prelude::*;
use serde::{Deserialize, Serialize};

use crate::bracket;
use crate::executor::{self, DriveError};
use crate::machine::{Event, Rejection};
use crate::model::{AdjudicationReason, MatchState, Phase, PhaseName, RoundDef, Setup};
use crate::refusal::Refusal;
use crate::storage;
use crate::visibility::{self, VisibilityCtx};

/// Map a failed [`executor::drive`] to its HTTP response.
fn drive_error(error: DriveError) -> ApiError {
    match error {
        DriveError::NotFound => {
            PluginHttpResponse::refuse(404, Refusal::MatchNotFound, "Match not found").into()
        }
        DriveError::Rejected(rejection) => {
            let (status, code) = match rejection {
                Rejection::AlreadyDecided => (409, Refusal::MatchDecided),
                Rejection::NotParticipant(_) => (400, Refusal::NotAPlayer),
                Rejection::NotAwaitingStart => (400, Refusal::NotAwaitingStart),
                Rejection::TooManyGames => (400, Refusal::NoGameLeft),
                Rejection::TimeOverflow(_) => (400, Refusal::TimeOutOfRange),
            };
            PluginHttpResponse::refuse(status, code, rejection.to_string()).into()
        }
        DriveError::Sdk(error) => error.into(),
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Started {
    state: PhaseName,
}

/// Handle `POST /matches/{match_id}/start`. Staff only (`contest:manage`).
pub fn handle_start(host: &Host, req: &PluginHttpRequest) -> Result<Answer<Started>, ApiError> {
    let info = req.contest()?;
    let contest_id = info.id;
    let match_id: u8 = req.param("match_id")?;

    let setup = storage::load_setup(host, contest_id)?.ok_or_else(|| {
        PluginHttpResponse::refuse(
            400,
            Refusal::BracketNotSetUp,
            "The bracket has not been set up yet",
        )
    })?;
    let current = storage::load_match(host, contest_id, match_id)?.ok_or_else(|| {
        PluginHttpResponse::refuse(404, Refusal::MatchNotFound, "Match not found")
    })?;
    if info.phase.stage() == ContestStage::Before {
        return Err(PluginHttpResponse::refuse(
            400,
            Refusal::ContestNotStarted,
            "The contest has not started yet",
        )
        .into());
    }
    if info.phase.stage() == ContestStage::After {
        return Err(PluginHttpResponse::refuse(
            400,
            Refusal::ContestEnded,
            "The contest has ended",
        )
        .into());
    }
    let event = if setup.is_scheduled(current.round) {
        let now = crate::clock::now_ms(host)?;
        let ready = setup
            .stage_clocks
            .get(&current.round)
            .is_some_and(|clock| !clock.awaiting_reschedule && now >= clock.starts_at_ms);
        if !ready {
            return Err(PluginHttpResponse::refuse(409, Refusal::FollowsStageSchedule, "This match follows its shared stage schedule; reschedule the unopened stage instead").into());
        }
        Event::Tick
    } else {
        if current.round > 1 {
            let matches = storage::load_all_matches(host, contest_id)?;
            let Some(stage_at) = bracket::stage_open_at_ms(&setup, &matches, current.round, 0)
            else {
                return Err(PluginHttpResponse::refuse(
                    409,
                    Refusal::StageNotOpen,
                    "This stage has not opened yet",
                )
                .into());
            };
            if crate::clock::now_ms(host)? < stage_at {
                return Err(PluginHttpResponse::refuse(
                    409,
                    Refusal::StageNotOpen,
                    "This stage has not opened yet",
                )
                .into());
            }
        }
        Event::Start
    };
    let updated = executor::drive(host, contest_id, match_id, event).map_err(drive_error)?;
    Ok(Answer(Started {
        state: updated.phase_name(),
    }))
}

/// Wire body for `POST /matches/{match_id}/force-decide`. `winner` absent
/// or `null` means "force expiry" (re-evaluate the match at the current
/// time); present means "award the match", which also resolves
/// adjudication.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ForceDecideRequest {
    #[serde(default)]
    winner: Option<i32>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ForceDecided {
    state: PhaseName,
    winner: Option<i32>,
}

/// Handle `POST /matches/{match_id}/force-decide`. Staff only
/// (`contest:manage`).
pub fn handle_force_decide(
    host: &Host,
    req: &PluginHttpRequest,
    body: ForceDecideRequest,
) -> Result<Answer<ForceDecided>, ApiError> {
    let contest_id = req.contest()?.id;
    let match_id: u8 = req.param("match_id")?;

    let event = match body.winner {
        None => Event::Tick,
        Some(winner) => Event::Award { winner },
    };
    let updated = executor::drive(host, contest_id, match_id, event).map_err(drive_error)?;
    Ok(Answer(ForceDecided {
        state: updated.phase_name(),
        winner: updated.winner(),
    }))
}

/// One match, as returned by `GET /bracket` and `GET /matches/{id}` --
/// every problem-id-bearing field has already been masked for the
/// requesting viewer (see `mask_problem`). Structural fields (who is
/// playing whom, the round, scores, phase, winner) are never masked: the
/// visibility rules are about PROBLEMS, not about bracket shape.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct MatchView {
    /// Set only on the viewer's own match while they have a problem to solve.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    own_feedback: Option<crate::feedback::PlayerFeedback>,
    id: u8,
    round: u8,
    stage_count: usize,
    kind: crate::model::MatchKind,
    third_place_enabled: bool,
    stage_start_at_ms: Option<i64>,
    ordering_deadline_ms: Option<i64>,
    next_game_at_ms: Option<i64>,
    pos: u8,
    player_a: i32,
    player_b: i32,
    /// Display names for `player_a` / `player_b`, resolved in one batched
    /// lookup per request (see [`attach_player_names`]). Who plays whom is
    /// structural and public, like the ids themselves, so never masked.
    /// `None` only if the lookup failed; the frontend falls back to the id.
    player_a_name: Option<String>,
    player_b_name: Option<String>,
    group_a: Vec<Option<i32>>,
    group_b: Vec<Option<i32>>,
    order_a: Option<Vec<Option<i32>>>,
    order_b: Option<Vec<Option<i32>>>,
    tiebreak_problem: Option<i32>,
    /// The problems of this match the viewer may open now, by the same
    /// [`mask_problem`] rule as the fields above: what the page shows and
    /// keeps, so it never works the rule out for itself.
    viewer_problem_ids: Vec<i32>,
    wins_to_advance: usize,
    score_a: u8,
    score_b: u8,
    state: PhaseName,
    winner: Option<i32>,
    /// When the match was decided, `0` until then.
    decided_at_ms: i64,
    /// [`MatchState::blocking_submission_id`]: set while the match waits
    /// for a judge, and KEPT when that wait escalates to staff, so staff
    /// know which submission to rejudge. `None` for anyone but staff: the
    /// others can neither open nor rejudge it.
    awaiting_submission_id: Option<i32>,
    /// Why the match needs staff, for staff only.
    adjudication_reason: Option<AdjudicationReason>,
    /// The last 小局's index, deadline and open time, taken from
    /// `MatchState::xiaoju.last()`.
    ///
    /// All three are `None` only BEFORE the first 小局 opens, while
    /// `xiaoju` is still empty. They are NOT cleared when the match is
    /// decided: games are never removed from `xiaoju`, so a `Decided` or
    /// `NeedsAdjudication` match keeps reporting its final 小局's now-past
    /// deadline. **A consumer must therefore derive "is this match still
    /// running" from `state`, never from the presence of these fields**, or
    /// it would show a live countdown ticking against a stale deadline on a
    /// finished match.
    ///
    /// Structural, like `state` -- not a problem id, so not masked. Both
    /// players already know when their own 小局 ends, and a spectator is
    /// entitled to the same clock, so there is nothing here to withhold.
    ///
    /// Present because a countdown MUST be driven by the server's deadline.
    /// Without these the frontend can only guess, and a guessed clock that
    /// reaches zero before the server has decided would announce a result
    /// the server has not made -- in front of an audience. The frontend
    /// deliberately renders "live timing unavailable" rather than
    /// fabricating one, so these fields are what turn the countdown on.
    current_xiaoju_index: Option<u8>,
    current_xiaoju_deadline_ms: Option<i64>,
    /// When the last 小局 stops taking submissions: its deadline, or the
    /// contest's end if that comes first ([`crate::clock::Clock::cutoff`]).
    /// The clock a player sees runs to this.
    current_game_cutoff_ms: Option<i64>,
    current_xiaoju_opened_at_ms: Option<i64>,
    current_game_base_deadline_ms: Option<i64>,
    match_extra_time_seconds: i64,
    /// Settled balance; the current game's deadlines drive its live consumption.
    extra_time_remaining_ms: i64,
    /// Every 小局 opened so far, in order - the per-game history staff and
    /// spectators need (who won which game, on which problems, and when). A
    /// game that has not opened is simply absent, and each problem id is
    /// masked by the same [`mask_problem`] rule as the rest of this view, so
    /// this adds no visibility that `order_a`/`order_b`/`tiebreak_problem`
    /// do not already grant.
    games: Vec<GameView>,
    /// While `Ordering`: when the match will start by itself (contest start
    /// or the end of a player's break), or `None` while a ranking is still
    /// missing. Always `None` once started. Structural, never masked.
    starts_at_ms: Option<i64>,
}

/// One opened 小局 as seen by the requesting viewer. Regular games give
/// each player their own problem from the opponent-chosen order; subsequent
/// tiebreak games give both players the same problem.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct GameView {
    index: u8,
    tiebreak: bool,
    problem_a: Option<i32>,
    problem_b: Option<i32>,
    opened_at_ms: i64,
    deadline_ms: i64,
    base_deadline_ms: i64,
    extra_time_used_ms: i64,
    winner: Option<i32>,
    decided: bool,
}

/// A player of the bracket, in [`BracketView::seeds`].
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SeedView {
    user_id: i32,
    /// As [`MatchView`]'s player names: `None` only if the lookup failed.
    name: Option<String>,
}

/// The whole bracket. Before it is set up it has no player, stage or match.
#[derive(Debug, Default, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct BracketView {
    player_count: u8,
    /// Every player in seed order: seed 1 meets seed 2 in the first round,
    /// seed 3 seed 4, and so on, before those matches exist too. Who plays
    /// whom is structural, like the matches' players.
    seeds: Vec<SeedView>,
    third_place_enabled: bool,
    total_matches: usize,
    stages: Vec<crate::stages::StageView>,
    matches: Vec<MatchView>,
    /// `None` if the server could not read the contest's times.
    contest_end_ms: Option<i64>,
    /// Whether the contest is over for everyone, so its problems may be read
    /// in it whatever the matches say (`crate::visibility`).
    problems_open: bool,
}

/// Whether `viewer` may see `problem_id` in `ctx`, per
/// `visibility::decide_problem` -- but adapted to `viewer: Option<i32>`
/// (an unauthenticated GET has no viewer at all) rather than that
/// function's `i32`. Mirrors `visibility::decide_visibility_decisions`'s
/// own `let Some(v) = viewer else { return Deny }` handling of that case,
/// generalised so `can_view_all` is still checked first (an admin needs no
/// viewer identity to see everything).
fn mask_problem(
    ctx: &VisibilityCtx,
    problem_id: i32,
    viewer: Option<i32>,
    can_view_all: bool,
) -> Option<i32> {
    if !can_view_all && viewer.is_none() {
        return None;
    }
    match visibility::decide_problem(ctx, problem_id, viewer.unwrap_or_default(), can_view_all) {
        WireDecision::Allow {} => Some(problem_id),
        // `decide_problem` (this plugin's own function, not the wire
        // protocol in general) only ever returns `Allow`/`Deny` -- it has
        // no partial-redaction concept for a single problem id, which is an
        // atomic "may see" / "may not see" question. `Redact` is matched
        // here only because `WireDecision` is a shared wire type with a
        // third variant used by OTHER plugins; treating it the same as
        // `Deny` fails closed rather than assuming a shape this function
        // never produces.
        WireDecision::Deny {} | WireDecision::Redact { .. } => None,
    }
}

/// Apply [`mask_problem`] to each entry of a problem group/order.
fn mask_group(
    ctx: &VisibilityCtx,
    group: &[i32],
    viewer: Option<i32>,
    can_view_all: bool,
) -> Vec<Option<i32>> {
    group
        .iter()
        .map(|&pid| mask_problem(ctx, pid, viewer, can_view_all))
        .collect()
}

/// Build one match's visibility-filtered view. `round_def` must be the
/// `RoundDef` that owns `m.round` -- callers resolve it from `Setup.rounds`
/// the same way `visibility.rs`/`gate.rs` do.
fn match_view(
    id: u8,
    m: &MatchState,
    round_def: &RoundDef,
    viewer: Option<i32>,
    staff: bool,
    setup: &Setup,
) -> MatchView {
    // The latest 小局, if any. Read once here so the timing fields below
    // cannot disagree with each other.
    let current = m.xiaoju.last();
    let ctx = visibility::ctx_from_match(m, round_def);
    let viewer_problem_ids = m
        .group_a
        .iter()
        .chain(&m.group_b)
        .chain(&ctx.tiebreak_problem)
        .filter_map(|&pid| mask_problem(&ctx, pid, viewer, staff))
        .collect();

    MatchView {
        own_feedback: None,
        id,
        stage_count: setup.rounds.len(),
        kind: setup.match_kind(m.round, m.pos),
        third_place_enabled: setup.third_place.is_some(),
        stage_start_at_ms: setup.stage_clocks.get(&m.round).map(|s| s.start_at_ms),
        ordering_deadline_ms: setup
            .stage_clocks
            .get(&m.round)
            .map(|s| s.ordering_deadline_ms),
        next_game_at_ms: match m.phase {
            Phase::Intermission { next_game_at_ms } => Some(next_game_at_ms),
            _ => None,
        },
        round: m.round,
        pos: m.pos,
        player_a: m.player_a,
        player_b: m.player_b,
        player_a_name: None,
        player_b_name: None,
        group_a: mask_group(&ctx, &m.group_a, viewer, staff),
        group_b: mask_group(&ctx, &m.group_b, viewer, staff),
        order_a: m
            .order_a
            .as_ref()
            .map(|o| mask_group(&ctx, o, viewer, staff)),
        order_b: m
            .order_b
            .as_ref()
            .map(|o| mask_group(&ctx, o, viewer, staff)),
        viewer_problem_ids,
        tiebreak_problem: ctx
            .tiebreak_problem
            .and_then(|pid| mask_problem(&ctx, pid, viewer, staff)),
        wins_to_advance: round_def.win_target(),
        score_a: m.score_a,
        score_b: m.score_b,
        state: m.phase_name(),
        winner: m.winner(),
        decided_at_ms: m.decided_at_ms().unwrap_or(0),
        awaiting_submission_id: m.blocking_submission_id().filter(|_| staff),
        adjudication_reason: match m.phase {
            Phase::NeedsAdjudication { adjudication } if staff => Some(adjudication.reason()),
            _ => None,
        },
        current_xiaoju_index: current.map(|x| x.index),
        current_xiaoju_deadline_ms: current.map(|x| x.deadline_ms),
        current_game_cutoff_ms: current.map(|x| x.deadline_ms),
        current_xiaoju_opened_at_ms: current.map(|x| x.opened_at_ms),
        current_game_base_deadline_ms: current.map(|x| x.base_deadline_ms),
        match_extra_time_seconds: m.match_extra_time_seconds,
        extra_time_remaining_ms: m.extra_time_remaining_ms,
        games: m
            .xiaoju
            .iter()
            .map(|x| {
                let (a, b) = game_problems(m, round_def, x.index);
                let mask =
                    |pid: Option<i32>| pid.and_then(|pid| mask_problem(&ctx, pid, viewer, staff));
                GameView {
                    index: x.index,
                    tiebreak: !m.is_regular_game(x.index),
                    problem_a: mask(a),
                    problem_b: mask(b),
                    opened_at_ms: x.opened_at_ms,
                    deadline_ms: x.deadline_ms,
                    base_deadline_ms: x.base_deadline_ms,
                    extra_time_used_ms: x.extra_time_used_ms,
                    winner: x.winner,
                    decided: x.decided,
                }
            })
            .collect(),
        starts_at_ms: None,
    }
}

/// Fill in what a view takes from the contest's times: `starts_at_ms` (see
/// [`bracket::start_at_ms`]), and `current_game_cutoff_ms` where the contest
/// ends before the game's deadline. Returns the contest's end time.
/// Best-effort like the names: a failed contest lookup leaves the start and
/// the end `None` and the cutoff at the deadline.
fn attach_contest_times(
    host: &Host,
    contest: i32,
    setup: &Setup,
    matches: &[(u8, MatchState)],
    views: &mut [MatchView],
) -> Option<i64> {
    let times = crate::clock::contest_times(host, contest).ok()?;
    for v in views.iter_mut() {
        if let Some((_, m)) = matches.iter().find(|(id, _)| *id == v.id) {
            v.starts_at_ms = bracket::start_at_ms(setup, matches, m, times.start_ms);
        }
        v.current_game_cutoff_ms = v
            .current_game_cutoff_ms
            .map(|cutoff| times.end_ms.map_or(cutoff, |end| cutoff.min(end)));
    }
    times.end_ms
}

/// The problems each player faces in 小局 `index`: position `index` of the
/// order imposed on them for a regular game, the round's remaining indexed
/// tiebreak problem (the same for both) for a tiebreak.
fn game_problems(m: &MatchState, round_def: &RoundDef, index: u8) -> (Option<i32>, Option<i32>) {
    let i = index as usize;
    if m.is_regular_game(index) {
        (
            m.order_a.as_ref().map(|o| o[i]),
            m.order_b.as_ref().map(|o| o[i]),
        )
    } else {
        let t = round_def.tiebreak.get(i - m.group_a.len()).copied();
        (t, t)
    }
}

/// The names of the players `ids` with ONE query - the same `"user"` lookup
/// the morning round (codelink-qualifier) uses for its standings, so both
/// halves of the event show contestants the same way. Best-effort: names are
/// cosmetic, so a failed lookup logs and names nobody rather than failing the
/// whole bracket view mid-contest.
fn player_names(host: &Host, ids: &[i32]) -> HashMap<i32, String> {
    if ids.is_empty() {
        return HashMap::new();
    }
    let mut p = Params::new();
    let placeholders: Vec<String> = ids.iter().map(|id| p.bind(*id)).collect();
    let sql = format!(
        "SELECT id AS user_id, username, display_name FROM \"user\" WHERE id IN ({})",
        placeholders.join(",")
    );
    let rows: Vec<UserIdentity> = match host.db.query_with_args(&sql, &p.into_args()) {
        Ok(rows) => rows,
        Err(e) => {
            let _ = host.log.info(&format!(
                "codelink-bracket: player name lookup failed: {e:?}"
            ));
            return HashMap::new();
        }
    };
    rows.into_iter()
        .map(|r| (r.user_id, r.display_label().to_owned()))
        .collect()
}

/// Fill in `player_{a,b}_name` for every view.
fn attach_player_names(views: &mut [MatchView], names: &HashMap<i32, String>) {
    for v in views.iter_mut() {
        v.player_a_name = names.get(&v.player_a).cloned();
        v.player_b_name = names.get(&v.player_b).cloned();
    }
}

/// Handle `GET /bracket`: every match created so far, visibility-filtered
/// for the requesting viewer. Anyone who may read the contest may call this,
/// and anyone at all while the contest publishes its results (the host checks
/// it before the handler runs); per-problem visibility narrows what each
/// viewer actually sees within the response, same division of labour as the
/// `visibility` query topic itself. A viewer who is not signed in sees who
/// plays whom, the scores and the clocks, and no problem.
pub fn handle_get_bracket(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<BracketView>, ApiError> {
    let contest = req.contest()?;
    let contest_id = contest.id;

    let Some(setup) = storage::load_setup(host, contest_id)? else {
        // Before /setup has run there is nothing to show yet -- an empty
        // bracket, not an error: a spectator polling before staff has
        // configured the contest should see "nothing yet", not a 404.
        return Ok(Answer(BracketView::default()));
    };
    let matches = storage::load_all_matches(host, contest_id)?;

    let viewer = req.user_id();
    let staff = req.is_staff();
    let mut views: Vec<MatchView> = matches
        .iter()
        .filter_map(|(id, m)| {
            let round_def = setup.round_for_match(m.round, m.pos)?;
            Some(match_view(*id, m, &round_def, viewer, staff, &setup))
        })
        .collect();
    let names = player_names(host, &setup.seeds);
    attach_player_names(&mut views, &names);
    attach_own_feedback(host, contest_id, &setup, &matches, &mut views, viewer)?;
    let contest_end_ms = attach_contest_times(host, contest_id, &setup, &matches, &mut views);
    let server_now_ms = crate::clock::now_ms(host).ok();
    let stages = crate::stages::views(&setup, &matches, server_now_ms.unwrap_or(0));

    Ok(Answer(BracketView {
        player_count: setup.player_count(),
        seeds: setup
            .seeds
            .iter()
            .map(|&user_id| SeedView {
                user_id,
                name: names.get(&user_id).cloned(),
            })
            .collect(),
        third_place_enabled: setup.third_place.is_some(),
        total_matches: setup.total_matches(),
        stages,
        matches: views,
        contest_end_ms,
        problems_open: contest.phase.has_ended(),
    }))
}

/// Handle `GET /matches/{match_id}`: one match, visibility-filtered for the
/// requesting viewer. See [`handle_get_bracket`] for the access-gate
/// rationale, identical here.
pub fn handle_get_match(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<MatchView>, ApiError> {
    let contest_id = req.contest()?.id;
    let match_id: u8 = req.param("match_id")?;

    let setup = storage::load_setup(host, contest_id)?.ok_or_else(|| {
        PluginHttpResponse::refuse(
            404,
            Refusal::BracketNotSetUp,
            "The bracket has not been set up yet",
        )
    })?;
    let m = storage::load_match(host, contest_id, match_id)?.ok_or_else(|| {
        PluginHttpResponse::refuse(404, Refusal::MatchNotFound, "Match not found")
    })?;
    let round_def = setup
        .round_for_match(m.round, m.pos)
        .ok_or_else(|| ApiError::internal("Match references an undefined round"))?;

    let viewer = req.user_id();
    let staff = req.is_staff();
    let mut view = [match_view(match_id, &m, &round_def, viewer, staff, &setup)];
    attach_player_names(&mut view, &player_names(host, &[m.player_a, m.player_b]));
    attach_own_feedback(
        host,
        contest_id,
        &setup,
        &[(match_id, m.clone())],
        &mut view,
        viewer,
    )?;
    if !m.phase.is_closed() {
        // Only when a ranking match starts depends on the other matches.
        let matches = if m.phase == Phase::Ordering {
            storage::load_all_matches(host, contest_id)?
        } else {
            vec![(match_id, m.clone())]
        };
        attach_contest_times(host, contest_id, &setup, &matches, &mut view);
    }
    let [view] = view;

    Ok(Answer(view))
}

fn attach_own_feedback(
    host: &Host,
    contest: i32,
    setup: &Setup,
    matches: &[(u8, MatchState)],
    views: &mut [MatchView],
    viewer: Option<i32>,
) -> Result<(), SdkError> {
    let Some(viewer) = viewer else {
        return Ok(());
    };
    for view in views {
        let Some((_, m)) = matches
            .iter()
            .find(|(id, m)| *id == view.id && (m.player_a == viewer || m.player_b == viewer))
        else {
            continue;
        };
        let Some(round) = setup.round_for_match(m.round, m.pos) else {
            continue;
        };
        let Some(problem) = m.current_problem(&round, viewer) else {
            continue;
        };
        view.own_feedback = Some(crate::feedback::player_feedback(
            host,
            contest,
            m,
            viewer,
            problem,
            setup.penalty_seconds,
        )?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::test_support::{bracket_contest, queue_now, seed, setup_two_rounds};

    use super::*;
    use crate::model::XiaojuState;
    use broccoli_server_sdk::api::RouteAnswer;
    use broccoli_server_sdk::permissions as perm;

    // The routes as their exports serve them.
    type Response = Result<PluginHttpResponse, ApiError>;

    fn handle_start(host: &Host, req: &PluginHttpRequest) -> Response {
        super::handle_start(host, req)?.into_response()
    }

    fn handle_force_decide(host: &Host, req: &PluginHttpRequest) -> Response {
        super::handle_force_decide(host, req, parse_body(req, Refusal::InvalidRequestBody)?)?
            .into_response()
    }

    fn handle_get_bracket(host: &Host, req: &PluginHttpRequest) -> Response {
        super::handle_get_bracket(host, req)?.into_response()
    }

    fn handle_get_match(host: &Host, req: &PluginHttpRequest) -> Response {
        super::handle_get_match(host, req)?.into_response()
    }

    fn match_in_ordering() -> MatchState {
        MatchState {
            round: 1,
            pos: 0,
            player_a: 10,
            player_b: 20,
            group_a: vec![101, 102, 103],
            group_b: vec![201, 202, 203],
            phase: Phase::Ordering,
            ..Default::default()
        }
    }

    // -- handle_start (host wiring) --

    fn request(contest_id: i32, match_id: u8, auth: Option<PluginHttpAuth>) -> PluginHttpRequest {
        let mut params = HashMap::new();
        params.insert("contest_id".to_string(), contest_id.to_string());
        params.insert("match_id".to_string(), match_id.to_string());
        PluginHttpRequest {
            method: "POST".into(),
            path: String::new(),
            params,
            query: HashMap::new(),
            headers: HashMap::new(),
            body: None,
            auth,
            contest: Some(bracket_contest(contest_id, ContestPhase::Running)),
            problem_id: None,
            viewer: None,
        }
    }

    fn staff_auth() -> PluginHttpAuth {
        PluginHttpAuth {
            user_id: 1,
            username: "staff".into(),
            roles: vec![],
            permissions: vec![perm::CONTEST_MANAGE.to_string()],
        }
    }

    fn player_auth(user_id: i32) -> PluginHttpAuth {
        PluginHttpAuth {
            user_id,
            username: format!("player{user_id}"),
            roles: vec![],
            permissions: vec![],
        }
    }

    #[test]
    fn staff_start_cannot_bypass_an_incomplete_previous_stage() {
        let host = Host::mock();
        let mut m = match_in_ordering();
        m.round = 2;
        let id = storage::match_id_for(16, 2, 0);
        seed(&host, 7, &setup_two_rounds(), id, &m);
        let err = handle_start(&host, &request(7, id, Some(staff_auth()))).unwrap_err();
        assert_eq!(err.into_response().status, 409);
        assert_eq!(
            storage::load_match(&host, 7, id).unwrap().unwrap().phase,
            Phase::Ordering
        );
    }

    #[test]
    fn handle_start_overrides_a_missing_ranking_with_the_listed_order() {
        let host = Host::mock();
        let setup = setup_two_rounds();
        let mut m = match_in_ordering();
        m.order_a = Some(vec![103, 101, 102]);
        // order_b missing: player A never ranked B's problems.
        let match_id = storage::match_id_for(16, 1, 0);
        seed(&host, 7, &setup, match_id, &m);
        queue_now(&host, 1_000);

        let resp = handle_start(&host, &request(7, match_id, Some(staff_auth()))).unwrap();
        assert_eq!(resp.status, 200);

        let reloaded = storage::load_match(&host, 7, match_id).unwrap().unwrap();
        assert_eq!(reloaded.phase, Phase::Playing);
        assert_eq!(reloaded.order_b, Some(reloaded.group_b));
        assert_eq!(reloaded.order_a, Some(vec![103, 101, 102]));
    }

    #[test]
    fn handle_start_opens_the_first_xiaoju_and_schedules_its_deadline() {
        let host = Host::mock();
        let setup = setup_two_rounds();
        let mut m = match_in_ordering();
        m.order_a = Some(vec![103, 101, 102]);
        m.order_b = Some(vec![203, 201, 202]);
        let match_id = storage::match_id_for(16, 1, 0);
        seed(&host, 7, &setup, match_id, &m);

        queue_now(&host, 1_000);

        let resp = handle_start(&host, &request(7, match_id, Some(staff_auth()))).unwrap();
        assert_eq!(resp.status, 200);

        let reloaded = storage::load_match(&host, 7, match_id).unwrap().unwrap();
        assert_eq!(reloaded.phase, Phase::Playing);
        assert_eq!(reloaded.xiaoju.len(), 1);
        assert_eq!(reloaded.xiaoju[0].index, 0);
        let key = crate::timers::TimerKey::Match {
            contest: 7,
            match_id,
            timer: crate::machine::MatchTimer::Deadline { game: 0 },
        };
        assert!(host.timer.is_scheduled(&key.encode()));
    }

    // -- handle_force_decide (host wiring) --

    #[test]
    fn handle_force_decide_rejects_a_winner_who_is_not_a_participant() {
        let host = Host::mock();
        let setup = setup_two_rounds();
        let mut m = match_in_ordering();
        m.phase = Phase::NeedsAdjudication {
            adjudication: crate::model::Adjudication::TiebreakExhausted,
        };
        seed(&host, 7, &setup, 0, &m);

        let mut req = request(7, 0, Some(staff_auth()));
        req.body = Some(serde_json::json!({ "winner": 999 }));
        queue_now(&host, 9_000);
        let err = handle_force_decide(&host, &req).unwrap_err();
        assert_eq!(err.into_response().status, 400);
    }

    #[test]
    fn handle_force_decide_with_an_explicit_winner_resolves_adjudication() {
        let host = Host::mock();
        let setup = setup_two_rounds();
        let mut m = match_in_ordering();
        m.phase = Phase::NeedsAdjudication {
            adjudication: crate::model::Adjudication::TiebreakExhausted,
        };
        seed(&host, 7, &setup, 0, &m);

        let mut req = request(7, 0, Some(staff_auth()));
        req.body = Some(serde_json::json!({ "winner": 10 }));
        queue_now(&host, 9_000_000);
        let resp = handle_force_decide(&host, &req).unwrap();
        assert_eq!(resp.status, 200);

        let reloaded = storage::load_match(&host, 7, 0).unwrap().unwrap();
        assert_eq!(
            reloaded.phase,
            Phase::Decided {
                winner: 10,
                decided_at_ms: 9_000_000
            }
        );
    }

    #[test]
    fn awarding_a_decided_match_again_is_a_conflict() {
        let host = Host::mock();
        let mut m = match_in_ordering();
        m.phase = Phase::Decided {
            winner: 10,
            decided_at_ms: 5,
        };
        seed(&host, 7, &setup_two_rounds(), 0, &m);
        let mut req = request(7, 0, Some(staff_auth()));
        req.body = Some(serde_json::json!({ "winner": 20 }));
        queue_now(&host, 9_000);
        let err = handle_force_decide(&host, &req).unwrap_err();
        assert_eq!(err.into_response().status, 409);
        assert_eq!(storage::load_match(&host, 7, 0).unwrap().unwrap(), m);
    }

    #[test]
    fn handle_force_decide_with_no_winner_ticks_the_match_now() {
        // "Force expiry": a 小局 whose deadline has already passed, with no
        // AC recorded, is decided scoreless exactly as if its deadline
        // wakeup had just fired.
        let host = Host::mock();
        let setup = setup_two_rounds();
        let mut m = match_in_ordering();
        m.phase = Phase::Playing;
        m.order_a = Some(vec![103, 101, 102]);
        m.order_b = Some(vec![203, 201, 202]);
        m.xiaoju = vec![XiaojuState {
            index: 0,
            opened_at_ms: 0,
            deadline_ms: 1_000_000,
            winner: None,
            decided: false,
            ..Default::default()
        }];
        seed(&host, 7, &setup, 0, &m);

        queue_now(&host, 1_000_000);
        host.db.queue_query_result(serde_json::Value::Array(vec![])); // no subs

        let mut req = request(7, 0, Some(staff_auth()));
        req.body = Some(serde_json::json!({}));
        let resp = handle_force_decide(&host, &req).unwrap();
        assert_eq!(resp.status, 200);

        let reloaded = storage::load_match(&host, 7, 0).unwrap().unwrap();
        assert!(reloaded.xiaoju[0].decided);
        assert_eq!(reloaded.xiaoju[0].winner, None);
    }

    // -- MatchView 小局 timing: what drives the client countdown --

    #[test]
    fn games_list_each_opened_game_and_mask_it_like_the_rest_of_the_view() {
        let mut m = match_in_ordering();
        m.phase = Phase::Playing;
        m.order_a = Some(vec![103, 101, 102]);
        m.order_b = Some(vec![203, 201, 202]);
        m.xiaoju = vec![
            XiaojuState {
                index: 0,
                opened_at_ms: 0,
                deadline_ms: 60_000,
                winner: Some(10),
                decided: true,
                ..Default::default()
            },
            XiaojuState {
                index: 1,
                opened_at_ms: 60_000,
                deadline_ms: 120_000,
                winner: None,
                decided: false,
                ..Default::default()
            },
        ];
        let setup = setup_two_rounds();
        let round_def = &setup.rounds[0];

        // Staff see both players' problems for every opened game, and no
        // entry at all for the game that has not opened.
        let staff = match_view(0, &m, round_def, None, true, &setup);
        assert_eq!(staff.games.len(), 2);
        assert_eq!(
            (staff.games[0].problem_a, staff.games[0].problem_b),
            (Some(103), Some(203))
        );
        assert_eq!(
            (staff.games[1].problem_a, staff.games[1].problem_b),
            (Some(101), Some(201))
        );
        assert_eq!(staff.games[0].winner, Some(10));
        assert!(!staff.games[1].tiebreak);

        // Each game's problems obey exactly the same masking as the orders.
        for viewer in [Some(10), Some(20), Some(99), None] {
            let v = match_view(0, &m, round_def, viewer, false, &setup);
            for g in &v.games {
                let i = g.index as usize;
                assert_eq!(
                    g.problem_a,
                    v.order_a.as_ref().unwrap()[i],
                    "viewer {viewer:?} game {i} a"
                );
                assert_eq!(
                    g.problem_b,
                    v.order_b.as_ref().unwrap()[i],
                    "viewer {viewer:?} game {i} b"
                );
            }
        }
    }

    #[test]
    fn match_view_exposes_the_open_xiaoju_timing_for_the_countdown() {
        // The frontend must never invent a deadline. If these are absent it
        // renders "live timing unavailable" rather than running a guessed
        // clock that could hit zero and announce a result the server has not
        // made. So a missing field here is not cosmetic - it silently
        // disables the countdown for a live, spectated match.
        let mut m = match_in_ordering();
        m.phase = Phase::Playing;
        m.order_a = Some(vec![103, 101, 102]);
        m.order_b = Some(vec![203, 201, 202]);
        m.xiaoju = vec![XiaojuState {
            index: 1,
            opened_at_ms: 5_000,
            deadline_ms: 65_000,
            winner: None,
            decided: false,
            ..Default::default()
        }];
        let setup = setup_two_rounds();

        let view = match_view(0, &m, &setup.rounds[0], Some(m.player_a), false, &setup);

        assert_eq!(view.current_xiaoju_index, Some(1));
        assert_eq!(view.current_xiaoju_opened_at_ms, Some(5_000));
        assert_eq!(view.current_xiaoju_deadline_ms, Some(65_000));
    }

    #[test]
    fn match_view_reports_no_xiaoju_timing_before_the_first_one_opens() {
        // Boundary the naive `unwrap_or(0)` gets wrong: 0 is a legitimate
        // epoch value, so "no 小局 open" must be absent, not zero. A client
        // told `deadline_ms: 0` would show a countdown that expired in 1970.
        let m = match_in_ordering();
        let setup = setup_two_rounds();

        let view = match_view(0, &m, &setup.rounds[0], Some(m.player_a), false, &setup);

        assert_eq!(view.current_xiaoju_index, None);
        assert_eq!(view.current_xiaoju_opened_at_ms, None);
        assert_eq!(view.current_xiaoju_deadline_ms, None);
        assert_eq!(view.current_game_base_deadline_ms, None);
        assert_eq!(view.extra_time_remaining_ms, 0);
    }

    #[test]
    fn match_view_exposes_shared_timing_without_revealing_future_problems() {
        let mut m = match_in_ordering();
        m.phase = Phase::Playing;
        m.match_extra_time_seconds = 5;
        m.extra_time_remaining_ms = 3_000;
        m.xiaoju.push(XiaojuState {
            opened_at_ms: 1_000,
            base_deadline_ms: 11_000,
            deadline_ms: 14_000,
            ..Default::default()
        });
        let setup = setup_two_rounds();
        let view = match_view(0, &m, &setup.rounds[0], Some(m.player_a), false, &setup);
        assert_eq!(view.current_game_base_deadline_ms, Some(11_000));
        assert_eq!(view.current_xiaoju_deadline_ms, Some(14_000));
        assert_eq!(view.extra_time_remaining_ms, 3_000);
        assert_eq!(view.match_extra_time_seconds, 5);
        assert_eq!(view.games[0].base_deadline_ms, 11_000);
        assert_eq!(view.games[0].extra_time_used_ms, 0);
        assert_eq!(view.group_a[1], None);
    }

    #[test]
    fn match_view_still_reports_the_final_xiaoju_timing_after_the_match_is_decided() {
        // Games are never removed from `xiaoju`, so a decided match keeps
        // reporting its last 小局's now-past deadline rather than going
        // `None`. Consumers derive "still running" from `state`, never from
        // the presence of these fields.
        let mut m = match_in_ordering();
        m.phase = Phase::Decided {
            winner: m.player_a,
            decided_at_ms: 70_000,
        };
        m.order_a = Some(vec![103, 101, 102]);
        m.order_b = Some(vec![203, 201, 202]);
        m.xiaoju = vec![XiaojuState {
            index: 2,
            opened_at_ms: 10_000,
            deadline_ms: 70_000,
            winner: Some(10),
            decided: true,
            ..Default::default()
        }];
        let setup = setup_two_rounds();

        let view = match_view(0, &m, &setup.rounds[0], Some(m.player_a), false, &setup);

        assert_eq!(view.state, PhaseName::Decided);
        assert_eq!(
            view.current_xiaoju_index,
            Some(2),
            "a decided match still reports its final 小局 -- consumers must key off `state`"
        );
        assert_eq!(view.current_xiaoju_deadline_ms, Some(70_000));
    }

    // -- GET /bracket, GET /matches/{id}: the visibility-masking gap --

    fn seed_match_in_progress(host: &Host, contest: i32) {
        let setup = setup_two_rounds();
        let m = MatchState {
            round: 1,
            pos: 0,
            player_a: 10,
            player_b: 20,
            group_a: vec![101, 102, 103],
            group_b: vec![201, 202, 203],
            order_a: Some(vec![103, 101, 102]),
            order_b: Some(vec![203, 201, 202]),
            phase: Phase::Playing,
            xiaoju: vec![XiaojuState {
                index: 0,
                opened_at_ms: 0,
                deadline_ms: 1_000_000,
                winner: None,
                decided: false,
                ..Default::default()
            }],
            ..Default::default()
        };
        seed(host, contest, &setup, 0, &m);
    }

    fn get_request(
        contest_id: i32,
        match_id: u8,
        auth: Option<PluginHttpAuth>,
    ) -> PluginHttpRequest {
        let mut params = HashMap::new();
        params.insert("contest_id".to_string(), contest_id.to_string());
        params.insert("match_id".to_string(), match_id.to_string());
        PluginHttpRequest {
            method: "GET".into(),
            path: String::new(),
            params,
            query: HashMap::new(),
            headers: HashMap::new(),
            body: None,
            auth,
            contest: Some(bracket_contest(contest_id, ContestPhase::Running)),
            problem_id: None,
            viewer: None,
        }
    }

    #[test]
    fn get_match_hides_a_players_own_current_problem_from_that_same_player() {
        // Without per-viewer masking, a GET response would leak `group_a`
        // (including a problem the owner has not reached yet) to the owner
        // themself.
        let host = Host::mock();
        seed_match_in_progress(&host, 7);

        let resp = handle_get_match(&host, &get_request(7, 0, Some(player_auth(10)))).unwrap();
        assert_eq!(resp.status, 200);
        let body = resp.body.unwrap();
        // Player A's own group is masked entry-by-entry against `group_a`'s
        // OWN array order (not `order_a`'s ranking order): only the problem
        // at the current ranking position (103, sitting at `group_a[2]`) is
        // visible, so it is the third element here, not the first.
        assert_eq!(body["group_a"], serde_json::json!([null, null, 103]));
        assert_eq!(body["viewer_problem_ids"], serde_json::json!([103]));
    }

    #[test]
    fn get_match_hides_the_opponents_group_after_ordering() {
        let host = Host::mock();
        seed_match_in_progress(&host, 7);

        let resp = handle_get_match(&host, &get_request(7, 0, Some(player_auth(20)))).unwrap();
        let body = resp.body.unwrap();
        assert_eq!(body["group_a"], serde_json::json!([null, null, null]));
    }

    #[test]
    fn get_match_hides_everything_from_an_uninvolved_anonymous_viewer() {
        let host = Host::mock();
        seed_match_in_progress(&host, 7);

        let resp = handle_get_match(&host, &get_request(7, 0, None)).unwrap();
        let body = resp.body.unwrap();
        assert_eq!(body["group_a"], serde_json::json!([null, null, null]));
        assert_eq!(body["group_b"], serde_json::json!([null, null, null]));
        assert_eq!(body["viewer_problem_ids"], serde_json::json!([]));
        // Structural fields are never masked.
        assert_eq!(body["player_a"], 10);
        assert_eq!(body["state"], "in_progress");
    }

    /// What a guest is served while the contest publishes its results: every
    /// field but those naming the matches' shape, players and clocks is empty.
    #[test]
    fn a_viewer_who_is_not_staff_is_told_neither_why_nor_on_what_a_match_waits() {
        let host = Host::mock();
        seed_match_in_progress(&host, 7);
        storage::update_match(&host, 7, 0, |m| {
            m.phase = Phase::NeedsAdjudication {
                adjudication: crate::model::Adjudication::StuckJudge { submission_id: 77 },
            };
            Ok(())
        })
        .unwrap();
        for auth in [None, Some(player_auth(10)), Some(player_auth(99))] {
            let body = handle_get_bracket(&host, &bracket_request(7, auth.clone()))
                .unwrap()
                .body
                .unwrap();
            let m = &body["matches"][0];
            assert_eq!(m["state"], "needs_adjudication", "{auth:?}");
            assert!(m["awaiting_submission_id"].is_null(), "{auth:?}");
            assert!(m["adjudication_reason"].is_null(), "{auth:?}");
        }
        let guest = handle_get_bracket(&host, &bracket_request(7, None))
            .unwrap()
            .body
            .unwrap();
        let m = &guest["matches"][0];
        assert!(m.get("own_feedback").is_none());
        for field in ["group_a", "group_b", "order_a", "order_b"] {
            assert_eq!(m[field], serde_json::json!([null, null, null]), "{field}");
        }
        assert!(m["tiebreak_problem"].is_null());
        assert!(m["games"][0]["problem_a"].is_null() && m["games"][0]["problem_b"].is_null());
        assert_eq!(m["viewer_problem_ids"], serde_json::json!([]));

        let staff = handle_get_bracket(&host, &bracket_request(7, Some(staff_auth())))
            .unwrap()
            .body
            .unwrap();
        assert_eq!(staff["matches"][0]["awaiting_submission_id"], 77);
        assert_eq!(staff["matches"][0]["adjudication_reason"], "stuck_judge");
    }

    #[test]
    fn the_bracket_names_every_seed_before_its_first_match_exists() {
        let host = Host::mock();
        host.storage
            .set(&[(
                storage::setup_key(7).as_str(),
                serde_json::to_string(&setup_two_rounds()).unwrap().as_str(),
            )])
            .unwrap();
        host.db.queue_query_result(serde_json::json!([
            { "user_id": 1, "username": "alice", "display_name": "Alice" },
        ]));
        let body = handle_get_bracket(&host, &bracket_request(7, None))
            .unwrap()
            .body
            .unwrap();
        assert_eq!(body["matches"], serde_json::json!([]));
        assert_eq!(body["seeds"].as_array().unwrap().len(), 16);
        assert_eq!(
            body["seeds"][0],
            serde_json::json!({ "user_id": 1, "name": "Alice" })
        );
        assert_eq!(
            body["seeds"][1],
            serde_json::json!({ "user_id": 2, "name": null })
        );
    }

    #[test]
    fn a_game_running_past_the_contest_end_is_cut_off_there() {
        for (end_ms, cutoff) in [
            (serde_json::json!(400_000.0), 400_000),
            (serde_json::json!(2_000_000.0), 1_000_000),
            (serde_json::Value::Null, 1_000_000),
        ] {
            let host = Host::mock();
            seed_match_in_progress(&host, 7);
            host.db.queue_query_result(serde_json::json!([])); // names
            host.db
                .queue_query_result(serde_json::json!([{ "start_ms": 0.0, "end_ms": end_ms }]));
            let body = handle_get_match(&host, &get_request(7, 0, None))
                .unwrap()
                .body
                .unwrap();
            assert_eq!(body["current_game_cutoff_ms"], cutoff);
            assert_eq!(body["current_xiaoju_deadline_ms"], 1_000_000);
        }
    }

    #[test]
    fn get_match_shows_everything_to_either_staff_permission() {
        for staff in [perm::SUBMISSION_VIEW_ALL, perm::CONTEST_MANAGE] {
            let host = Host::mock();
            seed_match_in_progress(&host, 7);

            let mut auth = player_auth(999);
            auth.permissions = vec![staff.to_string()];
            let resp = handle_get_match(&host, &get_request(7, 0, Some(auth))).unwrap();
            let body = resp.body.unwrap();
            assert_eq!(
                body["group_a"],
                serde_json::json!(vec![101, 102, 103]),
                "{staff}"
            );
            assert_eq!(
                body["group_b"],
                serde_json::json!(vec![201, 202, 203]),
                "{staff}"
            );
        }
    }

    #[test]
    fn get_match_returns_404_for_a_match_that_was_never_created() {
        let host = Host::mock();
        host.storage
            .set(&[(
                storage::setup_key(7).as_str(),
                serde_json::to_string(&setup_two_rounds()).unwrap().as_str(),
            )])
            .unwrap();
        let err = handle_get_match(&host, &get_request(7, 0, Some(player_auth(10)))).unwrap_err();
        assert_eq!(err.into_response().status, 404);
    }

    fn bracket_request(contest_id: i32, auth: Option<PluginHttpAuth>) -> PluginHttpRequest {
        let mut params = HashMap::new();
        params.insert("contest_id".to_string(), contest_id.to_string());
        PluginHttpRequest {
            method: "GET".into(),
            path: String::new(),
            params,
            query: HashMap::new(),
            headers: HashMap::new(),
            body: None,
            auth,
            contest: Some(bracket_contest(contest_id, ContestPhase::Running)),
            problem_id: None,
            viewer: None,
        }
    }

    #[test]
    fn get_bracket_returns_an_empty_list_before_setup_has_run() {
        let host = Host::mock();
        let resp = handle_get_bracket(&host, &bracket_request(7, Some(player_auth(10)))).unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body.unwrap()["matches"], serde_json::json!([]));
    }

    #[test]
    fn get_bracket_masks_each_match_for_the_requesting_viewer() {
        let host = Host::mock();
        seed_match_in_progress(&host, 7);

        let resp = handle_get_bracket(&host, &bracket_request(7, Some(player_auth(10)))).unwrap();
        let matches = resp.body.unwrap()["matches"].clone();
        assert_eq!(matches.as_array().unwrap().len(), 1);
        // See `get_match_hides_a_players_own_current_problem_from_that_same_player`
        // for why the visible entry lands at `group_a`'s own index (2), not
        // at the front.
        assert_eq!(matches[0]["group_a"], serde_json::json!([null, null, 103]));
    }
    #[test]
    fn get_bracket_prefers_display_names_and_keeps_username_fallback() {
        for (display_name, expected) in [
            (None, "bob"),
            (Some(" \t"), "bob"),
            (Some("同名选手"), "同名选手"),
        ] {
            let host = Host::mock();
            seed_match_in_progress(&host, 7);
            host.db.queue_query_result(serde_json::json!([
                { "user_id": 10, "username": "alice", "display_name": " 同名选手 " },
                { "user_id": 20, "username": "bob", "display_name": display_name },
            ]));

            let resp =
                handle_get_bracket(&host, &bracket_request(7, Some(player_auth(10)))).unwrap();
            let m = resp.body.unwrap()["matches"][0].clone();
            assert_eq!(m["player_a"], 10);
            assert_eq!(m["player_b"], 20);
            assert_eq!(m["player_a_name"], "同名选手");
            assert_eq!(m["player_b_name"], expected);
        }
    }

    #[test]
    fn get_bracket_still_renders_when_the_name_lookup_returns_nothing() {
        let host = Host::mock();
        seed_match_in_progress(&host, 7);
        host.db.queue_query_result(serde_json::json!([]));

        let resp = handle_get_bracket(&host, &bracket_request(7, Some(player_auth(10)))).unwrap();
        assert_eq!(resp.status, 200);
        let m = resp.body.unwrap()["matches"][0].clone();
        assert_eq!(m["player_a"], 10);
        assert!(m["player_a_name"].is_null());
    }
}
