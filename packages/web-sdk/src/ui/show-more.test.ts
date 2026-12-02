import assert from 'node:assert/strict';
import { test } from 'node:test';

import { showMoreView } from './use-show-more.ts';

const items = ['a', 'b', 'c', 'd', 'e', 'f', 'g'];
const view = (
  list: readonly string[],
  visible: number,
  limit: number,
  step?: number,
) => showMoreView(list, visible, limit, step);

test('a long list shows only its first items and counts the rest', () => {
  const v = view(items, 3, 3);
  assert.deepEqual(v.shown, ['a', 'b', 'c']);
  assert.equal(v.hidden, 4);
  assert.equal(v.next, 4);
  assert.equal(v.expanded, false);
});

test('a list that would hide only one item shows it, with no button', () => {
  const v = view(items.slice(0, 4), 3, 3);
  assert.deepEqual(v.shown, ['a', 'b', 'c', 'd']);
  assert.equal(v.hidden, 0);
  assert.equal(v.expanded, false, 'nothing to collapse, so no "show fewer"');
});

test('a short list is shown whole', () => {
  assert.deepEqual(view(['a'], 3, 3).shown, ['a']);
  assert.deepEqual(view([], 3, 3).shown, []);
});

test('an expanded list can collapse', () => {
  const v = view(items, Infinity, 3);
  assert.deepEqual(v.shown, items);
  assert.equal(v.hidden, 0);
  assert.equal(v.expanded, true);
});

test('with a step the button counts what the click will really show', () => {
  // 11 items, 5 shown, step 5: the click leaves one hidden, which is shown
  // too, so it reveals all six.
  const eleven = Array.from({ length: 11 }, (_, i) => String(i));
  assert.equal(view(eleven, 5, 5, 5).next, 6);
  assert.equal(view(items, 3, 3, 2).next, 2);
  assert.equal(view(items.slice(0, 6), 3, 3, 2).next, 3);
});

test('a partly expanded list can both show more and collapse', () => {
  const v = view(items, 5, 3, 2);
  assert.equal(v.hidden, 2);
  assert.equal(v.expanded, true);
});

test('a step that is not a positive whole number is refused', () => {
  assert.throws(() => view(items, 3, 3, 0));
  assert.throws(() => view(items, 3, 3, Number.NaN));
  assert.throws(() => view(items, 3, 3, 1.5));
});
