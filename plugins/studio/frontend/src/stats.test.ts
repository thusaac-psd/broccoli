import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { BoardFeed, BoardRow } from './feed/types.ts';
import { problemStats, unsolvedSays } from './stats.ts';

const row = (user_id: number, cells: BoardRow['cells']): BoardRow => ({
  user_id,
  username: `t${user_id}`,
  display_name: `Team ${user_id}`,
  cells,
});

test('a problem counts its solves, tries and first solver', () => {
  const board: BoardFeed = {
    held_back: true,
    full: true,
    problems: [
      { id: 1, label: 'A' },
      { id: 2, label: 'B' },
    ],
    rows: [
      row(1, [
        { status: 'solved', solved_minute: 30 },
        { status: 'pending', pending: 1, rejected: 2 },
      ]),
      row(2, [
        { status: 'solved', first_solve: true, solved_minute: 12 },
        { status: 'rejected', rejected: 3 },
      ]),
      row(3, [{ status: 'untried' }, { status: 'untried' }]),
    ],
  };
  const [a, b] = problemStats(board);
  assert.equal(a.teams, 3);
  assert.deepEqual([a.solved, a.tried, a.pending, a.rejected], [2, 2, 0, 0]);
  assert.equal(a.first?.row.user_id, 2);
  assert.equal(a.first?.minute, 12);
  // A held try is pending, not rejected, whatever came before the hold.
  assert.deepEqual([b.solved, b.tried, b.pending, b.rejected], [0, 2, 1, 1]);
  assert.equal(b.first, null);
});

test('a scored problem counts partial scores apart from full ones', () => {
  const board: BoardFeed = {
    held_back: false,
    full: true,
    problems: [{ id: 1, label: 'P1', max_score: 100 }],
    rows: [
      row(1, [{ status: 'solved', score: 100, first_solve: true }]),
      row(2, [{ status: 'partial', score: 40 }]),
      row(3, [{ status: 'rejected', score: 0 }]),
    ],
  };
  const [p] = problemStats(board);
  assert.deepEqual([p.solved, p.partial, p.rejected, p.tried], [1, 1, 1, 3]);
  assert.equal(p.first?.minute, undefined);
});

test('a disqualified team counts nowhere, not in the share either', () => {
  const board: BoardFeed = {
    held_back: false,
    full: true,
    problems: [{ id: 1, label: 'A' }],
    rows: [
      row(1, [{ status: 'solved', solved_minute: 30 }]),
      { ...row(2, [{ status: 'solved' }]), disqualified: true },
    ],
  };
  const [a] = problemStats(board);
  assert.deepEqual([a.teams, a.solved, a.tried], [1, 1, 1]);
});

test('nobody solved a problem only once it is over and every result shows', () => {
  const line = (pending: number) =>
    problemStats({
      held_back: false,
      full: true,
      problems: [{ id: 1, label: 'A' }],
      rows: [
        row(1, [
          pending ? { status: 'pending', pending } : { status: 'untried' },
        ]),
      ],
    })[0]!;
  const says = (pending: number, heldBack: boolean, ended: boolean) =>
    unsolvedSays(line(pending), { heldBack, ended });
  assert.equal(says(0, false, false), 'unsolved');
  assert.equal(says(1, false, false), 'unsolved');
  assert.equal(says(0, true, false), 'unsolved');
  assert.equal(says(1, true, false), 'awaiting');
  assert.equal(says(0, false, true), 'neverSolved');
  assert.equal(says(1, false, true), 'awaiting');
  assert.equal(says(0, true, true), 'awaiting');
});
