import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  boardCell,
  boardColumns,
  cellDecimals,
  runLook,
  scoreText,
} from './cells.ts';
import type { FeedRun } from './feed/types.ts';

test('a board cell reads by its sign as well as its fill', () => {
  assert.equal(boardCell({ status: 'untried' }), null);
  assert.deepEqual(boardCell({ status: 'solved' }), { kind: 'ok', sign: '+' });
  assert.deepEqual(
    boardCell({ status: 'solved', rejected: 2, first_solve: true }),
    { kind: 'first', sign: '+2' },
  );
  assert.deepEqual(boardCell({ status: 'rejected', rejected: 3 }), {
    kind: 'no',
    sign: '−3',
  });
  // A held cell shows its held tries only.
  assert.deepEqual(boardCell({ status: 'pending', rejected: 4, pending: 1 }), {
    kind: 'wait',
    sign: '?1',
  });
  assert.deepEqual(boardCell({ status: 'partial', score: 37.5 }), {
    kind: 'part',
    sign: '37.5',
  });
});

const run = (over: Partial<FeedRun>): FeedRun => ({
  id: 1,
  user_id: 1,
  username: 'a',
  display_name: 'A',
  problem_id: 1,
  label: 'A',
  contest_seconds: 60,
  submitted_at_ms: 0,
  status: 'judged',
  ...over,
});

test('the ticker never names a held result', () => {
  assert.equal(runLook(run({ status: 'pending' }), true).says, 'submitted');
  assert.equal(runLook(run({ status: 'pending' }), false).says, 'judging');
  assert.equal(
    runLook(run({ accepted: true, first_solve: true }), false).says,
    'firstSolve',
  );
  assert.equal(
    runLook(run({ accepted: false, verdict: 'TimeLimitExceeded' }), false).says,
    'timeLimit',
  );
  assert.equal(
    runLook(run({ accepted: false, verdict: 'SomethingNew' }), false).says,
    'rejected',
  );
  assert.deepEqual(runLook(run({ score: 70, accepted: false }), false), {
    kind: 'part',
    says: 'scored',
    score: '70',
  });
});

test('a board with no problems yet keeps its rank, team and count columns', () => {
  assert.equal(boardColumns(false, 0, 48), '88px minmax(0, 1fr) 56px 88px');
  assert.equal(boardColumns(true, 0, 48), '88px minmax(0, 1fr) 144px');
  assert.equal(
    boardColumns(false, 3, 48),
    '88px minmax(0, 1fr) 56px 88px repeat(3, 48px)',
  );
});

test('a score keeps two decimals, and one short of full never reads as full', () => {
  assert.equal(scoreText(100), '100');
  assert.equal(scoreText(37.5), '37.5');
  assert.equal(scoreText(99.97), '99.97');
  assert.equal(scoreText(99.999), '99.99');
  assert.equal(scoreText(99.97, 1), '99.9');
  assert.equal(scoreText(99.97, 0), '99');
  // Sums of hundredths, and the hundredths a double holds just under.
  assert.equal(scoreText(0.1 + 0.2), '0.3');
  assert.equal(scoreText(0.29), '0.29');
  assert.equal(scoreText(100 - 99.97), '0.03');
});

test('a narrow cell cuts the decimals it has no room for', () => {
  assert.deepEqual([72, 56, 48, 24].map(cellDecimals), [2, 1, 0, 0]);
  assert.equal(boardCell({ status: 'partial', score: 99.97 }, 0)?.sign, '99');
});

test('a run the judge failed on reads as no verdict on the team', () => {
  assert.deepEqual(
    runLook(run({ accepted: false, verdict: 'SystemError' }), false),
    { kind: 'judging', says: 'systemError' },
  );
});
