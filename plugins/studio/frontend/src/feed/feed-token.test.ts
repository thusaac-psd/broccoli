import assert from 'node:assert/strict';
import { test } from 'node:test';

import { FeedTokens, RENEW_BEFORE_MS } from './feed-token.ts';

function setup(fail = false) {
  let now = 0;
  let asks = 0;
  const tokens = new FeedTokens(
    async () => {
      asks += 1;
      if (fail) throw new Error('down');
      return { token: `t${asks}`, expires_in_secs: 600 };
    },
    () => now,
  );
  return {
    tokens,
    asks: () => asks,
    at: (ms: number) => {
      now = ms;
    },
  };
}

test('one token serves every ask until it nears its end', async () => {
  const s = setup();
  const [a, b] = await Promise.all([s.tokens.get(), s.tokens.get()]);
  assert.equal(a, 't1');
  assert.equal(b, 't1');
  assert.equal(s.asks(), 1);
  s.at(600_000 - RENEW_BEFORE_MS - 1);
  assert.equal(await s.tokens.get(), 't1');
  s.at(600_000 - RENEW_BEFORE_MS);
  assert.equal(await s.tokens.get(), 't2');
  assert.equal(s.asks(), 2);
});

test('a token that cannot be had is null, and asked for again next time', async () => {
  const s = setup(true);
  assert.equal(await s.tokens.get(), null);
  assert.equal(await s.tokens.get(), null);
  assert.equal(s.asks(), 2);
});
