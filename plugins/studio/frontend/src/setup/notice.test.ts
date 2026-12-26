import assert from 'node:assert/strict';
import { test } from 'node:test';

import { noticeKey, noticeText } from './notice.ts';

test('contestants are told what is recorded, or that feeds go live only', () => {
  assert.equal(
    noticeKey({ capture: true, mode: 'both' }),
    'studio.notice.both',
  );
  assert.equal(
    noticeKey({ capture: true, mode: 'screens' }),
    'studio.notice.screens',
  );
  // No machine captures, so nothing is shown or recorded, whatever is set.
  for (const mode of ['both', 'replays', 'webcams', 'screens'] as const)
    assert.equal(noticeKey({ capture: false, mode }), null);
  assert.equal(
    noticeKey({ capture: true, mode: 'webcams' }),
    'studio.notice.webcams',
  );
  assert.equal(
    noticeKey({ capture: true, mode: 'replays' }),
    'studio.notice.replays',
  );
  assert.equal(noticeKey({ capture: true, mode: 'off' }), 'studio.notice.live');
  assert.equal(noticeKey({ capture: false, mode: 'off' }), null);
});

test('the line adds the screen activity sentence only while machines count it', () => {
  const t = (key: string, params?: Record<string, string | number>) =>
    key === 'studio.notice.withActivity'
      ? `${params?.notice} +activity`
      : `${key}:${params?.days}:${params?.minutes}`;
  const notice = {
    capture: true,
    mode: 'both' as const,
    retention_days: 14,
    activity: false,
  };
  assert.equal(noticeText(t, notice), 'studio.notice.both:14:10');
  assert.equal(
    noticeText(t, { ...notice, activity: true }),
    'studio.notice.both:14:10 +activity',
  );
  assert.equal(
    noticeText(t, { ...notice, mode: 'off', activity: true }),
    'studio.notice.live:14:10 +activity',
  );
  // No machine captures: no line, and nothing about activity.
  assert.equal(
    noticeText(t, { ...notice, capture: false, mode: 'off', activity: true }),
    '',
  );
  assert.equal(
    noticeText(t, { ...notice, capture: false, activity: true }),
    '',
  );
});
