import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { Fragment } from '../types.ts';
import {
  elapsedTime,
  foldLines,
  lineFragments,
  orderedFragments,
  percent,
  sourceLines,
  tone,
} from './format.ts';
import { keys } from './keys.ts';
import { pairQueryString } from './query.ts';

const frag = (
  left: [number, number],
  right: [number, number],
  length: number,
): Fragment => ({
  left,
  right,
  length,
});

test('similarity rounds to a whole percent', () => {
  assert.equal(percent(0.876), 88);
  assert.equal(percent(1), 100);
});

test('tone reads the flag threshold', () => {
  assert.equal(tone(0.95, 75), 'high');
  assert.equal(tone(0.8, 75), 'flagged');
  assert.equal(tone(0.5, 75), 'low');
  // A threshold above 90 makes everything it flags high.
  assert.equal(tone(0.96, 95), 'high');
});

test('the longest fragment owns lines where fragments overlap', () => {
  const ordered = orderedFragments([
    frag([2, 3], [1, 2], 2),
    frag([1, 4], [5, 8], 6),
  ]);
  assert.equal(ordered[0].length, 6);
  assert.deepEqual(lineFragments(ordered, 'left', 5), [0, 0, 0, 0, undefined]);
  assert.deepEqual(lineFragments(ordered, 'right', 8), [
    1,
    1,
    undefined,
    undefined,
    0,
    0,
    0,
    0,
  ]);
});

test('fragment lines past the end of the source are ignored', () => {
  assert.deepEqual(lineFragments([frag([2, 9], [1, 1], 1)], 'left', 3), [
    undefined,
    0,
    0,
  ]);
});

test('the pair query carries only the filters set', () => {
  assert.equal(
    pairQueryString(
      { review: 'unreviewed', minSimilarity: 75 },
      { page: 2, per_page: 25, search: ' ali ' },
    ),
    'page=2&per_page=25&search=ali&review=unreviewed&min_similarity=75',
  );
  assert.equal(
    pairQueryString({}, { page: 1, per_page: 10, search: '  ' }),
    'page=1&per_page=10',
  );
});

test('long unmatched runs fold, keeping context next to matches', () => {
  const owners: (number | undefined)[] = new Array(40).fill(undefined);
  for (let i = 20; i <= 22; i++) owners[i] = 0;
  assert.deepEqual(foldLines(owners), [
    { kind: 'fold', from: 0, to: 16 },
    { kind: 'lines', from: 17, to: 25 },
    { kind: 'fold', from: 26, to: 39 },
  ]);
  // A short gap stays shown.
  const short: (number | undefined)[] = new Array(10).fill(undefined);
  short[0] = 0;
  short[9] = 1;
  assert.deepEqual(foldLines(short), [{ kind: 'lines', from: 0, to: 9 }]);
});

test('every query key starts with the contest key, so one invalidation refreshes all', () => {
  const all = keys.all(5);
  const built = [
    keys.overview(5),
    keys.pairs(5, { review: 'unreviewed', minSimilarity: 75 }),
    keys.pair(5, 9),
    keys.clusters(5, 2),
    keys.contestant(5, 3, 1),
    keys.between(5, 3, 4),
  ];
  for (const key of built) {
    // TanStack matches a prefix element by element with ===.
    assert.deepEqual(key.slice(0, all.length), all);
    for (const part of key) assert.equal(typeof part, 'string');
  }
});

test('the newline that ends a file does not add an empty last line', () => {
  assert.deepEqual(sourceLines('a\nb\n'), ['a', 'b']);
  assert.deepEqual(sourceLines('a\r\nb\r\n'), ['a', 'b']);
  assert.deepEqual(sourceLines('a\n\n'), ['a', '']);
  assert.deepEqual(sourceLines('a'), ['a']);
  assert.deepEqual(sourceLines(''), ['']);
});

test('elapsed time includes seconds and does not wrap after a day', () => {
  assert.equal(elapsedTime(93601999), '+26:00:01');
});
