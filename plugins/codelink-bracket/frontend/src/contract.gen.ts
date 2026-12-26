// Written from the plugin's Rust types: change those, then run its tests with
// WRITE_PLUGIN_CONTRACT=1. The tests fail while the two differ.

/**
 * The wire name of an [`Adjudication`], as the HTTP views report it.
 */
export type AdjudicationReason = "stuck_judge" | "tiebreak_exhausted" | "setup_missing" | "contest_ended";

/**
 * The whole bracket. Before it is set up it has no player, stage or match.
 */
export type BracketView = {
  player_count: number;
  /**
   * Every player in seed order: seed 1 meets seed 2 in the first round,
   * seed 3 seed 4, and so on, before those matches exist too. Who plays
   * whom is structural, like the matches' players.
   */
  seeds: Array<SeedView>;
  third_place_enabled: boolean;
  total_matches: number;
  stages: Array<StageView>;
  matches: Array<MatchView>;
  /**
   * `None` if the server could not read the contest's times.
   */
  contest_end_ms: number | null;
  /**
   * Whether the contest is over for everyone, so its problems may be read
   * in it whatever the matches say (`crate::visibility`).
   */
  problems_open: boolean;
};

/**
 * Wire body for `POST /matches/{match_id}/force-decide`. `winner` absent
 * or `null` means "force expiry" (re-evaluate the match at the current
 * time); present means "award the match", which also resolves
 * adjudication.
 */
export type ForceDecideRequest = {
  winner: number | null;
};

export type ForceDecided = {
  state: PhaseName;
  winner: number | null;
};

/**
 * One opened 小局 as seen by the requesting viewer. Regular games give
 * each player their own problem from the opponent-chosen order; subsequent
 * tiebreak games give both players the same problem.
 */
export type GameView = {
  index: number;
  tiebreak: boolean;
  problem_a: number | null;
  problem_b: number | null;
  opened_at_ms: number;
  deadline_ms: number;
  base_deadline_ms: number;
  extra_time_used_ms: number;
  winner: number | null;
  decided: boolean;
};

export type MatchKind = "elimination" | "final" | "third_place";

/**
 * One match, as returned by `GET /bracket` and `GET /matches/{id}` --
 * every problem-id-bearing field has already been masked for the
 * requesting viewer (see `mask_problem`). Structural fields (who is
 * playing whom, the round, scores, phase, winner) are never masked: the
 * visibility rules are about PROBLEMS, not about bracket shape.
 */
export type MatchView = {
  /**
   * Set only on the viewer's own match while they have a problem to solve.
   */
  own_feedback?: PlayerFeedback;
  id: number;
  round: number;
  stage_count: number;
  kind: MatchKind;
  third_place_enabled: boolean;
  stage_start_at_ms: number | null;
  ordering_deadline_ms: number | null;
  next_game_at_ms: number | null;
  pos: number;
  player_a: number;
  player_b: number;
  /**
   * Display names for `player_a` / `player_b`, resolved in one batched
   * lookup per request (see [`attach_player_names`]). Who plays whom is
   * structural and public, like the ids themselves, so never masked.
   * `None` only if the lookup failed; the frontend falls back to the id.
   */
  player_a_name: string | null;
  player_b_name: string | null;
  group_a: Array<number | null>;
  group_b: Array<number | null>;
  order_a: Array<number | null> | null;
  order_b: Array<number | null> | null;
  tiebreak_problem: number | null;
  /**
   * The problems of this match the viewer may open now, by the same
   * [`mask_problem`] rule as the fields above: what the page shows and
   * keeps, so it never works the rule out for itself.
   */
  viewer_problem_ids: Array<number>;
  wins_to_advance: number;
  score_a: number;
  score_b: number;
  state: PhaseName;
  winner: number | null;
  /**
   * When the match was decided, `0` until then.
   */
  decided_at_ms: number;
  /**
   * [`MatchState::blocking_submission_id`]: set while the match waits
   * for a judge, and KEPT when that wait escalates to staff, so staff
   * know which submission to rejudge. `None` for anyone but staff: the
   * others can neither open nor rejudge it.
   */
  awaiting_submission_id: number | null;
  /**
   * Why the match needs staff, for staff only.
   */
  adjudication_reason: AdjudicationReason | null;
  /**
   * The last 小局's index, deadline and open time, taken from
   * `MatchState::xiaoju.last()`.
   *
   * All three are `None` only BEFORE the first 小局 opens, while
   * `xiaoju` is still empty. They are NOT cleared when the match is
   * decided: games are never removed from `xiaoju`, so a `Decided` or
   * `NeedsAdjudication` match keeps reporting its final 小局's now-past
   * deadline. **A consumer must therefore derive "is this match still
   * running" from `state`, never from the presence of these fields**, or
   * it would show a live countdown ticking against a stale deadline on a
   * finished match.
   *
   * Structural, like `state` -- not a problem id, so not masked. Both
   * players already know when their own 小局 ends, and a spectator is
   * entitled to the same clock, so there is nothing here to withhold.
   *
   * Present because a countdown MUST be driven by the server's deadline.
   * Without these the frontend can only guess, and a guessed clock that
   * reaches zero before the server has decided would announce a result
   * the server has not made -- in front of an audience. The frontend
   * deliberately renders "live timing unavailable" rather than
   * fabricating one, so these fields are what turn the countdown on.
   */
  current_xiaoju_index: number | null;
  current_xiaoju_deadline_ms: number | null;
  /**
   * When the last 小局 stops taking submissions: its deadline, or the
   * contest's end if that comes first ([`crate::clock::Clock::cutoff`]).
   * The clock a player sees runs to this.
   */
  current_game_cutoff_ms: number | null;
  current_xiaoju_opened_at_ms: number | null;
  current_game_base_deadline_ms: number | null;
  match_extra_time_seconds: number;
  /**
   * Settled balance; the current game's deadlines drive its live consumption.
   */
  extra_time_remaining_ms: number;
  /**
   * Every 小局 opened so far, in order - the per-game history staff and
   * spectators need (who won which game, on which problems, and when). A
   * game that has not opened is simply absent, and each problem id is
   * masked by the same [`mask_problem`] rule as the rest of this view, so
   * this adds no visibility that `order_a`/`order_b`/`tiebreak_problem`
   * do not already grant.
   */
  games: Array<GameView>;
  /**
   * While `Ordering`: when the match will start by itself (contest start
   * or the end of a player's break), or `None` while a ranking is still
   * missing. Always `None` once started. Structural, never masked.
   */
  starts_at_ms: number | null;
};

/**
 * Wire body for `POST /contests/{contest_id}/matches/{match_id}/order`.
 */
export type OrderRequest = {
  order: Array<number>;
};

/**
 * The wire name of a match's phase, as the HTTP views report it. A playing
 * match is reported as `in_progress` or `tiebreak` by its open game.
 */
export type PhaseName = "ordering" | "preparing" | "intermission" | "in_progress" | "tiebreak" | "awaiting_judge" | "decided" | "needs_adjudication";

export type PlayerFeedback = {
  penalty_count: number;
  delay_seconds: number;
  pending_submission_id: number | null;
  effective_at_us: number | null;
};

/**
 * The rankings the match holds now, unmasked: `None` is one nobody sent yet.
 */
export type Rankings = {
  order_a: Array<number> | null;
  order_b: Array<number> | null;
};

/**
 * One round's problem split: two equally sized groups (one per player of a match),
 * plus an ORDERED list of 附加赛 (tiebreak) problems.
 *
 * `tiebreak` is a list, not a single problem, because a scoreless 附加赛
 * repeats with a NEW problem rather than the same one again: "附加赛中，
 * 双方将面对相同的题目，并根据该局的比赛结果决出最终胜者" says nothing
 * about a scoreless outcome, and the design decision taken is to advance to
 * the next tiebreak problem in this list rather than replay the same one.
 */
export type RoundDef = {
  group_a: Array<number>;
  group_b: Array<number>;
  tiebreak: Array<number>;
  /**
   * First to this many regular-game wins (FT). Group length is the game
   * cap (BO). Omission uses a majority of the configured regular games.
   */
  wins_to_advance: number | null;
  /**
   * UTC time at which the whole stage starts its 180-second ordering phase.
   * Without one, the stage opens once the previous stage and its break are
   * complete, and each match starts once both rankings arrive.
   */
  start_at_ms: number | null;
  post_order_wait_seconds: number | null;
  game_break_seconds: number | null;
  match_extra_time_seconds: number | null;
  xiaoju_seconds: number;
  tiebreak_seconds: number;
  /**
   * Wait after the last match of the preceding stage. Zero in round one.
   */
  break_before_seconds: number;
};

/**
 * A player of the bracket, in [`BracketView::seeds`].
 */
export type SeedView = {
  user_id: number;
  /**
   * As [`MatchView`]'s player names: `None` only if the lookup failed.
   */
  name: string | null;
};

/**
 * Bracket seeding and stage rules, stored under [`crate::storage::setup_key`].
 * Unopened stages remain editable after the bracket begins.
 */
export type Setup = {
  rounds: Array<RoundDef>;
  seeds: Array<number>;
  /**
   * Optional bronze match, played alongside the final using the final
   * stage's timing and BO/FT settings, with its own problem groups.
   */
  third_place: ThirdPlaceConfig | null;
  /**
   * Prefix of stages whose rules are frozen, including interrupted openings.
   */
  opened_rounds: number;
  stage_clocks: {
    [key in number]: StageClock
  };
  /**
   * Shared by both players across this match's regular games only.
   */
  match_extra_time_seconds: number;
  /**
   * Score penalty added to subsequent submissions for each WA/TLE/MLE/RE
   * in a regular game, without shortening the submission window or spending
   * extra time. Tiebreaks never apply penalties. Zero disables penalties.
   */
  penalty_seconds: number;
  /**
   * How long a match may sit in `Phase::AwaitingJudge` (blocked on an
   * in-flight submission past its 小局 deadline) before escalating to
   * `Phase::NeedsAdjudication` for staff.
   */
  escalation_grace_seconds: number;
};

/**
 * Wire body for `POST /contests/{contest_id}/setup`.
 */
export type SetupRequest = {
  rounds: Array<RoundDef>;
  third_place: ThirdPlaceConfig | null;
  match_extra_time_seconds: number;
  penalty_seconds: number;
  /**
   * Optional: a request that omits this falls back to
   * [`crate::model::default_escalation_grace_seconds`].
   */
  escalation_grace_seconds: number;
  seeds: Array<number>;
};

export type SetupSaved = {
  ok: boolean;
};

/**
 * The setup as staff edit it, with the window its stages must start in.
 */
export type SetupView = {
  /**
   * `None` until the bracket is set up.
   */
  setup: Setup | null;
  started: boolean;
  /**
   * `None`, like the end, if the server could not read the contest's times.
   */
  contest_start_ms: number | null;
  contest_end_ms: number | null;
};

export type StageClock = {
  start_at_ms: number;
  ordering_deadline_ms: number;
  starts_at_ms: number;
  awaiting_reschedule: boolean;
};

/**
 * Where a stage is, as the schedule shows it.
 */
export type StagePhase = "scheduled" | "awaiting_reschedule" | "ordering" | "preparing" | "playing" | "complete";

export type StageView = {
  round: number;
  phase: StagePhase;
  start_at_ms: number | null;
  ordering_deadline_ms: number | null;
  starts_at_ms: number | null;
  match_count: number;
  decided_count: number;
};

export type Started = {
  state: PhaseName;
};

export type ThirdPlaceConfig = {
  "mode": "shared"
} | {
  "mode": "custom"
} & ThirdPlaceProblems;

export type ThirdPlaceProblems = {
  group_a: Array<number>;
  group_b: Array<number>;
  tiebreak: Array<number>;
};

/** What each route answers with, and the body it reads. */
export interface Routes {
  'POST /api/plugins/codelink-bracket/contests/{contest_id}/setup': {
    answer: SetupSaved;
    body: SetupRequest;
  };
  'POST /api/plugins/codelink-bracket/contests/{contest_id}/matches/{match_id}/order': {
    answer: Rankings;
    body: OrderRequest;
  };
  'POST /api/plugins/codelink-bracket/contests/{contest_id}/matches/{match_id}/start': {
    answer: Started;
  };
  'POST /api/plugins/codelink-bracket/contests/{contest_id}/matches/{match_id}/force-decide': {
    answer: ForceDecided;
    body: ForceDecideRequest;
  };
  'GET /api/plugins/codelink-bracket/contests/{contest_id}/bracket': {
    answer: BracketView;
  };
  'GET /api/plugins/codelink-bracket/contests/{contest_id}/matches/{match_id}': {
    answer: MatchView;
  };
  'GET /api/plugins/codelink-bracket/contests/{contest_id}/setup': {
    answer: SetupView;
  };
}
