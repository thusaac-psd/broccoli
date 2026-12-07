import assert from 'node:assert/strict';
import { test } from 'node:test';

import { decodeUtf8, readUtf8File } from './utf8.ts';

test('UTF-8 text keeps every script, without its byte-order mark', () => {
  const text = 'username,display_name\nteam1,ØUUU\nteam2,第一队 🌱\n';
  assert.equal(decodeUtf8(new TextEncoder().encode(`\uFEFF${text}`)), text);
});

test('a file in a legacy encoding is refused, not read with U+FFFD', async () => {
  // `team1,ØUUU` in Windows-1252 and `team2,第一队` in GBK: what Excel's plain
  // "CSV" writes on a Western and on a Chinese Windows.
  const cp1252 = new Uint8Array([
    ...new TextEncoder().encode('team1,'),
    0xd8,
    0x55,
    0x55,
    0x55,
  ]);
  const gbk = new Uint8Array([
    ...new TextEncoder().encode('team2,'),
    0xb5,
    0xda,
    0xd2,
    0xbb,
    0xb6,
    0xd3,
  ]);
  assert.equal(decodeUtf8(cp1252), null);
  assert.equal(decodeUtf8(gbk), null);
  assert.equal(await readUtf8File(new Blob([gbk])), null);
  assert.equal(await readUtf8File(new Blob(['team1,ØUUU'])), 'team1,ØUUU');
});
