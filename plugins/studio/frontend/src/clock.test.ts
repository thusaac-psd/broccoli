import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  contestClock,
  elapsedAtMs,
  formatClock,
  lengthParts,
} from './clock.ts';
import type { ScreenContest } from './feed/types.ts';

const at = (minute: number) =>
  new Date(Date.UTC(2027, 4, 1, 8, 0) + minute * 60_000).toISOString();

const contest = (
  endsAt: string,
  pausedSince: string | null = null,
): ScreenContest => ({
  id: 1,
  title: 'Finals',
  contest_type: 'any',
  start_time: at(0),
  end_time: at(300),
  phase: 'during',
  timeline: { ends_at: endsAt, paused_since: pausedSince },
});

test('the clock counts the contest time left, and down to the hold', () => {
  const view = contestClock(contest(at(300)), Date.parse(at(200)), 240 * 60);
  assert.equal(view.state, 'running');
  assert.equal(view.leftMs, 100 * 60_000);
  assert.equal(view.toHoldMs, 40 * 60_000);
  // In the hold there is nothing to count down to.
  const frozen = contestClock(contest(at(300)), Date.parse(at(250)), 240 * 60);
  assert.equal(frozen.toHoldMs, null);
});

test('a pause stops the clock where it was', () => {
  // Paused at wall minute 100 and still paused at 130: the end has moved
  // with the pause, and the time left is what it was at the pause.
  const view = contestClock(
    contest(at(330), at(100)),
    Date.parse(at(130)),
    240 * 60,
  );
  assert.equal(view.state, 'paused');
  assert.equal(view.leftMs, 230 * 60_000);
  assert.equal(view.elapsedMs, 70 * 60_000);
  assert.equal(view.toHoldMs, 170 * 60_000);
});

test('before the start it counts down to it, and after the end it stops', () => {
  const before = contestClock(contest(at(300)), Date.parse(at(-12.5)));
  assert.equal(before.state, 'before');
  assert.equal(formatClock(before.leftMs), '12:30');
  const after = contestClock(contest(at(300)), Date.parse(at(301)));
  assert.equal(after.state, 'ended');
  assert.equal(after.leftMs, 0);
});

test('a clock reads h:mm:ss, or mm:ss under an hour', () => {
  assert.equal(formatClock(4_663_000), '1:17:43');
  assert.equal(formatClock(1_063_000), '17:43');
  assert.equal(formatClock(1), '00:01');
  assert.equal(formatClock(-5), '00:00');
});

test('a length reads as whole hours and minutes, to the nearest minute', () => {
  assert.deepEqual(lengthParts(5 * 3600), { hours: 5, minutes: 0 });
  assert.deepEqual(lengthParts(4.5 * 3600 + 29), { hours: 4, minutes: 30 });
  assert.deepEqual(lengthParts(45 * 60 + 31), { hours: 0, minutes: 46 });
  assert.deepEqual(lengthParts(-10), { hours: 0, minutes: 0 });
});

test('a moment a little while back reads its own contest time, a pause since included', () => {
  // 200 minutes in, a moment 10 s ago was 10 s less.
  assert.equal(
    elapsedAtMs(
      contest(at(300)),
      Date.parse(at(200)),
      Date.parse(at(200)) - 10_000,
    ),
    200 * 60_000 - 10_000,
  );
  // Paused at 200 for 2 minutes: a moment 10 s before the pause, read in
  // the pause, is still 10 s before the clock stopped.
  assert.equal(
    elapsedAtMs(
      contest(at(300), at(200)),
      Date.parse(at(202)),
      Date.parse(at(200)) - 10_000,
    ),
    200 * 60_000 - 10_000,
  );
});
