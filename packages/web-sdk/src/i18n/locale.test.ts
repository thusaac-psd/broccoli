import assert from 'node:assert/strict';
import { test } from 'node:test';

import { pickLocale } from './locale.ts';

const AVAILABLE = ['en', 'zh-CN'];

test('a browser that prefers Chinese gets Chinese until the user picks', () => {
  assert.equal(
    pickLocale(null, ['zh-CN', 'zh', 'en'], AVAILABLE, 'en'),
    'zh-CN',
  );
  assert.equal(pickLocale(undefined, ['zh-cn'], AVAILABLE, 'en'), 'zh-CN');
});

test('a language the UI has in another region is closer than the default', () => {
  assert.equal(pickLocale(null, ['zh'], AVAILABLE, 'en'), 'zh-CN');
  assert.equal(pickLocale(null, ['zh-Hans-CN'], AVAILABLE, 'en'), 'zh-CN');
  assert.equal(pickLocale(null, ['en-GB', 'zh-CN'], AVAILABLE, 'en'), 'en');
});

test('the browser order decides, and an exact match beats a region match', () => {
  assert.equal(
    pickLocale(null, ['fr', 'zh-TW', 'en'], AVAILABLE, 'en'),
    'zh-CN',
  );
  assert.equal(
    pickLocale(null, ['pt-BR'], ['en', 'pt-PT', 'pt-BR'], 'en'),
    'pt-BR',
  );
});

test('the user’s own pick wins over the browser', () => {
  assert.equal(pickLocale('en', ['zh-CN'], AVAILABLE, 'en'), 'en');
});

test('without a pick or a language the UI has, the default is used', () => {
  assert.equal(pickLocale(null, ['fr', 'de'], AVAILABLE, 'en'), 'en');
  assert.equal(pickLocale(null, [], AVAILABLE, 'en'), 'en');
  assert.equal(pickLocale('undefined', [], AVAILABLE, 'en'), 'en');
  assert.equal(pickLocale('', ['zh-CN'], AVAILABLE, 'en'), 'zh-CN');
});

test('the rule runs on its own, as the page’s first script runs it', () => {
  // The document's language is set before the app loads by the source of
  // `pickLocale`, so it must refer to nothing outside itself.
  const standalone = new Function(
    `return (${pickLocale.toString()});`,
  )() as typeof pickLocale;
  assert.equal(standalone(null, ['zh'], AVAILABLE, 'en'), 'zh-CN');
  assert.equal(standalone('en', ['zh'], AVAILABLE, 'en'), 'en');
});
