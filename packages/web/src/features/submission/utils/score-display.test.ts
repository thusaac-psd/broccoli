import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { SubmissionOutcome } from '@broccoli/web-sdk/submission';

import {
  contestTypeScoring,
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

const running: SubmissionOutcome = {
  status: 'Running',
  withheld: null,
  parked_by: null,
};

test('a contest type scores unless registered pass or fail, and is unknown until registered', () => {
  const handlers = [
    { contest_type: 'binary', pass_fail: true },
    { contest_type: 'points', pass_fail: false },
  ];
  assert.equal(contestTypeScoring(handlers, 'binary'), 'pass_fail');
  assert.equal(contestTypeScoring(handlers, 'points'), 'scores');
  assert.equal(contestTypeScoring(handlers, 'unregistered'), 'unknown');
  assert.equal(contestTypeScoring(handlers, null), 'unknown');
  assert.equal(contestTypeScoring(undefined, 'binary'), 'unknown');
});

test('a judged submission of a scoring type shows its score', () => {
  assert.deepEqual(getSubmissionScoreDisplay(judged, 0, t), {
    kind: 'score',
    value: '0',
  });
  assert.deepEqual(getSubmissionScoreDisplay(judged, 12.5, t, 'scores'), {
    kind: 'score',
    value: '12.5',
  });
});

test('a judged submission of a pass-or-fail type shows no score at all', () => {
  assert.deepEqual(getSubmissionScoreDisplay(judged, 1, t, 'pass_fail'), {
    kind: 'none',
  });
});

test('a judged submission of a type not known yet shows no score', () => {
  assert.deepEqual(getSubmissionScoreDisplay(judged, 1, t, 'unknown'), {
    kind: 'none',
  });
});

test('a judged submission whose type could not be looked up says its score is unavailable', () => {
  assert.deepEqual(getSubmissionScoreDisplay(judged, 1, t, 'unavailable'), {
    kind: 'placeholder',
    label: 'result.scoreUnavailable',
  });
});

test('a submission being judged says so, whatever its type scores', () => {
  for (const scoring of ['scores', 'pass_fail', 'unknown'] as const) {
    assert.deepEqual(getSubmissionScoreDisplay(running, null, t, scoring), {
      kind: 'placeholder',
      label: 'result.scoreInProgress',
    });
  }
});
