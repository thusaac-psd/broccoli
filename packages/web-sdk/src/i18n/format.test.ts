import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  formatDateTime,
  formatList,
  formatRelativeSeconds,
  formatRelativeTime,
  readsAsNow,
} from './format.ts';

// Absolute times are shown in the machine's zone; pin it.
process.env.TZ = 'UTC';

const AT = Date.UTC(2026, 10, 14, 0, 9);

test('date-times follow the UI locale, not a hand-built pattern', () => {
  const zh = formatDateTime(AT, 'zh-CN');
  assert.match(zh, /2026年11月14日/);
  assert.match(zh, /00:09/);
  const en = formatDateTime(AT, 'en');
  assert.match(en, /Nov 14, 2026/);
});

test('every date-time names its time zone, in every locale', () => {
  assert.match(formatDateTime(AT, 'en'), /(UTC|GMT)/);
  assert.match(formatDateTime(AT, 'zh-CN'), /(UTC|GMT)/);
});

test('relative times use the locale plural rules and say now for a fresh one', () => {
  assert.equal(formatRelativeSeconds(-86_400, 'en'), 'yesterday');
  assert.equal(formatRelativeSeconds(-3 * 86_400, 'en'), '3 days ago');
  assert.equal(formatRelativeSeconds(-60, 'en'), '1 minute ago');
  assert.equal(formatRelativeSeconds(2 * 3_600, 'en'), 'in 2 hours');
  assert.equal(formatRelativeSeconds(-5, 'en'), 'now');
  assert.equal(formatRelativeSeconds(-5, 'zh-CN'), '现在');
  assert.equal(formatRelativeSeconds(-180, 'zh-CN'), '3分钟前');
});

test('a relative time reads as now exactly when it is formatted as now', () => {
  for (const offset of [0, -5, -44, 44, -45, -60, -3_600, 86_400]) {
    assert.equal(
      readsAsNow(offset),
      formatRelativeSeconds(offset, 'en') === 'now',
      String(offset),
    );
  }
});

test('relative time is measured against the clock it is given', () => {
  assert.equal(
    formatRelativeTime(new Date(AT).toISOString(), AT + 7_200_000, 'en'),
    '2 hours ago',
  );
});

test('a list is joined as the locale lists names', () => {
  assert.equal(formatList(['server-2'], 'en'), 'server-2');
  assert.equal(formatList(['a', 'b'], 'en'), 'a and b');
  assert.equal(formatList(['a', 'b', 'c'], 'en'), 'a, b, and c');
  assert.equal(formatList(['a', 'b'], 'zh-CN'), 'a和b');
});
