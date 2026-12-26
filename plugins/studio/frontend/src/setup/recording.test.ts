import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { Recording } from '../feed/types.ts';
import {
  deletesFootage,
  estimateOf,
  formatBytes,
  freePercent,
  recordingState,
  tight,
} from './recording.ts';

const view = (over: Partial<Recording> = {}): Recording => ({
  mode: 'both',
  chosen: true,
  retention_days: 30,
  keep_minutes: 30 * 24 * 60,
  window_start_ms: 1_000,
  window_end_ms: 9_000,
  in_window: true,
  recording_webcams: true,
  recording_screens: true,
  stopped_for_space: false,
  machines: 200,
  activity: false,
  estimates: { replays: 16.5e9, webcams: 540e9, screens: 810e9, both: 1350e9 },
  disk: { free_bytes: 2e12, total_bytes: 4e12, recorded_bytes: 0 },
  relay_heard_secs_ago: 1,
  due_ms: null,
  overdue: false,
  delete_pending: false,
  left_on: [],
  deleted_ms: null,
  deleted_by: null,
  playbacks: [],
  now_ms: 5_000,
  ...over,
});

test('sizes read in the unit that keeps them short', () => {
  assert.equal(formatBytes(0), '0 B');
  assert.equal(formatBytes(999), '999 B');
  assert.equal(formatBytes(12_345_678), '12.3 MB');
  assert.equal(formatBytes(640e9), '640 GB');
  assert.equal(formatBytes(1350e9), '1.4 TB');
  assert.equal(formatBytes(-5), '0 B');
});

test('the state says why nothing is recorded', () => {
  assert.equal(recordingState(view()), 'recording');
  assert.equal(recordingState(view({ mode: 'off' })), 'off');
  const idle = { recording_webcams: false, recording_screens: false };
  assert.equal(
    recordingState(view({ ...idle, now_ms: 500, in_window: false })),
    'before_window',
  );
  assert.equal(
    recordingState(view({ ...idle, now_ms: 9_500, in_window: false })),
    'after_window',
  );
  assert.equal(
    recordingState(view({ ...idle, stopped_for_space: true })),
    'no_space',
  );
  assert.equal(
    recordingState(view({ ...idle, delete_pending: true })),
    'deleting',
  );
});

test('an estimate is tight past four fifths of the free disk', () => {
  assert.equal(estimateOf(view(), 'off'), 0);
  assert.equal(estimateOf(view(), 'screens'), 810e9);
  // Replays hold their last minutes: what is on disk at any one time.
  assert.equal(estimateOf(view(), 'replays'), 16.5e9);
  assert.equal(tight(view(), 'replays'), false);
  assert.equal(tight(view(), 'both'), false);
  assert.equal(
    tight(
      view({
        disk: { free_bytes: 1.6e12, total_bytes: 4e12, recorded_bytes: 0 },
      }),
      'both',
    ),
    true,
  );
  assert.equal(tight(view({ disk: null }), 'both'), false);
  assert.equal(freePercent(view()), 50);
  assert.equal(freePercent(view({ disk: null })), null);
});

test('a setting that keeps files for less time deletes what is recorded', () => {
  const held = view({
    disk: { free_bytes: 2e12, total_bytes: 4e12, recorded_bytes: 4e11 },
  });
  assert.equal(deletesFootage(held, 'replays', 30), true);
  assert.equal(deletesFootage(held, 'both', 7), true);
  assert.equal(deletesFootage(held, 'webcams', 30), false);
  assert.equal(deletesFootage(held, 'both', 60), false);
  // Off keeps what is there for as long as it was to be kept.
  assert.equal(deletesFootage(held, 'off', 30), false);
  // Nothing recorded, nothing lost; a relay that has not said may hold some.
  assert.equal(deletesFootage(view(), 'replays', 30), false);
  assert.equal(
    deletesFootage(view({ disk: null, due_ms: 9_000 }), 'replays', 30),
    true,
  );
});
