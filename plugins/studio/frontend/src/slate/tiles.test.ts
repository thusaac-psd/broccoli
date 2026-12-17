import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { BoardFeed } from '../feed/types.ts';
import { cellLook, legendOf, pageAt, tileFigure, tileGrid } from './tiles.ts';

test('the standings template fits three columns of eight tiles', () => {
  assert.deepEqual(tileGrid(1728, 976), { cols: 3, rows: 8 });
  // A narrow block still draws one tile.
  assert.deepEqual(tileGrid(200, 100), { cols: 1, rows: 1 });
});

test('the first page shows twice as long, then each page in turn', () => {
  const at = (seconds: number, hold = 2) =>
    pageAt(seconds * 1000, 213, 24, 8, hold).page;
  // 9 pages: the first for 16 s, then 8 s each, a 80 s cycle.
  assert.equal(pageAt(0, 213, 24, 8, 2).pages, 9);
  assert.equal(at(0), 0);
  assert.equal(at(15.9), 0);
  assert.equal(at(16), 1);
  assert.equal(at(79.9), 8);
  assert.equal(at(80), 0);
  // Held once, every page shows as long.
  assert.equal(at(8, 1), 1);
  // A board that fits one page never turns.
  assert.deepEqual(pageAt(123_456, 20, 24, 8, 2), { page: 0, pages: 1 });
});

const board = (over: Partial<BoardFeed> = {}): BoardFeed => ({
  held_back: false,
  full: true,
  problems: [
    { id: 1, label: 'A' },
    { id: 2, label: 'B' },
  ],
  rows: [
    {
      rank: 1,
      user_id: 1,
      username: 'a',
      display_name: 'A',
      solved: 1,
      penalty_minutes: 42,
      cells: [
        { status: 'solved', first_solve: true },
        { status: 'pending', pending: 1 },
      ],
    },
  ],
  ...over,
});

test('cells and the legend name only what the board shows', () => {
  assert.equal(cellLook({ status: 'solved', first_solve: true }), 'first');
  assert.equal(cellLook({ status: 'solved' }), 'solved');
  assert.equal(cellLook(undefined), 'untried');
  assert.deepEqual(legendOf(board()), ['first', 'pending']);
});

test('a tile shows solved and penalty, or the score in a scored contest', () => {
  const icpc = board();
  assert.deepEqual(tileFigure(icpc, icpc.rows[0]!), { main: '1', side: '42' });
  const scoredBoard = board({
    problems: [{ id: 1, label: 'A', max_score: 100 }],
    rows: [
      {
        rank: 1,
        user_id: 1,
        username: 'a',
        display_name: 'A',
        score: 70,
        cells: [{ status: 'partial', score: 70 }],
      },
    ],
  });
  assert.deepEqual(tileFigure(scoredBoard, scoredBoard.rows[0]!), {
    main: '70',
    side: null,
  });
});

test('a tile shows no figure before its team has a result', () => {
  const icpc = board();
  const level = { ...icpc.rows[0]!, rank: 1, solved: 0, penalty_minutes: 0 };
  assert.equal(tileFigure(icpc, level), null);
});
