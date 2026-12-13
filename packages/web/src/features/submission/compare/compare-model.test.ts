import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  attemptNumbers,
  comparePath,
  countChanges,
  orderPair,
  pairFiles,
  parseSubmissionId,
  previousAttempt,
  stepPair,
} from './compare-model.ts';

const attempts = [{ id: 30 }, { id: 10 }, { id: 20 }, { id: 40 }];

test('the compare path stays in the contest it was opened from', () => {
  assert.equal(comparePath(3, 9, 7), '/contests/7/submissions/compare?a=3&b=9');
  assert.equal(comparePath(3, null), '/submissions/compare?a=3');
});

test('a pair reads older first', () => {
  assert.deepEqual(orderPair(9, 3), [3, 9]);
  assert.deepEqual(orderPair(3, 9), [3, 9]);
});

test('a typed id accepts a leading # and nothing else', () => {
  assert.equal(parseSubmissionId(' #42 '), 42);
  assert.equal(parseSubmissionId('42'), 42);
  for (const bad of ['', '0', '-1', '4.2', 'abc', '42a', null]) {
    assert.equal(parseSubmissionId(bad), null, String(bad));
  }
});

test('the previous attempt is the latest older one', () => {
  assert.equal(previousAttempt(attempts, 30)?.id, 20);
  assert.equal(previousAttempt(attempts, 10), null);
  assert.equal(previousAttempt(attempts, 35)?.id, 30);
});

test('stepping shifts both sides one attempt and stops at the ends', () => {
  assert.deepEqual(stepPair(attempts, 20, 30, 1), [30, 40]);
  assert.deepEqual(stepPair(attempts, 20, 30, -1), [10, 20]);
  assert.equal(stepPair(attempts, 10, 20, -1), null);
  assert.equal(stepPair(attempts, 30, 40, 1), null);
  assert.equal(stepPair(attempts, 20, 99, 1), null);
  assert.deepEqual(attemptNumbers(attempts, 20, 40), {
    left: 2,
    right: 4,
    total: 4,
  });
});

test('files pair by name, and two single files pair whatever their names', () => {
  assert.deepEqual(
    pairFiles(
      [{ filename: 'a.cpp', content: 'x' }],
      [{ filename: 'b.cpp', content: 'y' }],
    ),
    [{ filename: 'a.cpp → b.cpp', left: 'x', right: 'y' }],
  );
  assert.deepEqual(
    pairFiles(
      [
        { filename: 'main.cpp', content: '1' },
        { filename: 'old.h', content: '2' },
      ],
      [
        { filename: 'main.cpp', content: '3' },
        { filename: 'new.h', content: '4' },
      ],
    ),
    [
      { filename: 'main.cpp', left: '1', right: '3' },
      { filename: 'old.h', left: '2', right: null },
      { filename: 'new.h', left: null, right: '4' },
    ],
  );
});

test('change counts read an end of 0 as no lines on that side', () => {
  assert.deepEqual(
    countChanges([
      // Lines 3-4 replaced by 3-5.
      {
        originalStartLineNumber: 3,
        originalEndLineNumber: 4,
        modifiedStartLineNumber: 3,
        modifiedEndLineNumber: 5,
      },
      // Line 10 inserted after original line 8.
      {
        originalStartLineNumber: 8,
        originalEndLineNumber: 0,
        modifiedStartLineNumber: 10,
        modifiedEndLineNumber: 10,
      },
    ]),
    { added: 4, removed: 2, hunks: 2 },
  );
});
