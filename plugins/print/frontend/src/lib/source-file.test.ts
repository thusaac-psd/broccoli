import assert from 'node:assert/strict';
import { test } from 'node:test';

import { decodeSource, languageOfFile } from './source-file.ts';

const bytes = (...parts: (string | number[])[]) =>
  Uint8Array.from(
    parts.flatMap((p) => (typeof p === 'string' ? [...Buffer.from(p)] : p)),
  );

test('a source file reads as UTF-8, with or without a mark', () => {
  assert.equal(decodeSource(bytes('// 最短路\n')), '// 最短路\n');
  assert.equal(decodeSource(bytes([0xef, 0xbb, 0xbf], 'int x;')), 'int x;');
  assert.equal(decodeSource(bytes('')), '');
});

test('a source file saved as GBK reads as it was written', () => {
  // "最短路" in GBK.
  const gbk = bytes('// ', [0xd7, 0xee, 0xb6, 0xcc, 0xc2, 0xb7], '\n');
  assert.equal(decodeSource(gbk), '// 最短路\n');
});

test('a file that is no text is refused', () => {
  assert.equal(decodeSource(bytes('MZ', [0x90, 0x00, 0x03])), null);
  assert.equal(decodeSource(bytes('x', [0xff, 0xff, 0x80])), null);
  assert.equal(decodeSource(bytes('%PDF-1.7\n1 0 obj')), null);
});

test('a file is highlighted by its extension', () => {
  const named = [
    'a.cpp',
    'A.CC',
    'x.y.py',
    'Main.java',
    'notes',
    'a.constructor',
  ];
  assert.deepEqual(named.map(languageOfFile), [
    'cpp',
    'cpp',
    'python3',
    'java',
    'text',
    'text',
  ]);
});
