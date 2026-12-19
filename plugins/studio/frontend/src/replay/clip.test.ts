import assert from 'node:assert/strict';
import { test } from 'node:test';

import { clipIn, readyInMs, REPLAY_READY_MS, rfc3339 } from './clip.ts';

const AT = Date.parse('2026-12-18T20:00:00Z');
const stretch = (fromS: number, seconds: number) => ({
  start: rfc3339(AT + fromS * 1000),
  duration: seconds,
});

test('a replay is ready once the seconds after its verdict are recorded', () => {
  assert.equal(readyInMs(1_000, 1_000), REPLAY_READY_MS);
  assert.equal(readyInMs(1_000, 1_000 + REPLAY_READY_MS - 1), 1);
  assert.equal(readyInMs(1_000, 1_000 + REPLAY_READY_MS), 0);
  assert.equal(readyInMs(1_000, 90_000), 0);
});

test('the clip counts the verdict age back from the end of the recording', () => {
  // Recorded from 0 s to 60 s; the verdict was 12 s ago: at 48 s, so the
  // clip starts at 45 s.
  assert.equal(clipIn([stretch(0, 60)], 12_000), AT + 45_000);
  // Whatever the relay's clock reads, only the age counts.
  assert.equal(clipIn([stretch(600, 60)], 12_000), AT + 645_000);
});

test('a clip one stretch does not hold all of plays nothing', () => {
  // A drop at 50 s splits the recording inside the clip (45 s to 55 s).
  assert.equal(clipIn([stretch(0, 50), stretch(51, 9)], 12_000), null);
  // Recording began after the clip's start.
  assert.equal(clipIn([stretch(46, 14)], 12_000), null);
  // The drop before the clip leaves it whole.
  assert.equal(clipIn([stretch(0, 30), stretch(31, 29)], 12_000), AT + 45_000);
  // Nothing recorded, or nothing that reads as time.
  assert.equal(clipIn([], 12_000), null);
  assert.equal(clipIn([{ start: 'soon', duration: 60 }], 12_000), null);
});
