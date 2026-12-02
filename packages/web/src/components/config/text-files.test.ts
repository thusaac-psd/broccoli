import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  isTextFiles,
  newTextFileName,
  renamedTextFiles,
  textFiles,
  withTextFiles,
} from './text-files.ts';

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

test('a file is renamed unless another file has that name', () => {
  const files = [
    { filename: 'checker.cpp', content: 'a' },
    { filename: 'testlib.h', content: 'b' },
  ];
  assert.deepEqual(renamedTextFiles(files, 0, 'main.cpp'), [
    { filename: 'main.cpp', content: 'a' },
    { filename: 'testlib.h', content: 'b' },
  ]);
  assert.equal(renamedTextFiles(files, 0, 'testlib.h'), null);
  assert.deepEqual(renamedTextFiles(files, 1, 'testlib.h'), files);
});

test('a new file takes a name no listed file has', () => {
  assert.equal(newTextFileName([]), 'untitled.txt');
  assert.equal(
    newTextFileName([
      { filename: 'untitled.txt', content: '' },
      { filename: 'untitled-2.txt', content: '' },
    ]),
    'untitled-3.txt',
  );
});
