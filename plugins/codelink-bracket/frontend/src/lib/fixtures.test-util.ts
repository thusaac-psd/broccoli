// Builders of the bracket's answers for the tests and browser checks. Not
// imported by app code.

import type { BracketResponse, GameView, MatchView } from '../types.ts';

export function makeMatch(overrides: Partial<MatchView> = {}): MatchView {
  return {
    id: 0,
    round: 1,
    stage_count: 4,
    kind: 'elimination',
    third_place_enabled: false,
    stage_start_at_ms: null,
    ordering_deadline_ms: null,
    next_game_at_ms: null,
    pos: 0,
    player_a: 10,
    player_b: 20,
    player_a_name: 'alice',
    player_b_name: 'bob',
    group_a: [101, 102, 103],
    group_b: [201, 202, 203],
    order_a: null,
    order_b: null,
    tiebreak_problem: null,
    viewer_problem_ids: [],
    wins_to_advance: 2,
    score_a: 0,
    score_b: 0,
    state: 'ordering',
    winner: null,
    decided_at_ms: 0,
    awaiting_submission_id: null,
    adjudication_reason: null,
    current_xiaoju_index: null,
    current_xiaoju_deadline_ms: null,
    current_game_cutoff_ms: null,
    current_xiaoju_opened_at_ms: null,
    current_game_base_deadline_ms: null,
    match_extra_time_seconds: 0,
    extra_time_remaining_ms: 0,
    games: [],
    starts_at_ms: null,
    ...overrides,
  };
}

export function makeGame(overrides: Partial<GameView> = {}): GameView {
  return {
    index: 0,
    tiebreak: false,
    problem_a: null,
    problem_b: null,
    opened_at_ms: 0,
    deadline_ms: 0,
    base_deadline_ms: 0,
    extra_time_used_ms: 0,
    winner: null,
    decided: false,
    ...overrides,
  };
}

/** A bracket of two players per match in `matches`; by default, none set up. */
export function makeBracket(matches: MatchView[] = []): BracketResponse {
  return {
    player_count: matches.length * 2,
    seeds: [],
    third_place_enabled: false,
    total_matches: matches.length,
    stages: [],
    matches,
    contest_end_ms: null,
    problems_open: false,
  };
}
