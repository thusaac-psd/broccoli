import assert from 'node:assert/strict';
import { test } from 'node:test';

import { DROPPING, streamShowing, StreamWatch } from './stream-health.ts';

const status = (
  total: number,
  skipped: number,
  bytes: number,
  extra: { outputActive?: boolean; outputReconnecting?: boolean } = {},
) => ({
  outputActive: true,
  outputReconnecting: false,
  outputTotalFrames: total,
  outputSkippedFrames: skipped,
  outputBytes: bytes,
  ...extra,
});

test('a live stream reads its bitrate and the frames dropped over the last minute', () => {
  const watch = new StreamWatch();
  watch.read(status(0, 0, 0), 0);
  const health = watch.read(status(60, 0, 1_500_000), 2_000);
  assert.equal(health.state, 'live');
  assert.equal(health.kbps, 6_000);
  assert.equal(health.dropped, 0);
  assert.equal(streamShowing(health), 'stream live 6000 kbps');

  // A burst of skips falls out of the window a minute later.
  let at = 2_000;
  let total = 60;
  let skipped = 0;
  for (let i = 0; i < 10; i += 1) {
    at += 2_000;
    total += 60;
    skipped += 3;
    watch.read(status(total, skipped, at * 750), at);
  }
  const dropping = watch.read(
    status(total + 60, skipped, (at + 2_000) * 750),
    at + 2_000,
  );
  assert.ok(dropping.dropped >= DROPPING, String(dropping.dropped));
  assert.match(streamShowing(dropping), /% dropped$/);
  for (let i = 0; i < 40; i += 1) {
    at += 2_000;
    total += 60;
    watch.read(status(total, skipped, at * 750), at);
  }
  assert.equal(
    watch.read(status(total + 60, skipped, at * 750), at + 2_000).dropped,
    0,
  );
});

test('a stopped or reconnecting stream says so, and a restart counts afresh', () => {
  const watch = new StreamWatch();
  watch.read(status(1_000, 500, 0), 0);
  assert.equal(
    watch.read(status(0, 0, 0, { outputActive: false }), 2_000).state,
    'off',
  );
  assert.equal(
    watch.read(status(60, 0, 0, { outputReconnecting: true }), 4_000).state,
    'reconnecting',
  );
  assert.equal(watch.read(status(120, 0, 0), 6_000).dropped, 0);
  assert.equal(streamShowing(null), 'obs unreachable');
});
