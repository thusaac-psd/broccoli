import assert from 'node:assert/strict';
import { test } from 'node:test';

import { formatElapsed } from './elapsed.ts';

test('a length of time reads as hours, minutes and seconds', () => {
  assert.equal(formatElapsed(3_909), '1:05:09');
  assert.equal(formatElapsed(59.9), '0:00:59');
  assert.equal(formatElapsed(-5), '0:00:00');
});
