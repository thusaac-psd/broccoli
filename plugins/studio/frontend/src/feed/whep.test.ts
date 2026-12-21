import assert from 'node:assert/strict';
import { test } from 'node:test';

import { feedUrl, RETRY_LAST_MS, retryDelay, smallCopyOf } from './whep.ts';

test('a feed is asked for again sooner at first, then every ten seconds', () => {
  assert.deepEqual([0, 1, 2, 3, 4, 50].map(retryDelay), [
    1_000,
    2_000,
    5_000,
    RETRY_LAST_MS,
    RETRY_LAST_MS,
    RETRY_LAST_MS,
  ]);
});

test("a team's feed lives at its contest, user id and kind on the relay", () => {
  assert.equal(
    feedUrl('http://10.0.0.5:8889', 7, 42, 'screen'),
    'http://10.0.0.5:8889/c7/u42/screen/whep',
  );
});

test('a full feed’s small copy is the same path with -thumb', () => {
  const full = feedUrl('https://relay.test', 3, 41, 'screen');
  assert.equal(
    smallCopyOf(full),
    'https://relay.test/c3/u41/screen-thumb/whep',
  );
  assert.equal(
    smallCopyOf(feedUrl('https://relay.test', 3, 41, 'cam')),
    'https://relay.test/c3/u41/cam-thumb/whep',
  );
  const thumb = feedUrl('https://relay.test', 3, 41, 'cam-thumb');
  assert.equal(smallCopyOf(thumb), thumb);
});
