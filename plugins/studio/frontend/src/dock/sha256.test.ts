import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { test } from 'node:test';

import { obsAuthentication, sha256 } from './sha256.ts';

const hex = (bytes: Uint8Array) => Buffer.from(bytes).toString('hex');
const node = (data: Uint8Array) =>
  createHash('sha256').update(data).digest('hex');

test('the digest matches the standard one, across block edges', () => {
  assert.equal(
    hex(sha256(new TextEncoder().encode('abc'))),
    'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad',
  );
  for (const length of [0, 1, 55, 56, 63, 64, 65, 119, 120, 1000]) {
    const data = Uint8Array.from({ length }, (_, i) => (i * 31 + 7) % 256);
    assert.equal(hex(sha256(data)), node(data), `length ${length}`);
  }
});

test('the sign-in answer is the one obs-websocket computes', () => {
  const b64 = (text: string) =>
    createHash('sha256').update(text).digest('base64');
  const password = 'supersecretpassword';
  const salt = 'lM1GncleQOaCu9lT1yeUZhFYnqhsLLP1G5lAGo3ixaI=';
  const challenge = '+IxH4CnCiqpX1rM9scsNynZzbOe4KhDeYcTNS3PDaeY=';
  assert.equal(
    obsAuthentication(password, salt, challenge),
    b64(b64(password + salt) + challenge),
  );
});
