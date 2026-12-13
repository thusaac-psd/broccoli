import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  isScreenPath,
  screenKey,
  screenLocale,
  screenParams,
} from './params.ts';

test('a screen reads its key and language from the fragment', () => {
  const params = screenParams('#key=bk_abc%2B1&lang=zh-CN');
  assert.equal(screenKey(params), 'bk_abc+1');
  assert.equal(screenLocale(params), 'zh-CN');
});

test('a fragment without them gives none', () => {
  for (const hash of ['', '#', '#key=&lang=%20', '#other=1']) {
    const params = screenParams(hash);
    assert.equal(screenKey(params), null, hash);
    assert.equal(screenLocale(params), null, hash);
  }
});

test('only an address under /screen/ is a screen page', () => {
  assert.equal(isScreenPath('/screen/contests/3/board'), true);
  assert.equal(isScreenPath('/screen'), false);
  assert.equal(isScreenPath('/contests/3/screen/board'), false);
});
