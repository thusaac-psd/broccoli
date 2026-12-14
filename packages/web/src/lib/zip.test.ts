import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

import { crc32, dosDateTime, zip } from './zip.ts';

const text = (s: string) => new TextEncoder().encode(s);

test('the CRC is the IEEE one ZIP stores', () => {
  assert.equal(crc32(text('123456789')), 0xcbf43926);
  assert.equal(crc32(new Uint8Array()), 0);
});

test('a time is stamped in MS-DOS form, in UTC', () => {
  const { date, time } = dosDateTime(new Date('2026-12-13T17:58:07Z'));
  assert.equal(date >> 9, 2026 - 1980);
  assert.equal((date >> 5) & 0xf, 12);
  assert.equal(date & 0x1f, 13);
  assert.equal(time >> 11, 17);
  assert.equal((time >> 5) & 0x3f, 58);
  assert.equal(time & 0x1f, 3);
});

/** The archive's central directory, read back from its end record. */
function directory(bytes: Uint8Array): { name: string; size: number }[] {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.length);
  const end = bytes.length - 22;
  assert.equal(view.getUint32(end, true), 0x06054b50);
  const count = view.getUint16(end + 10, true);
  let at = view.getUint32(end + 16, true);
  const entries = [];
  for (let i = 0; i < count; i++) {
    assert.equal(view.getUint32(at, true), 0x02014b50);
    const size = view.getUint32(at + 24, true);
    const nameLength = view.getUint16(at + 28, true);
    const local = view.getUint32(at + 42, true);
    assert.equal(view.getUint32(local, true), 0x04034b50);
    const name = new TextDecoder().decode(
      bytes.subarray(at + 46, at + 46 + nameLength),
    );
    entries.push({ name, size });
    at += 46 + nameLength;
  }
  return entries;
}

test('every file is listed with its name and size, a Chinese name too', () => {
  const bytes = zip(
    [
      { name: 'verdicts.csv', data: text('a,b\r\n1,2\r\n') },
      { name: '排行榜.csv', data: text('名次\r\n') },
      { name: 'empty.txt', data: new Uint8Array() },
    ],
    new Date('2026-12-13T00:00:00Z'),
  );
  assert.deepEqual(directory(bytes), [
    { name: 'verdicts.csv', size: 10 },
    { name: '排行榜.csv', size: 8 },
    { name: 'empty.txt', size: 0 },
  ]);
});

test('an unzip tool reads the archive back', (t) => {
  let unzip: string;
  try {
    unzip = execFileSync('which', ['unzip']).toString().trim();
  } catch {
    t.skip('no unzip on this machine');
    return;
  }
  const dir = mkdtempSync(join(tmpdir(), 'zip-test-'));
  const archive = join(dir, 'out.zip');
  writeFileSync(
    archive,
    zip(
      [{ name: 'a/b.txt', data: text('hello') }],
      new Date('2026-01-02T03:04:06Z'),
    ),
  );
  execFileSync(unzip, ['-q', archive, '-d', dir]);
  assert.equal(readFileSync(join(dir, 'a/b.txt'), 'utf8'), 'hello');
});
