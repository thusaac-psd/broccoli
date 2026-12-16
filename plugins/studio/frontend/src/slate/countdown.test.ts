import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { ClockView } from '../clock.ts';
import { countParts, dayParts, ringShare } from './countdown.ts';

const view = (state: ClockView['state'], leftMs: number): ClockView => ({
  state,
  leftMs,
  elapsedMs: 0,
  toHoldMs: null,
});

test('a count shows hours only while there is one, rounded up to the second', () => {
  assert.deepEqual(countParts(65_001), [
    { unit: 'minutes', value: '01' },
    { unit: 'seconds', value: '06' },
  ]);
  assert.deepEqual(
    countParts(3_600_000 + 2_000).map((p) => p.value),
    ['1', '00', '02'],
  );
  assert.deepEqual(
    countParts(-5).map((p) => p.value),
    ['00', '00'],
  );
  assert.deepEqual(
    dayParts(9, 5).map((p) => p.value),
    ['09', '05'],
  );
});

test('a ring empties over its span to the start, and over the contest after', () => {
  assert.equal(
    ringShare('to_start', view('before', 30 * 60_000), 18_000, 15),
    1,
  );
  assert.equal(
    ringShare('to_start', view('before', 5 * 60_000), 18_000, 10),
    0.5,
  );
  assert.equal(
    ringShare('to_start', view('running', 9_000_000), 18_000, 10),
    0,
  );
  assert.equal(ringShare('to_end', view('before', 60_000), 18_000, 10), 1);
  assert.equal(
    ringShare('contest', view('running', 9_000_000), 18_000, 10),
    0.5,
  );
  assert.equal(ringShare('to_end', view('ended', 0), 18_000, 10), 0);
  assert.equal(ringShare('local', view('running', 1), 18_000, 10), null);
});
