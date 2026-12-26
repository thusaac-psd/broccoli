// The Codelink qualifier plugin's API as the browser checks see it: `mockApi`
// answers with these whenever it serves the plugin.
import type { MockRoute } from '../../../../packages/web/e2e/api';
import { listedPage } from '../../../../packages/web/e2e/listed';
import type { ContestInfo, Standing, StandingsView } from '../src/contract.gen';

const RULES = {
  problem_count: 2,
  expected_problem_count: 2,
  slots_per_problem: 2,
  solves_to_qualify: 3,
  advancement_slots: 2,
  scoreboard_refresh_seconds: 15,
};

function standing(
  rank: number,
  user_id: number,
  username: string,
  score: number,
): Standing {
  return {
    rank,
    user_id,
    username,
    display_name: username[0].toUpperCase() + username.slice(1),
    credited: score,
    score,
    accepted: score,
    qualification_verdict: null,
    qualified_at_seconds: null,
    problems:
      score === 0
        ? {}
        : { 1: { status: 'credited', time_seconds: 60 * rank, slot: rank } },
  };
}

/** A running contest's standings: two places held, one contestant below. */
export const makeStandings = (
  overrides: Partial<StandingsView> = {},
): StandingsView => ({
  ...RULES,
  phase: 'during',
  advancement: null,
  ranking: 'points',
  qualified_count: 0,
  pending_submissions: 0,
  system_errors: 0,
  problems: [
    {
      problem_id: 1,
      label: 'A',
      points: 1,
      remaining: 0,
      awards: [
        {
          user_id: 2,
          username: 'alice',
          display_name: 'Alice',
          time_seconds: 60,
        },
        { user_id: 3, username: 'bob', display_name: 'Bob', time_seconds: 120 },
      ],
    },
    { problem_id: 2, label: 'B', points: 2, remaining: 2, awards: [] },
  ],
  rows: [
    standing(1, 2, 'alice', 1),
    standing(2, 3, 'bob', 1),
    standing(3, 4, 'carol', 0),
  ],
  ...overrides,
});

export const STANDINGS_PATH =
  /^\/p\/codelink-qualifier\/api\/plugins\/codelink-qualifier\/contests\/1\/standings$/;

export const ROUTES: MockRoute[] = [
  ['GET', STANDINGS_PATH, (url) => listedPage(makeStandings(), url)],
  [
    'GET',
    /^\/p\/codelink-qualifier\/api\/plugins\/codelink-qualifier\/contests\/1\/info$/,
    () => ({ ...RULES, phase: 'during' }) satisfies ContestInfo,
  ],
];
