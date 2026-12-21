import assert from 'node:assert/strict';
import { test } from 'node:test';

import { steady } from './steady.ts';

const board = (rows: { user_id: number; score: number }[]) => ({
  problems: [{ id: 1, label: 'A' }],
  rows,
});

test('a board read again unchanged is the board already drawn', () => {
  const before = board([
    { user_id: 1, score: 3 },
    { user_id: 2, score: 1 },
  ]);
  const again = structuredClone(before);
  assert.equal(steady(before, again), before);
});

test('a changed board keeps every row and part that did not change', () => {
  const before = board([
    { user_id: 1, score: 3 },
    { user_id: 2, score: 1 },
  ]);
  const after = board([
    { user_id: 2, score: 4 },
    { user_id: 1, score: 3 },
  ]);
  const got = steady(before, after);
  assert.notEqual(got, before);
  assert.deepEqual(got, after);
  assert.equal(got.rows[1], before.rows[0]);
  assert.notEqual(got.rows[0], before.rows[1]);
  assert.equal(got.problems, before.problems);
});

test('with nothing drawn yet, the board read is the board', () => {
  const after = board([{ user_id: 1, score: 3 }]);
  assert.equal(steady(null, after), after);
});
