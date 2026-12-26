import assert from 'node:assert/strict';
import { test } from 'node:test';

import { randomUuid } from './random-uuid.ts';

test('makes a version 4 UUID on a page with no crypto.randomUUID', (t) => {
  t.mock.method(globalThis.crypto, 'randomUUID', () => {
    throw new TypeError('crypto.randomUUID is not a function');
  });
  const made = Array.from({ length: 50 }, () => randomUuid());
  for (const id of made) {
    assert.match(
      id,
      /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/,
    );
  }
  assert.equal(new Set(made).size, 50);
});
