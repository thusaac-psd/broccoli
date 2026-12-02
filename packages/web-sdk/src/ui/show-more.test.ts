import assert from 'node:assert/strict';
import { test } from 'node:test';

import { capItems, nextVisible } from './use-show-more.ts';

const items = ['a', 'b', 'c', 'd', 'e', 'f', 'g'];

test('a long list shows only as many items as are visible', () => {
  assert.deepEqual(capItems(items, 3), { shown: ['a', 'b', 'c'], hidden: 4 });
  assert.deepEqual(capItems(items, 7), { shown: items, hidden: 0 });
  assert.deepEqual(capItems(items, Infinity), { shown: items, hidden: 0 });
});

test('a list that would hide only one item shows it instead of a button', () => {
  assert.deepEqual(capItems(items.slice(0, 4), 3), {
    shown: ['a', 'b', 'c', 'd'],
    hidden: 0,
  });
});

test('a short list is shown whole', () => {
  assert.deepEqual(capItems(['a'], 3), { shown: ['a'], hidden: 0 });
  assert.deepEqual(capItems([], 3), { shown: [], hidden: 0 });
});

test('without a step one click shows everything', () => {
  assert.equal(nextVisible(3, 300, undefined), Infinity);
});

test('with a step each click shows that many more', () => {
  assert.equal(nextVisible(5, 300, 20), 25);
  assert.equal(nextVisible(25, 300, 20), 45);
});
