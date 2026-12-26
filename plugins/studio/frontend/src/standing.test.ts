import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { BoardRow } from './feed/types.ts';
import {
  figuresOf,
  gapTo,
  hasResult,
  hidesTotals,
  isScored,
  placeOf,
  podium,
  standingOf,
} from './standing.ts';

const row = (extra: Partial<BoardRow>): BoardRow => ({
  user_id: 1,
  username: 't',
  display_name: 'T',
  cells: [],
  ...extra,
});

test('a problems board measures a gap in problems, then in minutes', () => {
  assert.deepEqual(
    gapTo(row({ solved: 3, penalty_minutes: 400 }), row({ solved: 5 }), false),
    { by: 'problems', count: 2 },
  );
  assert.deepEqual(
    gapTo(
      row({ solved: 5, penalty_minutes: 420 }),
      row({ solved: 5, penalty_minutes: 400 }),
      false,
    ),
    { by: 'minutes', count: 20 },
  );
});

test('a scored board measures a gap in points, never in problems or minutes', () => {
  const board = {
    held_back: false,
    full: true,
    problems: [],
    rows: [row({ score: 250 }), row({ score: 175.5 })],
  };
  assert.equal(isScored(board), true);
  assert.deepEqual(gapTo(board.rows[1]!, board.rows[0]!, true), {
    by: 'points',
    count: 74.5,
  });
  assert.equal(isScored({ ...board, rows: [row({ solved: 1 })] }), false);
  assert.equal(hidesTotals(board), false);
});

test('a scored board that hides its totals is still a scored one', () => {
  const board = {
    held_back: false,
    full: true,
    problem_results_hidden: true,
    problems: [{ id: 1, label: 'A', max_score: 100 }],
    rows: [row({})],
  };
  assert.equal(isScored(board), true);
  assert.equal(hidesTotals(board), true);
  // One with no team yet hides nothing.
  assert.equal(hidesTotals({ ...board, rows: [] }), false);
});

const places = (rows: Partial<BoardRow>[]) =>
  rows.map((extra) => podium(row(extra)));

test('before the start every team is level at zero and none is on the podium', () => {
  assert.deepEqual(
    places(Array.from({ length: 213 }, () => ({ rank: 1, solved: 0 }))),
    Array.from({ length: 213 }, () => undefined),
  );
  assert.equal(podium(row({ rank: 1 })), undefined);
});

test('a six-way tie for first puts all six on the top step and no one below', () => {
  assert.deepEqual(
    places([
      ...Array.from({ length: 6 }, () => ({ rank: 1, solved: 11 })),
      { rank: 7, solved: 10 },
    ]),
    [1, 1, 1, 1, 1, 1, undefined],
  );
});

test('with fewer than three scoring teams, the level rest stay off the podium', () => {
  assert.deepEqual(
    places([
      { rank: 1, solved: 2 },
      { rank: 2, solved: 1 },
      { rank: 3, solved: 0 },
      { rank: 3, solved: 0 },
    ]),
    [1, 2, undefined, undefined],
  );
});

test('a tie for third keeps every team that shares it', () => {
  assert.deepEqual(
    places([
      { rank: 1, solved: 5 },
      { rank: 2, solved: 4 },
      { rank: 3, solved: 3 },
      { rank: 3, solved: 3 },
      { rank: 5, solved: 2 },
    ]),
    [1, 2, 3, 3, undefined],
  );
});

test('a scored board needs points to stand on the podium', () => {
  assert.deepEqual(
    places([
      { rank: 1, score: 170 },
      { rank: 2, score: 0 },
    ]),
    [1, undefined],
  );
});

test('a team without a result has no place and no figures', () => {
  const level = row({ rank: 1, solved: 0, penalty_minutes: 0 });
  assert.equal(hasResult(level), false);
  assert.equal(placeOf(level), undefined);
  assert.deepEqual(figuresOf(level), {});
  const solved = row({ rank: 4, solved: 2, penalty_minutes: 61 });
  assert.equal(placeOf(solved), 4);
  assert.deepEqual(figuresOf(solved), {
    solved: 2,
    penalty: 61,
    score: undefined,
  });
  const scored = row({ rank: 2, score: 35 });
  assert.equal(placeOf(scored), 2);
  assert.equal(figuresOf(scored).score, 35);
});

test('a final rank shows as final; before it, where the row stands so far', () => {
  assert.deepEqual(standingOf(row({ solved: 4, rank: 3, position: 3 })), {
    place: 3,
    final: true,
  });
  assert.deepEqual(standingOf(row({ solved: 4, position: 5 })), {
    place: 5,
    final: false,
  });
  // Scored contests stand the same way.
  assert.deepEqual(standingOf(row({ score: 250, position: 2 })), {
    place: 2,
    final: false,
  });
});

test('a row with no result, disqualified, or carrying no position shows no number', () => {
  assert.equal(standingOf(row({ solved: 0, position: 9 })), undefined);
  assert.equal(
    standingOf(row({ solved: 2, position: 4, disqualified: true })),
    undefined,
  );
  // A live board's row with a result but no rank is not guessed at.
  assert.equal(standingOf(row({ solved: 2 })), undefined);
});
