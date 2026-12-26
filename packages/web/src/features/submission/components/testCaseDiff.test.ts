// Pure-logic test for `diffNullableField` / `testCaseDiffStatus` (see
// `testCaseDiff.ts`). `pnpm test` runs it with Node's built-in test runner
// and native TypeScript support (`node --experimental-strip-types --test`),
// since the functions under test are pure and have no React/JSX involved.
//
// `TestCaseResultResponse.verdict`/`.score` are `Option`-widened, and under
// visibility masking BOTH the earlier and the current judgement's test case
// fields read as `null` for the same viewer. A naive `!==` comparison silently reports "unchanged" for a field
// it cannot actually observe, so the "verdict/score changed on rejudge"
// badge could never fire for a masked test case. The diff must distinguish
// "unknown" (both sides masked) from "unchanged" (both sides observed and
// equal) -- and must never collapse "unknown" into "unchanged".
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { diffNullableField, testCaseDiffStatus } from './testCaseDiff.ts';

test('diffNullableField: both sides masked (null) is unknown, not same', () => {
  assert.equal(diffNullableField(null, null), 'unknown');
});

test('diffNullableField: both sides masked (undefined) is unknown, not same', () => {
  assert.equal(diffNullableField(undefined, undefined), 'unknown');
});

test('diffNullableField: both sides observed and equal is same', () => {
  assert.equal(diffNullableField('Accepted', 'Accepted'), 'same');
  assert.equal(diffNullableField(10, 10), 'same');
});

test('diffNullableField: both sides observed and unequal is different', () => {
  assert.equal(diffNullableField('Accepted', 'WrongAnswer'), 'different');
  assert.equal(diffNullableField(10, 5), 'different');
});

test('diffNullableField: exactly one side masked is different, never same', () => {
  assert.equal(diffNullableField(null, 'Accepted'), 'different');
  assert.equal(diffNullableField('Accepted', null), 'different');
  assert.equal(diffNullableField(undefined, 10), 'different');
  assert.equal(diffNullableField(10, undefined), 'different');
});

test('testCaseDiffStatus: fully masked test case on both sides is unknown, not unchanged', () => {
  // A frozen or restricted test case whose verdict and score are both null
  // on the historical and the current judgement: the badge says a diff
  // cannot be verified, never that nothing changed.
  const masked = { verdict: null, score: null };
  assert.equal(testCaseDiffStatus(masked, { ...masked }), 'unknown');
});

test('testCaseDiffStatus: time, memory and checker output alone change nothing', () => {
  const before = {
    verdict: 'Accepted',
    score: 100,
    time_used: 50,
    memory_used: 1024,
    checker_output: null,
  };
  const after = {
    ...before,
    time_used: 53,
    memory_used: 1100,
    checker_output: 'ok',
  };
  assert.equal(testCaseDiffStatus(before, after), 'unchanged');
});

test('testCaseDiffStatus: another verdict or another score is changed', () => {
  const before = { verdict: 'WrongAnswer', score: 0 };
  assert.equal(
    testCaseDiffStatus(before, { verdict: 'TimeLimitExceeded', score: 0 }),
    'changed',
  );
  assert.equal(
    testCaseDiffStatus(before, { verdict: 'WrongAnswer', score: 10 }),
    'changed',
  );
});

test('testCaseDiffStatus: a real change on an unmasked field outranks a masked one', () => {
  assert.equal(
    testCaseDiffStatus(
      { verdict: 'WrongAnswer', score: null },
      { verdict: 'Accepted', score: null },
    ),
    'changed',
  );
});

test('testCaseDiffStatus: a field masked on only one side is changed', () => {
  // Reachable if the masking policy changes mid-history.
  assert.equal(
    testCaseDiffStatus(
      { verdict: 'Accepted', score: 100 },
      { verdict: 'Accepted', score: null },
    ),
    'changed',
  );
});
