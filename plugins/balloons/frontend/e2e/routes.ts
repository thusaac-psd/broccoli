// The balloons plugin's API as the browser checks see it: `mockApi` answers
// with these whenever it serves the plugin.
import { type MockRoute } from '../../../../packages/web/e2e/api';
import type { Board, Mine, Page, Summary, TeamCard } from '../src/contract.gen';

const BASE = '/p/balloons/api/plugins/balloons/contests/1';

/** The board of a running contest: nothing held, one balloon waiting. */
export const BOARD = {
  contest: { id: 1, title: 'Spring Training Contest 2026', now: 0 },
  settings: { enabled: true, hold_last_minutes: 0, hold_saved: true },
  problems: [
    {
      problem_id: 1,
      label: 'A',
      title: 'Sum of Two Integers',
      color: '#ff0000',
      color_name: 'Red',
    },
  ],
  rooms: [],
  counts: {
    waiting: 1,
    waiting_teams: 1,
    held: 0,
    mine: 0,
    fetch: 0,
    mine_revoked: 0,
    out: 0,
    delivered: 0,
  },
  hold_from: null,
  participant_count: 1,
  unseated_count: 0,
  unseated: [],
  roomless_count: 0,
  roomless: [],
} satisfies Board;

/** What the signed-in runner carries: nothing yet. */
export const MINE = {
  me: 1,
  mine: 0,
  mine_revoked: 0,
  pickup: [],
} satisfies Mine;

export const ROUTES: MockRoute[] = [
  ['GET', new RegExp(`^${BASE}/board$`), () => BOARD],
  ['GET', new RegExp(`^${BASE}/mine$`), () => MINE],
  // The Staff section counts the balloons waiting.
  [
    'GET',
    new RegExp(`^${BASE}/summary$`),
    () => ({ enabled: true, waiting: 3, mine: 0 }) satisfies Summary,
  ],
  // The queue tab's list of waiting teams.
  [
    'GET',
    new RegExp(`^${BASE}/teams$`),
    () =>
      ({
        data: [],
        pagination: { page: 1, per_page: 20, total: 0, total_pages: 0 },
      }) satisfies Page<TeamCard>,
  ],
];
