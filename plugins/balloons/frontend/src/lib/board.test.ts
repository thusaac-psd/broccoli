// The runner page's list logic: what a tap shows before the server answers,
// how urgent a wait reads, and which balloons another runner got to first.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { Balloon, Line, Page, Problem, TeamCard } from '../types.ts';
import {
  colorClashes,
  dropItems,
  minutesSince,
  missedOutcomes,
  waitTone,
  withMine,
} from './board.ts';
import { contestIdOf } from './contest-route.ts';
import { isLight, paletteKey } from './palette.ts';

const problem = (problem_id: number, label: string, color: string | null) =>
  ({
    problem_id,
    label,
    title: `Problem ${label}`,
    color,
    color_name: null,
  }) satisfies Problem;

const balloon = (
  user_id: number,
  problem_id: number,
  extra: Partial<Balloon> = {},
): Balloon => ({
  user_id,
  problem_id,
  state: 'waiting',
  solved_at: 100,
  first_solve: false,
  runner_id: null,
  runner_name: null,
  claimed_at: null,
  delivered_at: null,
  ...extra,
});

const card = (user_id: number, problems: number[]): TeamCard => ({
  user_id,
  team: null,
  balloons: problems.map((p) => balloon(user_id, p)),
  oldest: 100,
  has: [],
});

function page<T>(data: T[], total = data.length): Page<T> {
  return {
    data,
    pagination: { page: 1, per_page: 20, total, total_pages: 1 },
  };
}

test('a tap takes the balloons off a card, and the card once it is empty', () => {
  const before = page([card(1, [1, 2]), card(2, [1])], 30);
  const after = dropItems(before, [
    { user_id: 1, problem_id: 2 },
    { user_id: 2, problem_id: 1 },
  ]);
  assert.deepEqual(
    after.data.map((c) => [c.user_id, c.balloons.map((b) => b.problem_id)]),
    [[1, [1]]],
  );
  assert.equal(after.pagination.total, 29, 'one card left the list');
  assert.equal(dropItems(before, []), before);
  assert.equal(
    dropItems(before, [{ user_id: 5, problem_id: 1 }]),
    before,
    'a balloon not on the page changes nothing',
  );
});

test('a tap takes a line off the desk list', () => {
  const line = (user_id: number): Line => ({
    ...balloon(user_id, 1),
    team: null,
  });
  const after = dropItems(page([line(1), line(2)]), [
    { user_id: 1, problem_id: 1 },
  ]);
  assert.deepEqual(
    after.data.map((l) => l.user_id),
    [2],
  );
  assert.equal(after.pagination.total, 1);
});

test('a wait turns amber at 5 minutes and red at 10', () => {
  assert.equal(minutesSince(null, 1000), 0);
  assert.equal(minutesSince(1000, 900), 0, 'a clock ahead is no wait');
  assert.equal(minutesSince(0, 299), 4);
  assert.equal(waitTone(4), 'ok');
  assert.equal(waitTone(5), 'warn');
  assert.equal(waitTone(10), 'late');
});

test('problems sharing a color are flagged, whatever its case', () => {
  const clashes = colorClashes([
    problem(1, 'A', '#E53935'),
    problem(2, 'B', '#e53935'),
    problem(3, 'C', '#1e88e5'),
    problem(4, 'D', null),
  ]);
  assert.deepEqual(
    clashes.map((g) => g.map((p) => p.label)),
    [['A', 'B']],
  );
});

test('a claim another runner won is reported as missed', () => {
  const missed = missedOutcomes(
    'claim',
    [
      {
        user_id: 1,
        problem_id: 1,
        state: 'claimed',
        runner_id: 9,
        runner_name: 'me',
      },
      {
        user_id: 2,
        problem_id: 1,
        state: 'claimed',
        runner_id: 4,
        runner_name: 'Ann',
      },
    ],
    9,
  );
  assert.deepEqual(
    missed.map((o) => o.runner_name),
    ['Ann'],
  );
});

test('the contest id comes from the page path', () => {
  assert.equal(contestIdOf('/contests/12/balloons'), 12);
  assert.equal(contestIdOf('/contests/12'), 12);
  assert.equal(contestIdOf('/contests/abc/balloons'), null);
  assert.equal(contestIdOf('/print-queue'), null);
});

test('palette colors are named, and light ones get an outline', () => {
  assert.equal(paletteKey('#E53935'), 'balloons.color.red');
  assert.equal(paletteKey('#123456'), null);
  assert.equal(isLight('#ffffff'), true);
  assert.equal(isLight('#fdd835'), true);
  assert.equal(isLight('#212121'), false);
  assert.equal(isLight('#1e88e5'), false);
});

test('undoing a delivery made by another runner is not reported as missed', () => {
  const missed = missedOutcomes(
    'undeliver',
    [
      {
        user_id: 1,
        problem_id: 1,
        state: 'claimed',
        runner_id: 4,
        runner_name: 'Ann',
      },
      {
        user_id: 2,
        problem_id: 1,
        state: null,
        runner_id: null,
        runner_name: null,
      },
    ],
    9,
  );
  assert.deepEqual(
    missed.map((o) => o.user_id),
    [2],
  );
});

test('the shared board takes what the caller carries from their own read', () => {
  const counts = {
    waiting: 2,
    waiting_teams: 2,
    held: 0,
    mine: 0,
    fetch: 3,
    mine_revoked: 0,
    out: 5,
    delivered: 1,
  };
  const board = withMine(
    {
      contest: { id: 1, title: 'Final', now: 0 },
      settings: { enabled: true, hold_last_minutes: 0 },
      problems: [problem(1, 'A', '#ff0000')],
      rooms: [],
      counts,
      hold_from: null,
      participant_count: 4,
      unseated_count: 0,
      unseated: [],
    },
    { me: 9, mine: 2, mine_revoked: 1, pickup: [{ problem_id: 1, count: 2 }] },
  );
  assert.equal(board.me, 9);
  assert.deepEqual(board.pickup, [{ problem_id: 1, count: 2 }]);
  // Out and fetch already count the caller's balloons with everyone's.
  assert.deepEqual(board.counts, { ...counts, mine: 2, mine_revoked: 1 });
});
