import assert from 'node:assert/strict';
import { test } from 'node:test';

import { placesBefore } from './board-places.ts';

const places = (before: number[], order: number[], firstPage = true) =>
  Object.fromEntries(placesBefore(before, order, firstPage));

test('a team the page kept moves from the place it had', () => {
  assert.deepEqual(places([1, 2, 3], [3, 1, 2]), { 1: 0, 2: 1, 3: 2 });
});

test('teams that climb onto the page start below it, in board order', () => {
  assert.deepEqual(places([1, 2, 3, 4], [8, 1, 9, 2]), {
    8: 4,
    1: 0,
    9: 5,
    2: 1,
  });
});

test('a team pushed down onto a later page does not climb onto it', () => {
  assert.deepEqual(places([51, 52, 53], [50, 51, 52], false), {
    51: 0,
    52: 1,
  });
  // One that lands below a team the page kept did climb.
  assert.deepEqual(places([51, 52, 53], [51, 60, 52], false), {
    51: 0,
    60: 3,
    52: 1,
  });
});

test('a page with no team left of what it showed moves nothing', () => {
  assert.deepEqual(places([1, 2], [3, 4]), {});
  assert.deepEqual(places([], [3, 4]), {});
});
