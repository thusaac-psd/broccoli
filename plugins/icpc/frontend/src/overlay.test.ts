import assert from 'node:assert/strict';
import { test } from 'node:test';

import { withOwnRow } from './overlay.ts';
import type { StandingsEntry, StandingsResponse } from './types.ts';

const row = (
  user_id: number,
  rank: number,
  problems: StandingsEntry['problems'],
): StandingsEntry => ({
  user_id,
  rank,
  username: `u${user_id}`,
  display_name: `u${user_id}`,
  solved: Object.values(problems).filter((c) => c.solved).length,
  penalty: 0,
  problems,
});

const board: StandingsResponse = {
  phase: 'during',
  live: true,
  frozen: true,
  penalty_minutes: 20,
  problem_labels: ['A', 'B'],
  full_board: true,
  own_row_separate: true,
  rows: [
    row(1, 1, {
      A: { attempts: 1, solved: true, time: 5, first_solve: true },
      B: { attempts: 0, solved: false, pending: 1 },
    }),
    row(2, 2, { B: { attempts: 0, solved: false, pending: 2 } }),
  ],
};

test('the own row replaces only the viewer, keeping its rank and first solves', () => {
  const own = row(1, 0, {
    A: { attempts: 1, solved: true, time: 5 },
    B: { attempts: 2, solved: true, time: 250 },
  });
  const seen = withOwnRow(board, own);
  assert.equal(seen.rows[0].rank, 1);
  assert.equal(seen.rows[0].solved, 2);
  assert.deepEqual(seen.rows[0].problems.A, {
    attempts: 1,
    solved: true,
    time: 5,
    first_solve: true,
  });
  assert.deepEqual(seen.rows[0].problems.B, {
    attempts: 2,
    solved: true,
    time: 250,
  });
  // Another team's frozen results stay pending.
  assert.deepEqual(seen.rows[1], board.rows[1]);
});

test('without an own row the shared board is shown as it is', () => {
  assert.equal(withOwnRow(board, undefined), board);
});
