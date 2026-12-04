import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  type ListPageState,
  nextListPage,
  pickedMoved,
  turnListPage,
} from './list-page.ts';

const start: ListPageState = { key: 'open', page: 0, followed: null, at: -1 };

test('picking a thread on another page moves there', () => {
  const next = nextListPage(start, {
    resetKey: 'open',
    pickedId: 7,
    pickedPage: 1,
  });
  assert.deepEqual(next, { key: 'open', page: 1, followed: 7, at: 1 });
});

test('the picked thread moving to another index keeps the page', () => {
  const reading: ListPageState = { key: 'open', page: 1, followed: 7, at: 1 };
  // Another judge answered a question above it: it now sits on page 0.
  const next = nextListPage(reading, {
    resetKey: 'open',
    pickedId: 7,
    pickedPage: 0,
  });
  assert.equal(next, reading);
});

test('paging away from the picked thread stays put', () => {
  const paged: ListPageState = { key: 'open', page: 3, followed: 7, at: 1 };
  assert.equal(
    nextListPage(paged, { resetKey: 'open', pickedId: 7, pickedPage: 1 }),
    paged,
  );
});

test('a new view starts on the first page, or on the picked thread', () => {
  const reading: ListPageState = {
    key: 'open',
    page: 2,
    followed: null,
    at: -1,
  };
  assert.deepEqual(
    nextListPage(reading, { resetKey: 'all', pickedId: null, pickedPage: -1 }),
    { key: 'all', page: 0, followed: null, at: -1 },
  );
  assert.deepEqual(
    nextListPage(reading, { resetKey: 'all', pickedId: 9, pickedPage: 4 }),
    { key: 'all', page: 4, followed: 9, at: 4 },
  );
});

test('an unchanged pane returns the same state', () => {
  assert.equal(
    nextListPage(start, { resetKey: 'open', pickedId: null, pickedPage: -1 }),
    start,
  );
});

test('a picked thread not listed yet is followed once it appears', () => {
  const waiting = nextListPage(start, {
    resetKey: 'open',
    pickedId: 12,
    pickedPage: -1,
  });
  assert.deepEqual(
    nextListPage(waiting, { resetKey: 'open', pickedId: 12, pickedPage: 3 }),
    { key: 'open', page: 3, followed: 12, at: 3 },
  );
});

test('a live update that moves the picked thread says so, paging away does not', () => {
  const reading: ListPageState = { key: 'open', page: 1, followed: 7, at: 1 };
  // Another judge answered above it: it now sits on page 0.
  assert.equal(pickedMoved(reading, 1, 0), true);
  // Following it there clears the note.
  const followed = turnListPage(reading, 'open', 0, 0);
  assert.equal(pickedMoved(followed, 0, 0), false);
  // The reader turning to page 3 themselves is not a move.
  const paged = turnListPage(reading, 'open', 3, 1);
  assert.equal(pickedMoved(paged, 3, 1), false);
});
