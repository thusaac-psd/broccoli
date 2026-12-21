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

test('a read handed over again in a board built afresh is compared without writing out its rows', () => {
  const rows = Array.from({ length: 50 }, (_, i) => ({
    user_id: i,
    score: i,
  }));
  const first = steady(null, board(rows));
  const read = structuredClone(board(rows));
  const drawn = steady(first, read);
  assert.equal(drawn, first);
  const write = JSON.stringify;
  let written = 0;
  JSON.stringify = ((...args: Parameters<typeof write>) => {
    written += 1;
    return write(...args);
  }) as typeof write;
  try {
    // The same rows, wrapped in a new board as a scene builds it each draw.
    assert.equal(steady(drawn, { ...read }), first);
  } finally {
    JSON.stringify = write;
  }
  assert.ok(written < 10, `wrote ${written} parts out`);
});
