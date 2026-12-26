import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { BoardCell, BoardFeed } from './feed/types.ts';
import { cellStates, newlySolved, teamOfCell } from './lit.ts';

const board = (rows: Record<number, BoardCell['status'][]>): BoardFeed => ({
  held_back: false,
  full: true,
  problems: [
    { id: 10, label: 'A' },
    { id: 11, label: 'B' },
  ],
  rows: Object.entries(rows).map(([id, cells]) => ({
    user_id: Number(id),
    username: `t${id}`,
    display_name: `Team ${id}`,
    cells: cells.map((status) => ({ status })),
  })),
});

test('only a cell the last board showed unsolved is newly solved', () => {
  const before = cellStates(
    board({ 1: ['untried', 'solved'], 2: ['pending', 'rejected'] }),
  );
  const lit = newlySolved(
    before,
    board({
      1: ['solved', 'solved'],
      2: ['rejected', 'solved'],
      // Listed since: its solve is not one this screen saw happen.
      3: ['solved', 'untried'],
    }),
  );
  assert.deepEqual(lit, ['1:10', '2:11']);
  assert.deepEqual(lit.map(teamOfCell), [1, 2]);
});
