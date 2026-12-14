import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { BoardRow } from './feed/types.ts';
import { gapTo, isScored } from './standing.ts';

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
});
