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

test('a source silent long enough is reloaded, then again only after a wait that doubles', () => {
  const reloader = new Reloader();
  const inObs = new Map([['program', 'Overlay']]);
  const silent = (since: number): SourceHealth[] => [
    { source: 'program', health: 'silent', lastSeenAt: since },
  ];
  assert.deepEqual(reloader.due(silent(0), inObs, SILENT_FOR_MS - 1), []);
  const first = reloader.due(silent(0), inObs, SILENT_FOR_MS);
  assert.deepEqual(first, [
    { source: 'program', inputName: 'Overlay', silentSecs: 20 },
  ]);
  let now = SILENT_FOR_MS;
  assert.equal(
    reloader.due(silent(0), inObs, now + FIRST_WAIT_MS - 1).length,
    0,
  );
  now += FIRST_WAIT_MS;
  assert.equal(reloader.due(silent(0), inObs, now).length, 1);
  assert.equal(
    reloader.due(silent(0), inObs, now + 2 * FIRST_WAIT_MS - 1).length,
    0,
  );
  assert.equal(
    reloader.due(silent(0), inObs, now + 2 * FIRST_WAIT_MS).length,
    1,
  );

  // Back and reporting: the next silence starts the waits afresh.
  now += 1_000_000;
  reloader.due(
    [{ source: 'program', health: 'live', lastSeenAt: now }],
    inObs,
    now,
  );
  assert.equal(reloader.due(silent(now), inObs, now + SILENT_FOR_MS).length, 1);
});

test('a source not in this OBS, or behind but reporting, is never reloaded', () => {
  const reloader = new Reloader();
  assert.deepEqual(
    reloader.due(
      [
        { source: 'program@obs-backup', health: 'silent', lastSeenAt: 0 },
        { source: 'program', health: 'behind', lastSeenAt: 0 },
      ],
      new Map([['program', 'Overlay']]),
      10 * 60_000,
    ),
    [],
  );
});
