import assert from 'node:assert/strict';
import { test } from 'node:test';

import { type BoardView, nextBoardView } from './board-view.ts';

const page1: BoardView = { page: 1, version: 'a', moved: false };

test('turning to a page cut from a changed board marks it moved', () => {
  assert.deepEqual(nextBoardView(page1, 2, 'b'), {
    page: 2,
    version: 'b',
    moved: true,
  });
});

test('turning to a page of the same board is not a move', () => {
  assert.deepEqual(nextBoardView(page1, 2, 'a'), {
    page: 2,
    version: 'a',
    moved: false,
  });
});

test('a refresh of the same page keeps the mark until a clean turn', () => {
  const moved: BoardView = { page: 2, version: 'b', moved: true };
  assert.deepEqual(nextBoardView(moved, 2, 'c'), {
    page: 2,
    version: 'c',
    moved: true,
  });
  assert.equal(nextBoardView(moved, 2, 'b'), moved);
  assert.equal(nextBoardView(moved, 3, 'b').moved, false);
});
