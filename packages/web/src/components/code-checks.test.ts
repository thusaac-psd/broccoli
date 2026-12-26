import assert from 'node:assert/strict';
import { test } from 'node:test';

import { checkCases, checkCode } from './code-checks.ts';

const file = (filename: string, content: string) => ({ filename, content });

test('an empty file is refused by name', () => {
  assert.deepEqual(checkCode([file('a.cpp', 'x'), file('b.cpp', '')], 10), {
    kind: 'emptyFile',
    filename: 'b.cpp',
  });
});

test('the files count together, in UTF-8 bytes', () => {
  assert.equal(checkCode([file('a', '中'), file('b', '12')], 5), null);
  assert.deepEqual(checkCode([file('a', '中'), file('b', '123')], 5), {
    kind: 'codeTooLong',
    maxBytes: 5,
  });
});

test('a test case is refused for its input or its expected output', () => {
  assert.equal(checkCases([{ input: '123', expected_output: null }], 3), null);
  assert.deepEqual(
    checkCases([{ input: '' }, { input: '', expected_output: '1234' }], 3),
    { kind: 'caseTooLong', index: 1, maxBytes: 3 },
  );
});
