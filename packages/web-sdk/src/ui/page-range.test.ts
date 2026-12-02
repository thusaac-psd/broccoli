import assert from 'node:assert/strict';
import { test } from 'node:test';

import { pageOutOfRange } from './page-range.ts';

const at = (page: number, total: number, per_page = 20) => ({
  page,
  per_page,
  total,
  total_pages: Math.ceil(total / per_page),
});

test('a page within the list stays where it is', () => {
  assert.equal(pageOutOfRange(at(1, 0)), null);
  assert.equal(pageOutOfRange(at(2, 40)), null);
});

test('a page left past the end after the list shrank moves to the last page', () => {
  assert.equal(pageOutOfRange(at(3, 40)), 2);
  assert.equal(pageOutOfRange(at(5, 1)), 1);
});

test('a list that emptied goes back to the first page', () => {
  assert.equal(pageOutOfRange(at(3, 0)), 1);
});
