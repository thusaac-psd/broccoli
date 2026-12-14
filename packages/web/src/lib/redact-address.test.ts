import assert from 'node:assert/strict';
import { test } from 'node:test';

import { withoutAddressFragment, withoutFragment } from './redact-address.ts';

test('a reported address keeps no fragment', () => {
  assert.equal(
    withoutFragment(
      'https://c.example/screen/contests/3/board#key=bk_x&lang=zh-CN',
    ),
    'https://c.example/screen/contests/3/board',
  );
  assert.equal(
    withoutFragment('https://c.example/a?b=1'),
    'https://c.example/a?b=1',
  );
});

test('a reported message or stack keeps no fragment', () => {
  const hash = '#key=bk_secret&lang=zh-CN';
  const stack = `Error: at https://c.example/screen/x${hash}\n  key=bk_secret&lang=zh-CN`;
  const clean = withoutAddressFragment(stack, hash);
  assert.ok(!clean.includes('bk_secret'), clean);
  assert.equal(withoutAddressFragment('nothing here', ''), 'nothing here');
});
