import assert from 'node:assert/strict';
import { test } from 'node:test';

import { feedUrl, RETRY_LAST_MS, retryDelay } from './whep.ts';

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

test("a team's feed lives at its contest, username and kind on the relay", () => {
  assert.equal(
    feedUrl('http://10.0.0.5:8889', 7, 'team 1/x', 'screen'),
    'http://10.0.0.5:8889/c7/team%201%2Fx/screen/whep',
  );
});
