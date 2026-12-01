import assert from 'node:assert/strict';
import { test } from 'node:test';

import { isTextFiles, textFiles, withTextFiles } from './text-files.ts';

const file = (filename: string, content = 'x') => ({ filename, content });

test('picked files join the list, and one of a stored name replaces it in place', () => {
  assert.deepEqual(
    withTextFiles(
      [file('checker.cpp', 'old'), file('testlib.h')],
      [file('checker.cpp', 'new'), file('extra.h')],
    ),
    [file('checker.cpp', 'new'), file('testlib.h'), file('extra.h')],
  );
});

test('a stored value that is not a list of files reads as none', () => {
  assert.deepEqual(textFiles(undefined), []);
  assert.deepEqual(textFiles({ files: [] }), []);
  assert.deepEqual(textFiles([file('a.cpp'), { name: 'b' }]), [file('a.cpp')]);
});

test('an array of text-file items is edited as files', () => {
  assert.equal(
    isTextFiles({
      type: 'array',
      items: { type: 'object', format: 'text-file' },
    }),
    true,
  );
  assert.equal(
    isTextFiles({
      type: 'array',
      items: { type: 'object', format: 'blob-ref' },
    }),
    false,
  );
  assert.equal(isTextFiles({ type: 'object', format: 'text-file' }), false);
});
