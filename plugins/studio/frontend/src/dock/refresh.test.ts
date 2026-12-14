import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  FIRST_WAIT_MS,
  Reloader,
  SILENT_FOR_MS,
  type SourceHealth,
  sourcesInObs,
} from './refresh.ts';

test('the browser sources of this contest are known by the name they report', () => {
  const inObs = sourcesInObs(
    [
      {
        inputName: 'Overlay',
        url: 'http://c.lan/screen/contests/3/program#key=bk_x&source=program%40obs-main',
      },
      {
        inputName: 'Check',
        url: 'http://c.lan/screen/contests/3/program#key=bk_x&check',
      },
      {
        inputName: 'Plain',
        url: 'http://c.lan/screen/contests/3/program#key=bk_x',
      },
      { inputName: 'MC', url: 'http://c.lan/screen/contests/3/mc#key=bk_x' },
      {
        inputName: 'Other contest',
        url: 'http://c.lan/screen/contests/4/program#source=x',
      },
      { inputName: 'Web page', url: 'https://example.com/' },
      { inputName: 'Empty', url: '' },
    ],
    3,
  );
  assert.deepEqual(Object.fromEntries(inObs), {
    'program@obs-main': 'Overlay',
    check: 'Check',
    program: 'Plain',
    mc: 'MC',
  });
});

const SELF = 'dock@obs-main';
const inObs = new Map([['program', 'Overlay']]);
/** One answered read: this dock live, `program` as given. */
const read = (health: SourceHealth['health']): SourceHealth[] => [
  { source: SELF, health: 'live' },
  { source: 'program', health },
];
/** Reads every 5 s from `from` up to and including `to`; returns the reloads. */
function reads(reloader: Reloader, from: number, to: number) {
  const found: number[] = [];
  for (let now = from; now <= to; now += 5_000) {
    if (reloader.due(read('silent'), inObs, now).length > 0) found.push(now);
  }
  return found;
}

test('a page silent in three reads spanning 20 s is reloaded, then again after a wait that doubles', () => {
  const reloader = new Reloader(SELF);
  assert.deepEqual(reloader.due(read('silent'), inObs, 0), []);
  assert.deepEqual(reloader.due(read('silent'), inObs, 10_000), []);
  assert.deepEqual(reloader.due(read('silent'), inObs, SILENT_FOR_MS - 1), []);
  assert.deepEqual(reloader.due(read('silent'), inObs, SILENT_FOR_MS), [
    { source: 'program', inputName: 'Overlay', silentSecs: 20 },
  ]);
  const at = reads(
    reloader,
    SILENT_FOR_MS + 5_000,
    SILENT_FOR_MS + 4 * FIRST_WAIT_MS,
  );
  assert.deepEqual(at, [
    SILENT_FOR_MS + FIRST_WAIT_MS,
    SILENT_FOR_MS + 3 * FIRST_WAIT_MS,
  ]);

  // Back and reporting: the next silence starts the waits afresh.
  const back = 1_000_000;
  reloader.due(read('live'), inObs, back);
  assert.deepEqual(
    reads(reloader, back + 5_000, back + 5_000 + SILENT_FOR_MS),
    [back + 5_000 + SILENT_FOR_MS],
  );
});

test('two reads spanning 20 s are not enough', () => {
  const reloader = new Reloader(SELF);
  assert.deepEqual(reloader.due(read('silent'), inObs, 0), []);
  assert.deepEqual(reloader.due(read('silent'), inObs, 60_000), []);
  assert.equal(reloader.due(read('silent'), inObs, 61_000).length, 1);
});

test('the server away a minute, then back, reloads nothing', () => {
  const reloader = new Reloader(SELF);
  assert.deepEqual(reloader.due(read('live'), inObs, 0), []);
  for (let now = 5_000; now <= 65_000; now += 5_000) reloader.failed(now);
  // Back: every overlay reads silent until its next report comes in.
  assert.deepEqual(reads(reloader, 70_000, 80_000), []);
  assert.deepEqual(reloader.due(read('live'), inObs, 85_000), []);
});

test('a read that finds this dock itself not live counts as trouble', () => {
  const reloader = new Reloader(SELF);
  assert.deepEqual(reads(reloader, 0, 10_000), []);
  const away: SourceHealth[] = [
    { source: SELF, health: 'silent' },
    { source: 'program', health: 'silent' },
  ];
  assert.deepEqual(reloader.due(away, inObs, 15_000), []);
  assert.deepEqual(reloader.due(read('silent'), inObs, 20_000), []);
  // Silence counts again 15 s after the trouble, and needs its full span.
  assert.deepEqual(reads(reloader, 25_000, 30_000 + SILENT_FOR_MS - 5_000), []);
  assert.equal(
    reloader.due(read('silent'), inObs, 30_000 + SILENT_FOR_MS).length,
    1,
  );
});

test('a page that really died is still reloaded after a short outage', () => {
  const reloader = new Reloader(SELF);
  reloader.failed(0);
  assert.deepEqual(reads(reloader, 15_000, 15_000 + SILENT_FOR_MS), [
    15_000 + SILENT_FOR_MS,
  ]);
});

test('a source not in this OBS, or behind but reporting, is never reloaded', () => {
  const reloader = new Reloader(SELF);
  const health: SourceHealth[] = [
    { source: SELF, health: 'live' },
    { source: 'program@obs-backup', health: 'silent' },
    { source: 'program', health: 'behind' },
  ];
  for (let now = 0; now <= 10 * 60_000; now += 5_000) {
    assert.deepEqual(reloader.due(health, inObs, now), []);
  }
});
