import assert from 'node:assert/strict';
import { test } from 'node:test';

import { consoleKeyLabel, consoleKeyOwner } from '../console/key-label.ts';
import type { Show } from '../feed/types.ts';
import {
  consoleAddress,
  isLoopback,
  overlayAddress,
  relayInstallCommand,
  relayUninstallCommand,
} from './addresses.ts';
import { collectionFileName, sceneCollection } from './obs.ts';
import { overall, preflight } from './preflight.ts';

test('an overlay address carries the key and its name in the fragment only', () => {
  const url = overlayAddress('https://oj.example', 7, 'bk_a-b_c', {
    source: 'program@obs-main',
  });
  assert.equal(
    url,
    'https://oj.example/screen/contests/7/program#key=bk_a-b_c&source=program%40obs-main',
  );
  const parsed = new URL(url);
  assert.equal(parsed.search, '');
  assert.equal(
    new URLSearchParams(parsed.hash.slice(1)).get('key'),
    'bk_a-b_c',
  );
  assert.ok(
    overlayAddress('https://oj.example', 7, 'bk_x', {
      source: 's',
      check: true,
    }).endsWith('&check'),
  );
  assert.equal(
    consoleAddress('https://oj.example', 7),
    'https://oj.example/contests/7/studio',
  );
});

test('the scene collection puts the overlay, locked, full frame, on the program and studio scenes', () => {
  let n = 0;
  const collection = sceneCollection({
    name: 'Finals',
    scenes: { program: 'Program', studio: 'Studio', check: 'Check' },
    sources: { overlay: 'Overlay', check: 'Overlay check' },
    programUrl: 'https://oj.example/p',
    checkUrl: 'https://oj.example/c',
    uuid: () => `u${++n}`,
  });
  // What OBS's importer requires.
  assert.equal(collection.name, 'Finals');
  assert.equal(collection.current_scene, 'Program');
  assert.ok(Array.isArray(collection.sources));

  const byName = new Map(collection.sources.map((s) => [s.name, s]));
  const overlay = byName.get('Overlay') as {
    id: string;
    uuid: string;
    settings: { url: string; width: number; height: number };
  };
  assert.equal(overlay.id, 'browser_source');
  assert.deepEqual(
    {
      url: overlay.settings.url,
      width: overlay.settings.width,
      height: overlay.settings.height,
    },
    { url: 'https://oj.example/p', width: 1920, height: 1080 },
  );
  const program = byName.get('Program') as {
    settings: {
      items: { source_uuid: string; name: string; locked: boolean }[];
    };
  };
  const [item] = program.settings.items;
  assert.equal(item!.source_uuid, overlay.uuid);
  assert.equal(item!.name, 'Overlay');
  assert.equal(item!.locked, true);
  // The studio scene lays the same overlay over the cameras.
  const studio = byName.get('Studio') as typeof program;
  assert.equal(studio.settings.items[0]!.source_uuid, overlay.uuid);
  assert.deepEqual(
    collection.scene_order.map((s) => s.name),
    ['Program', 'Studio', 'Check'],
  );
  // Every id unique.
  const uuids = collection.sources.map((s) => s.uuid);
  assert.equal(new Set(uuids).size, uuids.length);
  assert.equal(collectionFileName(7), 'broccoli-contest-7-broadcast.json');
});

const show = (scene: string): Show => ({
  version: 3,
  program: { scene, params: {} },
  preview: { scene, params: {} },
  held: false,
});

/** A contest with no relay set and none reporting: no relay line. */
const noFeeds = {
  saved: null,
  heardSecsAgo: null,
  addresses: [],
  reachable: null,
};

test('the preflight fails on what keeps the broadcast off air and warns on the rest', () => {
  const ready = preflight({
    overlayKeys: 1,
    sources: [{ standing: 'live', release: 'studio@1' }],
    release: 'studio@1',
    board: { data: { teams: 200, full: true } },
    runs: { data: {} },
    show: { data: show('board') },
    relay: noFeeds,
  });
  assert.equal(overall(ready), 'ok');

  const nothing = preflight({
    overlayKeys: 0,
    sources: [],
    release: 'studio@1',
    board: { failed: 404 },
    runs: { failed: 404 },
    show: { data: show('blank') },
    relay: noFeeds,
  });
  const states = Object.fromEntries(nothing.map((c) => [c.id, c.state]));
  assert.deepEqual(states, {
    key: 'fail',
    overlays: 'fail',
    healthy: 'unknown',
    release: 'unknown',
    boardFeed: 'fail',
    runFeed: 'warn',
    onAir: 'warn',
  });

  // A board the contest keeps to itself: its own reason, not missing teams.
  const hidden = preflight({
    overlayKeys: 1,
    sources: [
      { standing: 'live', release: 'studio@0' },
      { standing: 'silent', release: 'studio@0' },
    ],
    release: 'studio@1',
    board: { data: { teams: 1, full: false } },
    runs: { data: {} },
    show: { data: show('board') },
    relay: noFeeds,
  });
  const byId = Object.fromEntries(hidden.map((c) => [c.id, c]));
  assert.equal(byId.boardTeams!.state, 'fail');
  assert.equal(byId.boardTeams!.reason, 'private');
  assert.equal(byId.healthy!.state, 'fail');
  assert.deepEqual(byId.release, {
    id: 'release',
    state: 'warn',
    values: { count: 1 },
  });
  assert.equal(overall(hidden), 'fail');
});

test('a read that fails is a failure with its status, never "checking" forever', () => {
  const failed = preflight({
    overlayKeys: 1,
    sources: [{ standing: 'live', release: 'studio@1' }],
    release: 'studio@1',
    board: { failed: 503 },
    runs: { failed: 0 },
    show: { failed: 403 },
    relay: noFeeds,
  });
  const byId = Object.fromEntries(failed.map((c) => [c.id, c]));
  assert.deepEqual(byId.boardFeed, {
    id: 'boardFeed',
    state: 'fail',
    reason: 'failed',
    values: { status: 503 },
  });
  assert.equal(byId.boardTeams, undefined);
  assert.equal(byId.runFeed!.state, 'fail');
  assert.deepEqual(byId.onAir!.values, { status: 403 });
  assert.equal(overall(failed), 'fail');
});

test('a console key is told from an OBS key in every language', () => {
  assert.equal(consoleKeyOwner(consoleKeyLabel('lihua')), 'lihua');
  assert.equal(consoleKeyOwner('OBS main'), null);
  assert.equal(consoleKeyOwner('导播台 · lihua'), null);
});

test('a loopback origin is told from a venue address', () => {
  assert.equal(isLoopback('http://localhost:3000'), true);
  assert.equal(isLoopback('http://127.0.0.1:4173'), true);
  assert.equal(isLoopback('http://[::1]:3000'), true);
  assert.equal(isLoopback('http://10.0.3.7'), false);
  assert.equal(isLoopback('https://oj.example'), false);
});

test('the relay installs as a service and its key never goes on the command line', () => {
  assert.equal(
    relayInstallCommand('http://10.0.0.2:3000', 7),
    'sudo ./broccoli-feeds relay install --server http://10.0.0.2:3000 --contest 7',
  );
  assert.equal(
    relayUninstallCommand(7),
    'sudo ./broccoli-feeds relay uninstall --contest 7',
  );
});

test('a code machines still enrol with warns once the contest runs', () => {
  const lines = (codeLiveWhileRunning?: boolean) =>
    preflight({
      overlayKeys: 1,
      sources: [{ standing: 'live', release: 'studio@1' }],
      release: 'studio@1',
      board: { data: { teams: 200, full: true } },
      runs: { data: {} },
      show: { data: show('board') },
      relay: noFeeds,
      codeLiveWhileRunning,
    });
  assert.equal(
    lines().find((c) => c.id === 'enrolCode'),
    undefined,
  );
  assert.equal(
    lines(false).find((c) => c.id === 'enrolCode'),
    undefined,
  );
  assert.deepEqual(
    lines(true).find((c) => c.id === 'enrolCode'),
    { id: 'enrolCode', state: 'warn' },
  );
  assert.equal(overall(lines(true)), 'warn');
});

test('the machines line names Wayland desktops before other trouble', () => {
  const lines = (machines?: { attention: number; wayland: number }) =>
    preflight({
      overlayKeys: 1,
      sources: [{ standing: 'live', release: 'studio@1' }],
      release: 'studio@1',
      board: { data: { teams: 200, full: true } },
      runs: { data: {} },
      show: { data: show('board') },
      relay: noFeeds,
      machines,
    }).find((c) => c.id === 'machines');
  assert.equal(lines(), undefined);
  assert.deepEqual(lines({ attention: 0, wayland: 0 }), {
    id: 'machines',
    state: 'ok',
  });
  assert.deepEqual(lines({ attention: 3, wayland: 0 }), {
    id: 'machines',
    state: 'warn',
    reason: 'attention',
    values: { count: 3 },
  });
  assert.deepEqual(lines({ attention: 3, wayland: 2 }), {
    id: 'machines',
    state: 'warn',
    reason: 'wayland',
    values: { count: 2 },
  });
});

test('the relay line is left out without team feeds and says what to fix with them', () => {
  type Input = Parameters<typeof preflight>[0];
  const line = (relay: Input['relay'], sources: Input['sources'] = []) =>
    preflight({
      overlayKeys: 1,
      sources,
      release: 'studio@1',
      board: { data: { teams: 200, full: true } },
      runs: { data: {} },
      show: { data: show('board') },
      relay,
    }).find((check) => check.id === 'relay');
  const relay = {
    saved: 'http://10.0.0.5:8889',
    heardSecsAgo: 1,
    addresses: ['http://10.0.0.5:8889'],
    reachable: true,
  };
  assert.equal(line(noFeeds), undefined);
  assert.equal(line(null)?.state, 'unknown');
  assert.equal(line(relay)?.state, 'ok');
  assert.equal(line({ ...noFeeds, heardSecsAgo: 1 })?.reason, 'unset');
  assert.equal(line({ ...relay, heardSecsAgo: null })?.reason, 'silent');
  assert.equal(line({ ...relay, heardSecsAgo: 12 })?.reason, 'silent');
  assert.equal(line({ ...relay, reachable: null })?.state, 'unknown');
  assert.deepEqual(line({ ...relay, reachable: false }), {
    id: 'relay',
    state: 'fail',
    reason: 'unreachable',
    values: { address: 'http://10.0.0.5:8889' },
  });
  assert.equal(
    line({ ...relay, addresses: ['http://10.0.0.6:8889'] })?.reason,
    'elsewhere',
  );
  // Broccoli on https can't play an http relay in this browser.
  assert.deepEqual(line({ ...relay, secure: true }), {
    id: 'relay',
    state: 'warn',
    reason: 'mixed',
    values: { address: 'http://10.0.0.5:8889' },
  });
  assert.equal(
    line({ ...relay, saved: 'https://relay.lab:8889', secure: true })?.state,
    'ok',
  );
  // Overlays that report speak for the machine that plays the feeds: this
  // page's own reach no longer counts.
  const live = { standing: 'live' as const, release: 'studio@1' };
  const cut = { standing: 'degraded' as const, release: 'studio@1' };
  assert.equal(line({ ...relay, reachable: false }, [live])?.state, 'ok');
  assert.deepEqual(line(relay, [live, cut, cut]), {
    id: 'relay',
    state: 'fail',
    reason: 'overlays',
    values: { count: 2 },
  });
  // An overlay without team feeds is still on Program.
  const healthy = preflight({
    overlayKeys: 1,
    sources: [cut],
    release: 'studio@1',
    board: { data: { teams: 200, full: true } },
    runs: { data: {} },
    show: { data: show('board') },
    relay,
  }).find((check) => check.id === 'healthy');
  assert.equal(healthy?.state, 'ok');
  // A name the relay cannot report for itself is taken as given.
  assert.equal(
    line({
      ...relay,
      saved: 'http://relay.lab:8889',
      addresses: ['http://10.0.0.6:8889'],
    })?.state,
    'ok',
  );
});
