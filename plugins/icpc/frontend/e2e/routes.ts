// The ICPC plugin's API as the browser checks see it: `mockApi` answers with
// these whenever it serves the plugin.
import type { MockRoute } from '../../../../packages/web/e2e/api';
import { listedPage } from '../../../../packages/web/e2e/listed';
import type {
  ContestInfo,
  OnAir,
  ResolverView,
  Score,
  StandingsView,
} from '../src/contract.gen';

export const STANDINGS: MockRoute = [
  'GET',
  /^\/p\/icpc\/api\/plugins\/icpc\/contests\/1\/standings$/,
  (url, viewer) =>
    listedPage(
      {
        phase: 'during',
        live: true,
        frozen: false,
        frozen_since_ms: null,
        revealed: false,
        can_reveal: false,
        contestants_frozen_since_ms: null,
        tries_shown: false,
        penalty_minutes: 20,
        problem_labels: ['A', 'B', 'C'],
        // Whoever takes part in the contest may open its problems.
        problems:
          viewer === 'guest'
            ? null
            : [
                { id: 1, title: 'Warm Up' },
                { id: 2, title: 'Cold Down' },
                { id: 3, title: 'Long Way Home' },
              ],
        full_board: true,
        // Over the whole board: solved teams over teams that tried.
        problem_stats: {
          A: { solved: 1, attempted: 1 },
          B: { solved: 0, attempted: 1 },
          C: { solved: 0, attempted: 1 },
        },
        rows: [
          {
            rank: 1,
            user_id: 2,
            username: 'alice',
            display_name: 'Alice',
            solved: 1,
            penalty: 23,
            // A cell of every kind: first solve, attempts, frozen attempts.
            problems: {
              A: {
                attempts: 2,
                solved: true,
                time: 3,
                penalty: 23,
                first_solve: true,
              },
              B: { attempts: 3, solved: false },
              C: { attempts: 1, solved: false, pending: 2 },
            },
          },
        ],
      } satisfies StandingsView,
      url,
    ),
];

const team = (user_id: number, name: string) => ({
  user_id,
  username: name.toLowerCase(),
  display_name: name,
});

/** The score of one solve at `minute`, or of none. */
const score = (minute?: number, penalty = 0): Score => ({
  solved: minute === undefined ? 0 : 1,
  penalty,
  solve_minutes_latest_first: minute === undefined ? [] : [minute],
});

/**
 * A results presentation of three teams, as the server computes it: Carol
 * solves B inside the freeze and climbs past Bob, whose own frozen attempt
 * fails; Alice leads throughout.
 */
export const RESOLVER: MockRoute = [
  'GET',
  /^\/p\/icpc\/api\/plugins\/icpc\/contests\/1\/resolver$/,
  (): ResolverView => ({
    revealed: false,
    judging: false,
    frozen_since_ms: Date.parse('2026-06-01T13:00:00Z'),
    penalty_minutes: 20,
    problem_labels: ['A', 'B'],
    teams: [team(2, 'Alice'), team(3, 'Bob'), team(4, 'Carol')],
    initial: [
      {
        team: 0,
        score: score(30, 30),
        cells: [
          {
            attempts: 0,
            solved: true,
            time: 30,
            penalty: 30,
            first_solve: true,
          },
          null,
        ],
      },
      {
        team: 1,
        score: score(),
        cells: [
          { attempts: 1, solved: false },
          { attempts: 0, solved: false, pending: 1 },
        ],
      },
      {
        team: 2,
        score: score(),
        cells: [null, { attempts: 0, solved: false, pending: 2 }],
      },
    ],
    steps: [
      {
        kind: 'reveal',
        team: 2,
        problem: 1,
        from: 2,
        to: 1,
        cell: {
          attempts: 1,
          solved: true,
          time: 250,
          penalty: 270,
          first_solve: true,
        },
        score: score(250, 270),
      },
      {
        kind: 'reveal',
        team: 1,
        problem: 1,
        from: 2,
        to: 2,
        cell: { attempts: 1, solved: false },
        score: score(),
      },
      { kind: 'finalize', team: 1, position: 2, rank: 3 },
      { kind: 'finalize', team: 2, position: 1, rank: 2 },
      { kind: 'finalize', team: 0, position: 0, rank: 1 },
    ],
    ceremony: null,
  }),
];

/** The ceremony on air takes every presenter write. */
export const CEREMONY_WRITE: MockRoute = [
  'POST',
  /^\/p\/icpc\/api\/plugins\/icpc\/contests\/1\/ceremony$/,
  (): OnAir => ({
    ceremony: { presenter: 'presenter', seq: 1, spot: { at: 'start' } },
  }),
];

export const ROUTES: MockRoute[] = [
  [
    'GET',
    /^\/p\/icpc\/api\/plugins\/icpc\/contests\/1\/info$/,
    (): ContestInfo => ({
      penalty_minutes: 20,
      count_compile_error: false,
      show_test_details: false,
      freeze_minutes: 0,
    }),
  ],
  STANDINGS,
  RESOLVER,
  CEREMONY_WRITE,
];
