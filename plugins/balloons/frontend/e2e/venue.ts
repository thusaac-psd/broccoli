// A contest mid-round for the browser checks: a runner with balloons in hand,
// a desk with some out and some delivered, and one to fetch back.
import {
  type MockOptions,
  type MockRoute,
  NOW,
} from '../../../../packages/web/e2e/api';
import type {
  Balloon,
  Board,
  Line,
  Mine,
  Moved,
  Page,
  Problem,
  Team,
  TeamCard,
} from '../src/contract.gen';
import { BOARD } from './routes';

const BASE = '/p/balloons/api/plugins/balloons/contests/1';

/** `minutes` before the page's now, epoch seconds. */
export const ago = (minutes: number) => NOW / 1000 - minutes * 60;

export const PROBLEMS: Problem[] = [
  ['A', 'Sum of Two Integers', '#43a047'],
  ['B', 'Shortest Path on a Grid', '#6d4c41'],
  ['C', 'Matrix', '#fdd835'],
  ['D', 'Lanterns', '#1e88e5'],
].map(([label, title, color], i) => ({
  problem_id: i + 1,
  label: label!,
  title: title!,
  color: color!,
  color_name: null,
}));

export const team = (
  n: number,
  room: string | null,
  seat: string | null,
  display_name = `Team ${n}`,
): Team => ({ username: `team${n}`, display_name, room, seat });

export const balloon = (
  user_id: number,
  problem_id: number,
  extra: Partial<Balloon> = {},
): Balloon => ({
  user_id,
  problem_id,
  state: 'waiting',
  solved_at: ago(6),
  first_solve: false,
  runner_id: null,
  runner_name: null,
  claimed_at: null,
  delivered_at: null,
  ...extra,
});

export const card = (
  user_id: number,
  seated: Team,
  balloons: Balloon[],
  has: number[] = [],
): TeamCard => ({
  user_id,
  team: seated,
  balloons,
  oldest: balloons[0]?.solved_at ?? null,
  has,
});

export function pageOf<T>(data: T[]): Page<T> {
  return {
    data,
    pagination: { page: 1, per_page: 20, total: data.length, total_pages: 1 },
  };
}

export interface Venue {
  board: Board;
  mine: Mine;
  queue: TeamCard[];
  carried: TeamCard[];
  out: Line[];
  fetch: Line[];
  delivered: Line[];
  /** What each move answers with, by its route's last part. */
  moved: Record<string, Moved>;
}

const ann = { runner_id: 8, runner_name: 'Ann' };

export const VENUE: Venue = {
  board: {
    ...BOARD,
    problems: PROBLEMS,
    rooms: ['Hall A', 'Computer Centre, Second Floor'],
    counts: {
      ...BOARD.counts,
      waiting: 3,
      waiting_teams: 2,
      fetch: 3,
      out: 2,
      delivered: 1,
    },
    participant_count: 40,
    roomless_count: 2,
    roomless: ['Team 21', 'Team 22'],
  },
  mine: {
    me: 1,
    mine: 2,
    mine_revoked: 0,
    pickup: [
      { problem_id: 1, count: 1 },
      { problem_id: 2, count: 1 },
    ],
  },
  queue: [
    card(
      7,
      team(7, 'Computer Centre, Second Floor', '2F-ROW10-07'),
      [balloon(7, 1, { first_solve: true }), balloon(7, 2)],
      [4],
    ),
    card(8, team(8, 'Hall A', 'A2'), [balloon(8, 3, { solved_at: ago(2) })]),
  ],
  carried: [
    card(9, team(9, 'Hall A', 'A11', 'Accepted on First Try'), [
      balloon(9, 1, { state: 'claimed', runner_id: 1, runner_name: 'Admin' }),
      balloon(9, 2, { state: 'claimed', runner_id: 1, runner_name: 'Admin' }),
    ]),
  ],
  out: [
    {
      ...balloon(10, 1, {
        state: 'claimed',
        first_solve: true,
        claimed_at: ago(3),
        ...ann,
      }),
      team: team(10, 'Hall A', 'A3'),
      reason: null,
      removed_problem: null,
    },
  ],
  fetch: [
    {
      ...balloon(11, 2, {
        state: 'revoked',
        solved_at: null,
        claimed_at: ago(9),
        delivered_at: ago(7),
        ...ann,
      }),
      team: team(11, 'Hall A', 'A4'),
      reason: 'solve_gone',
      removed_problem: null,
    },
    {
      ...balloon(14, 1, {
        state: 'revoked',
        solved_at: null,
        claimed_at: ago(9),
        delivered_at: ago(8),
        ...ann,
      }),
      team: team(14, 'Hall A', 'A7'),
      reason: 'team_disqualified',
      removed_problem: null,
    },
    {
      ...balloon(13, 99, {
        state: 'revoked',
        solved_at: null,
        claimed_at: ago(9),
        ...ann,
      }),
      team: team(13, 'Hall A', 'A6'),
      reason: 'problem_removed',
      removed_problem: {
        problem_id: 99,
        label: '',
        title: 'Withdrawn Problem',
        color: '#8e24aa',
        color_name: null,
      },
    },
  ],
  delivered: [
    {
      ...balloon(12, 2, {
        state: 'delivered',
        first_solve: true,
        claimed_at: ago(9),
        delivered_at: ago(7),
        ...ann,
      }),
      team: team(12, 'Hall A', 'A5'),
      reason: null,
      removed_problem: null,
    },
  ],
  moved: {
    release: {
      items: [1, 2].map((problem_id) => ({
        user_id: 9,
        problem_id,
        state: null,
        runner_id: null,
        runner_name: null,
      })),
    },
    claim: {
      items: [1, 2].map((problem_id) => ({
        user_id: 9,
        problem_id,
        state: 'claimed',
        runner_id: 1,
        runner_name: 'Admin',
      })),
    },
    undeliver: {
      items: [{ user_id: 12, problem_id: 2, state: 'claimed', ...ann }],
    },
  },
};

/** What `mockApi` serves the balloons page of `venue` with. */
export function serving(venue: Partial<Venue> = {}): MockOptions {
  const v: Venue = { ...VENUE, ...venue };
  const get = (path: string, answer: (url: URL) => unknown): MockRoute => [
    'GET',
    new RegExp(`^${BASE}/${path}$`),
    answer,
  ];
  return {
    plugins: ['balloons'],
    pluginRoutes: [
      get('board', () => v.board),
      get('mine', () => v.mine),
      get('teams', (url) =>
        pageOf(url.searchParams.get('view') === 'mine' ? v.carried : v.queue),
      ),
      get('balloons', (url) => {
        const view = url.searchParams.get('view');
        return pageOf(
          view === 'fetch'
            ? v.fetch
            : view === 'delivered'
              ? v.delivered
              : v.out,
        );
      }),
      ...Object.entries(v.moved).map(
        ([move, answer]): MockRoute => [
          'POST',
          new RegExp(`^${BASE}/${move}$`),
          () => answer,
        ],
      ),
    ],
  };
}
