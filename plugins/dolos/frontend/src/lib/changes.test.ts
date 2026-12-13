import assert from 'node:assert/strict';
import { test } from 'node:test';

import { lineChanges } from './changes.ts';

test('an inserted line does not move the remainder of a submission into the diff', () => {
  const diff = lineChanges('a\nb\nc\n', 'a\r\nadded\r\nb\r\nc\r\n');
  assert.deepEqual(diff, [
    [1, 1],
    [null, 2],
    [2, 3],
    [3, 4],
  ]);
});
test('replacements align and removals keep their old line numbers', () => {
  assert.deepEqual(lineChanges('a\nb\nc\nd', 'a\nx\nd'), [
    [1, 1],
    [2, 2],
    [3, null],
    [4, 3],
  ]);
});
test('a large rewrite preserves all lines and the common suffix', () => {
  const diff = lineChanges(
    'one\n'.repeat(12000) + 'end',
    'two\n'.repeat(11000) + 'end',
  );
  assert.equal(diff.length, 12001);
  assert.deepEqual(diff[diff.length - 1], [12001, 11001]);
});
