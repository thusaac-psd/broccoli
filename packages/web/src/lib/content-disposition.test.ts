import assert from 'node:assert/strict';
import { test } from 'node:test';

import { dispositionFilename } from './content-disposition.ts';

test('a file keeps its whole name', () => {
  for (const [header, name] of [
    [
      `attachment; filename=".pdf"; filename*=UTF-8''%E9%A2%98%E9%9D%A2.pdf`,
      '题面.pdf',
    ],
    [
      `attachment; filename="1.zip"; filename*=UTF-8''%E6%A0%B7%E4%BE%8B1.zip`,
      '样例1.zip',
    ],
    [
      `attachment; filename="100%.txt"; filename*=UTF-8''100%25.txt`,
      '100%.txt',
    ],
    ['attachment; filename="100%.txt"', '100%.txt'],
    ['attachment; filename="a%20b.txt"', 'a%20b.txt'],
    ['attachment; filename=plain.txt', 'plain.txt'],
  ]) {
    assert.equal(dispositionFilename(header), name, header);
  }
});

test('a header without a name gives none', () => {
  assert.equal(dispositionFilename(null), null);
  assert.equal(dispositionFilename('attachment'), null);
  assert.equal(dispositionFilename('attachment; filename=""'), null);
});
