import assert from 'node:assert/strict';
import { test } from 'node:test';

import { LIMITS } from '../contract.gen.ts';
import {
  ASK_TIMEOUT_MS,
  CLIP_TIMEOUT_MS,
  holdsClip,
  readyInMs,
  REPLAY_READY_MS,
  rfc3339,
} from './clip.ts';

test('the server waits out the slowest fetch of a clip before it ends a replay', () => {
  // The token, the relay's list and the clip, and two seconds for the
  // overlay to hear of the take and report the end.
  assert.ok(
    2 * ASK_TIMEOUT_MS + CLIP_TIMEOUT_MS + 2_000 <= LIMITS.REPLAY_SLACK_MS,
  );
});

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

test('a clip plays from the one stretch that holds all of it', () => {
  // Recorded from 0 s to 60 s, the clip from 45 s to 55 s.
  const from = AT + 45_000;
  assert.equal(holdsClip([stretch(0, 60)], from), true);
  assert.equal(holdsClip([stretch(45, 10)], from), true);
  // The webcam dropped after the clip: what was recorded still plays.
  assert.equal(holdsClip([stretch(0, 56)], from), true);
  // The drop before the clip leaves it whole.
  assert.equal(holdsClip([stretch(0, 30), stretch(31, 29)], from), true);
});

test('a clip no stretch holds all of plays nothing', () => {
  const from = AT + 45_000;
  // A drop at 50 s splits the recording inside the clip.
  assert.equal(holdsClip([stretch(0, 50), stretch(51, 9)], from), false);
  // The webcam dropped before the clip's end, or before all of it.
  assert.equal(holdsClip([stretch(0, 54)], from), false);
  assert.equal(holdsClip([stretch(0, 40)], from), false);
  // Recording began after the clip's start.
  assert.equal(holdsClip([stretch(46, 14)], from), false);
  // Nothing recorded, or nothing that reads as time.
  assert.equal(holdsClip([], from), false);
  assert.equal(holdsClip([{ start: 'soon', duration: 60 }], from), false);
});
