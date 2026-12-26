import assert from 'node:assert/strict';
import { test } from 'node:test';

import { provisionalCutAfter } from './cut-line.ts';

const running = {
  advancement: null,
  advancement_slots: 2,
  phase: 'during',
  ranking: 'points',
} as const;
const row = (rank: number, score: number) => ({ user_id: rank, rank, score });

test('the provisional cut line falls under the last place that would advance', () => {
  assert.equal(
    provisionalCutAfter(running, [row(1, 9), row(2, 5), row(3, 5)]),
    2,
  );
  // A place nobody has points for is not held.
  assert.equal(provisionalCutAfter(running, [row(1, 9), row(2, 0)]), 1);
  assert.equal(provisionalCutAfter(running, [row(1, 0), row(2, 0)]), null);
});

test('a disqualified contestant, who has no rank, never carries the cut line', () => {
  const disqualified = { user_id: 9, rank: null, score: 3 };
  assert.equal(
    provisionalCutAfter(running, [row(1, 9), row(2, 5), disqualified]),
    2,
  );
});

test('the provisional cut line is drawn only on the page it crosses', () => {
  assert.equal(provisionalCutAfter(running, [row(1, 9)]), null);
  assert.equal(provisionalCutAfter(running, [row(1, 9), row(2, 5)]), 2);
  assert.equal(provisionalCutAfter(running, [row(3, 5), row(4, 5)]), null);
});

test('there is no provisional cut line outside a running points ranking', () => {
  const rows = [row(1, 9), row(2, 5), row(3, 5)];
  const decided = {
    direct_user_ids: [1],
    reserve_user_ids: [2],
    unfilled_slots: 0,
    over_capacity: 0,
  };
  assert.equal(
    provisionalCutAfter({ ...running, advancement: decided }, rows),
    null,
  );
  assert.equal(
    provisionalCutAfter({ ...running, ranking: 'accepted' }, rows),
    null,
  );
  assert.equal(
    provisionalCutAfter({ ...running, phase: 'before' }, rows),
    null,
  );
});
