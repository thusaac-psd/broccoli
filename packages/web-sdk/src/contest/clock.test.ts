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

test('a late contestant counts down to their own start, then their own end', () => {
  // Starts 30 minutes late; a pause from minute 100 to 110 is theirs too.
  const own = { starts_at: at(30), ends_at: at(340) };
  const running = {
    ...contest('running', 10),
    timeline: { ...contest('running', 10).timeline, closes_at: at(340) },
  };
  assert.deepEqual(contestCountdown(running, start + 10 * MIN, own), {
    kind: 'upcoming',
    remainingMs: 20 * MIN,
  });
  assert.deepEqual(contestCountdown(running, start + 190 * MIN, own), {
    kind: 'running',
    remainingMs: 150 * MIN,
    progress: 0.5,
  });
  // Everyone else is done; they are not.
  assert.equal(contestCountdown(running, start + 320 * MIN).kind, 'ended');
  assert.equal(
    contestCountdown(running, start + 320 * MIN, own).kind,
    'running',
  );
  assert.deepEqual(contestCountdown(running, start + 340 * MIN, own), {
    kind: 'ended',
  });
  assert.equal(submitClosesAt(running, own), start + 340 * MIN);
  // A pause stops their clock at their time left.
  const paused = contest('running', 10, 200);
  assert.deepEqual(contestCountdown(paused, start + 250 * MIN, own), {
    kind: 'paused',
    remainingMs: 140 * MIN,
    progress: 160 / 300,
  });
  assert.equal(submitClosesAt(paused, own), null);
  // Before the contest starts, theirs has not either.
  assert.equal(
    contestCountdown(contest('upcoming', 0), start - MIN, own).kind,
    'upcoming',
  );
});

test('an on-time contestant past their own end reads ended while a later starter runs', () => {
  const late = {
    ...contest('running', 0),
    timeline: { ends_at: at(300), closes_at: at(330), paused_since: null },
  };
  assert.deepEqual(contestCountdown(late, start + 310 * MIN), {
    kind: 'ended',
  });
  assert.deepEqual(contestCountdown(late, start + 290 * MIN), {
    kind: 'running',
    remainingMs: 10 * MIN,
    progress: 290 / 300,
  });
});

test('extra time moves only the contestant end, and their progress runs over their own length', () => {
  const window = { starts_at: at(0), ends_at: at(330), extra_ms: 30 * MIN };
  assert.deepEqual(
    contestCountdown(contest('running', 0), start + 165 * MIN, window),
    { kind: 'running', remainingMs: 165 * MIN, progress: 0.5 },
  );
  assert.equal(
    submitClosesAt(contest('running', 0), window),
    start + 330 * MIN,
  );
});

test('a pause of their own stops their countdown and leaves Submit to the server', () => {
  const window = {
    starts_at: at(0),
    ends_at: at(300),
    paused_since: at(100),
  };
  assert.deepEqual(
    contestCountdown(contest('running', 0), start + 140 * MIN, window),
    { kind: 'paused', remainingMs: 200 * MIN, progress: 1 / 3 },
  );
  assert.equal(submitClosesAt(contest('running', 0), window), null);
});

test('their own pause and the contest pause stop the clock at the earlier of the two', () => {
  const window = {
    starts_at: at(0),
    ends_at: at(300),
    paused_since: at(120),
  };
  assert.deepEqual(
    contestCountdown(contest('running', 0, 100), start + 140 * MIN, window),
    { kind: 'paused', remainingMs: 200 * MIN, progress: 1 / 3 },
  );
});
