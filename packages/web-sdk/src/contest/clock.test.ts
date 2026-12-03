import assert from 'node:assert/strict';
import { test } from 'node:test';

import { contestCountdown, submitClosesAt } from './clock.ts';

const MIN = 60_000;
const start = Date.parse('2026-01-02T00:00:00Z');
const at = (minute: number) => new Date(start + minute * MIN).toISOString();

/** A 300-minute contest that has paused for `pausedMinutes` so far. */
const contest = (
  phase: 'upcoming' | 'running' | 'ended',
  pausedMinutes: number,
  pausedSince: number | null = null,
) => ({
  phase,
  start_time: at(0),
  end_time: at(300),
  timeline: {
    ends_at: at(300 + pausedMinutes),
    paused_since: pausedSince === null ? null : at(pausedSince),
  },
});

test('the countdown runs to the start, then to the end', () => {
  assert.deepEqual(contestCountdown(contest('upcoming', 0), start - 5 * MIN), {
    kind: 'upcoming',
    remainingMs: 5 * MIN,
  });
  assert.deepEqual(contestCountdown(contest('running', 0), start + 60 * MIN), {
    kind: 'running',
    remainingMs: 240 * MIN,
    progress: 0.2,
  });
  assert.deepEqual(contestCountdown(contest('ended', 0), start + 400 * MIN), {
    kind: 'ended',
  });
});

test('a finished pause moves the end', () => {
  // Paused for 30 minutes before minute 90: at wall minute 90, 60 minutes
  // of contest time have run.
  assert.deepEqual(contestCountdown(contest('running', 30), start + 90 * MIN), {
    kind: 'running',
    remainingMs: 240 * MIN,
    progress: 0.2,
  });
});

test('a pause stops the countdown where it began, past the scheduled end too', () => {
  // Paused at minute 290 with 10 minutes left; still paused at minute 320.
  const paused = contest('running', 0, 290);
  for (const minute of [290, 300, 320]) {
    assert.deepEqual(contestCountdown(paused, start + minute * MIN), {
      kind: 'paused',
      remainingMs: 10 * MIN,
      progress: 290 / 300,
    });
  }
});

test('a pause never closes Submit, and a resume reopens it until the moved end', () => {
  // Paused at minute 100: Submit is not closed by the page.
  assert.equal(submitClosesAt(contest('running', 0, 100)), null);
  // Resumed after 30 minutes: open until minute 330, with no wait.
  assert.equal(submitClosesAt(contest('running', 30)), start + 330 * MIN);
});
