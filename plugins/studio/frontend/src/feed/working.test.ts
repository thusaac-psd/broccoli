import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  MARK_OFF_MS,
  MARK_ON_MS,
  markedTeams,
  nextRuns,
  type Runs,
} from './working.ts';

const S = 1_000;

/** Reads every 10 s from 0, listing `at(t)` at each, and the marks drawn
    each second up to `until`. */
function play(listed: (t: number) => number[] | null, until: number) {
  let runs: Runs = new Map();
  const marks: Record<number, number[]> = {};
  for (let t = 0; t <= until; t += S) {
    if (t % (10 * S) === 0) {
      const list = listed(t);
      runs = nextRuns(runs, list === null ? null : new Set(list), t);
    }
    marks[t] = [...markedTeams(runs, t)];
  }
  return marks;
}

test('a team is marked only after 20 s at work, and keeps it 20 s after', () => {
  // Team 7 at work from 10 s to 60 s.
  const marks = play((t) => (t >= 10 * S && t < 60 * S ? [7] : []), 120 * S);
  assert.deepEqual(marks[29 * S], []);
  assert.deepEqual(marks[10 * S + MARK_ON_MS], [7]);
  assert.deepEqual(marks[59 * S], [7]);
  // Off the list at 60 s: still marked until 80 s.
  assert.deepEqual(marks[60 * S + MARK_OFF_MS - S], [7]);
  assert.deepEqual(marks[60 * S + MARK_OFF_MS], []);
  assert.deepEqual(marks[120 * S], []);
});

test('a team that hovers in and out never shows, and a short gap keeps the mark', () => {
  // Listed every other read: never 20 s in a row.
  const hover = play((t) => ((t / (10 * S)) % 2 === 1 ? [7] : []), 200 * S);
  for (const t of Object.keys(hover)) assert.deepEqual(hover[Number(t)], []);
  // Marked, then off the list for one read (10 s), then back: the mark
  // stays through the gap and after it, without waiting 20 s again.
  const gap = play((t) => (t === 40 * S ? [] : [7]), 100 * S);
  for (let t = 20; t <= 100; t++) assert.deepEqual(gap[t * S], [7], `${t} s`);
});

test('no fresh list is no work: the mark goes as for a team that stopped', () => {
  const marks = play((t) => (t < 50 * S ? [7, 9] : null), 100 * S);
  assert.deepEqual(marks[45 * S], [7, 9]);
  assert.deepEqual(marks[69 * S], [7, 9]);
  assert.deepEqual(marks[70 * S], []);
});

test('each team keeps its own run', () => {
  const marks = play(
    (t) => [...(t >= 0 ? [3] : []), ...(t >= 30 * S ? [4] : [])],
    60 * S,
  );
  assert.deepEqual(marks[20 * S], [3]);
  assert.deepEqual(marks[49 * S], [3]);
  assert.deepEqual(marks[50 * S].sort(), [3, 4]);
});
