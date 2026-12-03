import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { SubmissionOutcome } from '@broccoli/web-sdk/submission';

import {
  contestTypeScores,
  getSubmissionScoreDisplay,
} from './score-display.ts';

const t = ((key: string) => key) as Parameters<
  typeof getSubmissionScoreDisplay
>[2];

const judged: SubmissionOutcome = {
  status: 'Judged',
  withheld: null,
  parked_by: null,
};

test('a pass-or-fail contest type does not score; any other type does', () => {
  const handlers = [
    { contest_type: 'binary', pass_fail: true },
    { contest_type: 'points', pass_fail: false },
  ];
  assert.equal(contestTypeScores(handlers, 'binary'), false);
  assert.equal(contestTypeScores(handlers, 'points'), true);
  assert.equal(contestTypeScores(handlers, 'unregistered'), true);
  assert.equal(contestTypeScores(undefined, 'binary'), true);
});

test('a judged submission of a scoring type shows its score', () => {
  assert.deepEqual(getSubmissionScoreDisplay(judged, 0, t), {
    kind: 'score',
    value: '0',
  });
  assert.deepEqual(getSubmissionScoreDisplay(judged, 12.5, t, true), {
    kind: 'score',
    value: '12.5',
  });
});

test('a submission of a type that does not score shows no score at all', () => {
  assert.deepEqual(getSubmissionScoreDisplay(judged, 1, t, false), {
    kind: 'none',
  });
  assert.deepEqual(
    getSubmissionScoreDisplay(
      { status: 'Running', withheld: null, parked_by: null },
      null,
      t,
      false,
    ),
    { kind: 'none' },
  );
});
