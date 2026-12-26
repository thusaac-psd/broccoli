import assert from 'node:assert/strict';
import { test } from 'node:test';

import { extendQueue, neighbours } from './queue.ts';

test('a decided result keeps its place, and the list refills behind the queue', () => {
  const opened = extendQueue([], [1, 2, 3]);
  // 2 is decided and leaves the list; 4 comes in from the next page.
  const queue = extendQueue(opened, [1, 3, 4]);
  assert.deepEqual(queue, [1, 2, 3, 4]);
  assert.deepEqual(neighbours(queue, 2), { prev: 1, next: 3 });
  assert.deepEqual(neighbours(queue, 3), { prev: 2, next: 4 });
});

test('the ends of the queue have one neighbour, a closed dialog none', () => {
  assert.deepEqual(neighbours([1, 2], 1), { prev: undefined, next: 2 });
  assert.deepEqual(neighbours([1, 2], 2), { prev: 1, next: undefined });
  assert.deepEqual(neighbours([1, 2], null), {});
});
