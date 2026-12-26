import assert from 'node:assert/strict';
import test from 'node:test';

import { attendanceExpected } from './attendance.ts';

const at = (minutes: number) =>
  Date.parse('2026-06-01T09:00:00Z') + minutes * 60_000;
const iso = (minutes: number) => new Date(at(minutes)).toISOString();

const contest = (timeline: {
  ends_at: number;
  closes_at?: number;
  paused_since?: number;
  held_since?: number;
}) => ({
  start_time: iso(0),
  timeline: {
    ends_at: iso(timeline.ends_at),
    closes_at: iso(timeline.closes_at ?? timeline.ends_at),
    paused_since:
      timeline.paused_since === undefined ? null : iso(timeline.paused_since),
    held_since:
      timeline.held_since === undefined ? null : iso(timeline.held_since),
  },
});

test('contestants are expected from an hour before the start until the last of them is done', () => {
  const plain = contest({ ends_at: 300 });
  assert.equal(attendanceExpected(plain, at(-61)), false);
  assert.equal(attendanceExpected(plain, at(-60)), true);
  assert.equal(attendanceExpected(plain, at(299)), true);
  assert.equal(attendanceExpected(plain, at(300)), false);
  // A finished pause moved the end, and one team has extra time past it.
  const late = contest({ ends_at: 320, closes_at: 350 });
  assert.equal(attendanceExpected(late, at(349)), true);
  assert.equal(attendanceExpected(late, at(350)), false);
});

test('a pause that still stands moves the end with it', () => {
  for (const pause of [{ paused_since: 290 }, { held_since: 290 }]) {
    const paused = contest({ ends_at: 300, ...pause });
    assert.equal(attendanceExpected(paused, at(310)), true);
  }
});
