import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { ClockView } from '../clock.ts';
import {
  countParts,
  countPassed,
  dayParts,
  gone,
  ringShare,
} from './countdown.ts';

const view = (
  state: ClockView['state'],
  leftMs: number,
  elapsedMs = 0,
): ClockView => ({
  state,
  leftMs,
  elapsedMs,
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
    ringShare('to_end', view('running', 9_000_000), 18_000, 10),
    0.5,
  );
  assert.equal(ringShare('to_end', view('ended', 0), 18_000, 10), 0);
  assert.equal(ringShare('local', view('running', 1), 18_000, 10), null);
});

test('a ring of the time run fills over the contest', () => {
  assert.equal(ringShare('contest', view('before', 60_000), 18_000, 10), 0);
  assert.equal(
    ringShare('contest', view('running', 13_500_000, 4_500_000), 18_000, 10),
    0.25,
  );
});

test('a countdown to the start has passed from the start on, paused or ended too', () => {
  assert.equal(countPassed('to_start', view('before', 1)), false);
  for (const state of ['running', 'paused', 'ended'] as const) {
    assert.equal(countPassed('to_start', view(state, 0)), true);
  }
});

test('a count to the end, or through the contest, passes only at the end', () => {
  for (const mode of ['to_end', 'contest'] as const) {
    assert.equal(countPassed(mode, view('before', 1)), false);
    assert.equal(countPassed(mode, view('running', 1)), false);
    assert.equal(countPassed(mode, view('paused', 1)), false);
    assert.equal(countPassed(mode, view('ended', 0)), true);
  }
  assert.equal(countPassed('local', view('ended', 0)), false);
});

test('a label leaves at its moment and a label with none stays', () => {
  assert.equal(gone('start', view('before', 1)), false);
  assert.equal(gone('start', view('running', 1)), true);
  assert.equal(gone('end', view('running', 1)), false);
  assert.equal(gone('end', view('ended', 0)), true);
  assert.equal(gone(undefined, view('ended', 0)), false);
});
