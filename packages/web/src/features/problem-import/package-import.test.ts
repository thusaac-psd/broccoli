import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  batchLabels,
  clashingLabels,
  fileSize,
  readiness,
  statementLanguage,
} from './package-import.ts';

test('a package imports the statement asked for, else the UI language, else English', () => {
  assert.equal(statementLanguage(['en', 'ru'], 'ru', 'en'), 'ru');
  assert.equal(statementLanguage(['en', 'zh'], undefined, 'zh-CN'), 'zh');
  assert.equal(statementLanguage(['ru', 'en'], 'de', 'fr'), 'en');
  assert.equal(statementLanguage(['ru', 'uk'], undefined, 'fr'), 'ru');
  assert.equal(statementLanguage([], undefined, 'en'), undefined);
});

test('errors block a package and warnings ask for a look', () => {
  assert.equal(readiness(false, []), 'blocked');
  assert.equal(
    readiness(true, [{ level: 'info' }, { level: 'warning' }]),
    'attention',
  );
  assert.equal(readiness(true, [{ level: 'info' }]), 'clean');
});

test('a batch takes the next free labels and clashes are found', () => {
  assert.deepEqual(batchLabels(new Set(['A', 'C']), 3), ['B', 'D', 'E']);
  assert.deepEqual(
    [...clashingLabels(new Set(['A']), ['A', 'B', 'B ', ''])],
    ['A', 'B'],
  );
});

test('sizes read short', () => {
  assert.equal(fileSize(512), '512 B');
  assert.equal(fileSize(3.4 * 1024 * 1024), '3.4 MB');
  assert.equal(fileSize(42 * 1024), '42 KB');
});
