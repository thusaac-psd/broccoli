// The runner page's queue logic: what each card holds, the order runners
// walk it in, and what a tap shows before and after the server answers.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { Balloon, Board, Problem } from '../types.ts';
import {
  applyOutcomes,
  byRoom,
  colorClashes,
  compareSeats,
  expectedOutcomes,
  matchesCard,
  missedOutcomes,
  pickupList,
  teamCards,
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

function board(active: Balloon[], extra: Partial<Board> = {}): Board {
  return {
    contest: { id: 1, title: 'R', start_time: 0, end_time: 1000, now: 500 },
    settings: { enabled: true, hold_last_minutes: 0 },
    problems: [problem(1, 'A', '#e53935'), problem(2, 'B', '#1e88e5')],
    active,
    recent_delivered: [],
    delivered_count: 0,
    delivered_by_team: {},
    teams: {
      '1': { username: 't1', display_name: 'One', room: 'Hall B', seat: 'B10' },
      '2': { username: 't2', display_name: 'Two', room: 'Hall B', seat: 'B2' },
      '3': {
        username: 't3',
        display_name: 'Three',
        room: 'Hall A',
        seat: 'A1',
      },
    },
    unseated_count: 0,
    unseated: [],
    participant_count: 3,
    me: 9,
    ...extra,
  };
}

test('seats sort by number, not by text, and a missing seat goes last', () => {
  const seats = ['B10', null, 'B2', 'A1'];
  assert.deepEqual([...seats].sort(compareSeats), ['A1', 'B2', 'B10', null]);
});

test("one card carries all of a team's balloons, in problem order", () => {
  const b = board([
    balloon(1, 2, { solved_at: 300 }),
    balloon(1, 1, { solved_at: 200 }),
  ]);
  const [card] = teamCards(b, (x) => x.state === 'waiting', 'oldest');
  assert.equal(card.balloons.length, 2);
  assert.deepEqual(
    card.balloons.map((x) => x.problem_id),
    [1, 2],
  );
  assert.equal(card.oldest, 200);
});

test('the queue serves the longest wait first; a runner walks by room and seat', () => {
  const b = board([
    balloon(1, 1, { solved_at: 100 }),
    balloon(2, 1, { solved_at: 300 }),
    balloon(3, 1, { solved_at: 200 }),
  ]);
  const queue = teamCards(b, () => true, 'oldest').map((c) => c.userId);
  assert.deepEqual(queue, [1, 3, 2]);
  const walk = teamCards(b, () => true, 'seat').map((c) => c.userId);
  assert.deepEqual(walk, [3, 2, 1], 'Hall A first, then B2 before B10');
  assert.deepEqual(
    byRoom(teamCards(b, () => true, 'seat')).map((g) => g.room),
    ['Hall A', 'Hall B'],
  );
});

test('a runner finds a team by seat, name or username, whatever the case', () => {
  const cards = teamCards(
    board([balloon(1, 1), balloon(2, 1), balloon(3, 1)]),
    () => true,
    'seat',
  );
  const found = (q: string) =>
    cards.filter((c) => matchesCard(c, q)).map((c) => c.userId);
  assert.deepEqual(found('b1'), [1], 'B10 by its seat');
  assert.deepEqual(found('THREE'), [3]);
  assert.deepEqual(found('t2'), [2], 'by username');
  assert.deepEqual(found('  '), [3, 2, 1], 'a blank query keeps every card');
});

test('the desk list counts each color a runner fetches', () => {
  const b = board([]);
  const list = pickupList(
    [balloon(1, 2), balloon(2, 2), balloon(3, 1)],
    b.problems,
  );
  assert.deepEqual(
    list.map(({ problem: p, count }) => [p.label, count]),
    [
      ['A', 1],
      ['B', 2],
    ],
  );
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

test('a delivery leaves the queue and counts toward the team; undo brings it back', () => {
  const before = board([balloon(1, 1, { state: 'claimed', runner_id: 9 })]);
  const delivered = applyOutcomes(
    before,
    [
      {
        user_id: 1,
        problem_id: 1,
        state: 'delivered',
        runner_id: 9,
        runner_name: 'me',
      },
    ],
    600,
  );
  assert.equal(delivered.active.length, 0);
  assert.equal(delivered.recent_delivered[0].delivered_at, 600);
  assert.deepEqual(delivered.delivered_by_team['1'], [1]);
  assert.equal(delivered.delivered_count, 1);

  const undone = applyOutcomes(
    delivered,
    [
      {
        user_id: 1,
        problem_id: 1,
        state: 'claimed',
        runner_id: 9,
        runner_name: 'me',
      },
    ],
    610,
  );
  assert.equal(undone.active[0].state, 'claimed');
  assert.equal(undone.recent_delivered.length, 0);
  assert.deepEqual(undone.delivered_by_team['1'], []);
  assert.equal(undone.delivered_count, 0);
});

test('a revoked balloon a runner fetched back is gone', () => {
  const b = board([
    balloon(1, 1, { state: 'revoked', solved_at: null, runner_id: 4 }),
  ]);
  const after = applyOutcomes(
    b,
    [
      {
        user_id: 1,
        problem_id: 1,
        state: null,
        runner_id: null,
        runner_name: null,
      },
    ],
    600,
  );
  assert.equal(after.active.length, 0);
});

test('a tap shows only the moves the balloon allows', () => {
  const b = board([
    balloon(1, 1),
    balloon(2, 1, { state: 'held' }),
    balloon(3, 1, { state: 'claimed', runner_id: 4 }),
  ]);
  const me = { id: 9, name: 'me' };
  const items = [1, 2, 3].map((user_id) => ({ user_id, problem_id: 1 }));
  assert.deepEqual(
    expectedOutcomes(b, 'claim', items, me).map((o) => o.user_id),
    [1],
    'a held or taken balloon cannot be claimed',
  );
  assert.deepEqual(
    expectedOutcomes(b, 'deliver', items, me).map((o) => o.user_id),
    [1, 3],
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
