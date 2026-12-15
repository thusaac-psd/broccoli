import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  blockedByHttps,
  clockOf,
  listUrl,
  playUrl,
  spansDays,
  spansOf,
} from './playback.ts';

test("the relay's list becomes stretches, oldest first", () => {
  const spans = spansOf([
    { start: '2026-12-15T10:00:00.5Z', duration: 30, url: 'x' },
    { start: '2026-12-15T09:00:00Z', duration: 3600.25 },
  ]);
  assert.deepEqual(
    spans.map((span) => [span.start, span.secs]),
    [
      ['2026-12-15T09:00:00Z', 3600.25],
      ['2026-12-15T10:00:00.5Z', 30],
    ],
  );
  assert.deepEqual(spansOf([]), []);
});

test('an answer that is not a list of stretches is an error', () => {
  assert.throws(() => spansOf({ error: 'x' }));
  assert.throws(() => spansOf([{ start: 'yesterday', duration: 1 }]));
  assert.throws(() => spansOf([{ start: '2026-12-15T09:00:00Z' }]));
  assert.throws(() => spansOf([null]));
});

test('a stretch plays from an offset to its end, with the token in the query', () => {
  const [span] = spansOf([{ start: '2026-12-15T09:00:00Z', duration: 600 }]);
  const url = new URL(
    playUrl('http://10.0.0.5:9996', 'c1/u2/cam', span, 120, 'f00d'),
  );
  assert.equal(url.origin + url.pathname, 'http://10.0.0.5:9996/get');
  assert.equal(url.searchParams.get('path'), 'c1/u2/cam');
  assert.equal(url.searchParams.get('start'), '2026-12-15T09:02:00.000Z');
  assert.equal(url.searchParams.get('duration'), '480');
  assert.equal(url.searchParams.get('format'), 'fmp4');
  assert.equal(url.searchParams.get('token'), 'f00d');
  // An offset past the end plays the last second.
  const end = new URL(playUrl('http://r', 'p', span, 9999, 't'));
  assert.equal(end.searchParams.get('duration'), '1');
  assert.equal(
    listUrl('http://r:9996', 'c1/u2/screen', 'ab'),
    'http://r:9996/list?path=c1%2Fu2%2Fscreen&token=ab',
  );
});

test('lengths read as a clock', () => {
  assert.equal(clockOf(0), '0:00');
  assert.equal(clockOf(65.9), '1:05');
  assert.equal(clockOf(3729), '1:02:09');
});

test('stretches past midnight need their day shown', () => {
  const utcDay = (ms: number) => new Date(ms).toISOString().slice(0, 10);
  const day = spansOf([
    { start: '2026-12-15T09:00:00Z', duration: 3600 },
    { start: '2026-12-15T13:00:00Z', duration: 600 },
  ]);
  assert.equal(spansDays(day, utcDay), false);
  assert.equal(spansDays([], utcDay), false);
  // One stretch that runs past midnight is enough.
  const late = spansOf([{ start: '2026-12-15T23:30:00Z', duration: 3600 }]);
  assert.equal(spansDays(late, utcDay), true);
  const two = spansOf([
    { start: '2026-12-15T09:00:00Z', duration: 60 },
    { start: '2026-12-16T09:00:00Z', duration: 60 },
  ]);
  assert.equal(spansDays(two, utcDay), true);
});

test('an https page can not play an http relay', () => {
  assert.equal(blockedByHttps('https:', 'http://10.0.0.5:9996'), true);
  assert.equal(blockedByHttps('http:', 'http://10.0.0.5:9996'), false);
  assert.equal(blockedByHttps('https:', 'https://relay.lab:9996'), false);
});
