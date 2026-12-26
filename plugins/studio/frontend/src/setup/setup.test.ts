import assert from 'node:assert/strict';
import { test } from 'node:test';

import { FRAME_RATE } from '@broccoli/web-sdk/motion';

import { consoleKeyLabel, consoleKeyOwner } from '../console/key-label.ts';
import { showOf } from '../feed/show-fixture.ts';
import type { Show } from '../feed/types.ts';
import {
  consoleAddress,
  directorInstallCommand,
  directorUninstallCommand,
  isLoopback,
  overlayAddress,
  relayInstallCommand,
  relayUninstallCommand,
} from './addresses.ts';
import {
  collectionFileName,
  OBS_SYSTEMS,
  type ObsSystem,
  sceneCollection,
  SOURCE_NAMES,
} from './obs.ts';
import { overall, preflight, type Read } from './preflight.ts';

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

type Item = {
  name: string;
  source_uuid: string;
  locked: boolean;
  pos: { x: number; y: number };
  bounds: { x: number; y: number };
  crop_to_bounds: boolean;
};
type Collected = {
  id: string;
  name: string;
  uuid: string;
  muted: boolean;
  settings: Record<string, unknown> & { items?: Item[] };
};

function collect(
  system: ObsSystem,
  cameras: number,
  mic: boolean,
): {
  collection: ReturnType<typeof sceneCollection>;
  byName: Map<string, Collected>;
} {
  let n = 0;
  const collection = sceneCollection({
    name: 'Finals',
    system,
    cameras,
    mic,
    cutName: 'Cut',
    programUrl: 'https://oj.example/p',
    checkUrl: 'https://oj.example/c',
    uuid: () => `u${++n}`,
  });
  const byName = new Map(
    collection.sources.map((s) => [s.name, s as unknown as Collected]),
  );
  return { collection, byName };
}

const itemsOf = (byName: Map<string, Collected>, scene: string) =>
  byName.get(scene)!.settings.items!.map((item) => item.name);

test('the scene collection lays out every scene over one locked, full-frame overlay', () => {
  const { collection, byName } = collect('linux', 2, true);
  // What OBS's importer requires.
  assert.equal(collection.name, 'Finals');
  assert.equal(collection.current_scene, 'Program');
  assert.equal(collection.current_transition, 'Cut');
  assert.deepEqual(
    collection.scene_order.map((s) => s.name),
    ['Program', 'Program with desk', 'Desk', 'Desk two-shot', 'Break', 'Check'],
  );
  const overlay = byName.get(SOURCE_NAMES.overlay)!;
  assert.equal(overlay.id, 'browser_source');
  assert.deepEqual(
    [overlay.settings.url, overlay.settings.width, overlay.settings.height],
    ['https://oj.example/p', 1920, 1080],
  );
  // The overlay draws every frame its motion is planned for: at a lower
  // rate a climbing board moves a whole row a frame and looks to stand still.
  assert.equal(overlay.settings.fps_custom, true);
  assert.equal(overlay.settings.fps, FRAME_RATE);
  assert.equal(FRAME_RATE, 60);
  // The program page's sound, such as the audio check tone, reaches OBS's
  // mix; the check card stays silent.
  assert.equal(overlay.settings.reroute_audio, true);
  assert.equal(byName.get(SOURCE_NAMES.check)!.settings.reroute_audio, false);
  for (const scene of ['Program', 'Program with desk', 'Desk', 'Break']) {
    const item = byName
      .get(scene)!
      .settings.items!.find((i) => i.name === SOURCE_NAMES.overlay)!;
    assert.equal(item.source_uuid, overlay.uuid, scene);
    assert.equal(item.locked, true, scene);
  }
  // Bottom first: the cameras sit under the overlay, the desk picture over it.
  assert.deepEqual(itemsOf(byName, 'Desk'), [
    'Camera 1',
    SOURCE_NAMES.overlay,
    'Desk mic',
  ]);
  assert.deepEqual(itemsOf(byName, 'Program with desk'), [
    SOURCE_NAMES.overlay,
    'Desk frame',
    'Camera 1',
    'Desk mic',
  ]);
  assert.deepEqual(itemsOf(byName, 'Desk two-shot'), [
    'Camera 1',
    'Camera 2',
    SOURCE_NAMES.overlay,
    'Desk mic',
  ]);
  // A break and the check card carry no desk mic.
  assert.deepEqual(itemsOf(byName, 'Break'), [
    SOURCE_NAMES.overlay,
    'Break music',
  ]);
  assert.deepEqual(itemsOf(byName, 'Check'), [SOURCE_NAMES.check]);
  assert.equal(byName.get('Break music')!.muted, true);
  assert.equal(byName.get('Break music')!.settings.local_file, '');
  // Every id unique.
  const uuids = collection.sources.map((s) => s.uuid);
  assert.equal(new Set(uuids).size, uuids.length);
  // No stream settings ride along.
  assert.doesNotMatch(JSON.stringify(collection), /rtmp|stream_key|"key"/i);
  assert.equal(
    collectionFileName(7, 'main'),
    'broccoli-contest-7-obs-main.json',
  );
});

test('the desk picture sits clear of the ticker column and the bottom bar', () => {
  const { byName } = collect('windows', 1, false);
  const cam = byName
    .get('Program with desk')!
    .settings.items!.find((i) => i.name === 'Camera 1')!;
  // The ticker ends at 608 (eight rows), the bar starts at 968.
  assert.ok(cam.pos.y >= 608 + 16);
  assert.ok(cam.pos.y + cam.bounds.y <= 968 - 16);
  assert.ok(cam.pos.x >= 1376 && cam.pos.x + cam.bounds.x <= 1856);
  assert.equal(cam.crop_to_bounds, true);
});

test('each system gets its own capture kinds', () => {
  const kinds: Record<ObsSystem, [string, string]> = {
    windows: ['dshow_input', 'wasapi_input_capture'],
    macos: ['macos-avcapture', 'coreaudio_input_capture'],
    linux: ['v4l2_input', 'pulse_input_capture'],
  };
  for (const system of OBS_SYSTEMS) {
    const { byName } = collect(system, 3, true);
    const [camera, mic] = kinds[system];
    for (const n of [1, 2, 3]) {
      assert.equal(byName.get(`Camera ${n}`)!.id, camera, system);
      assert.deepEqual(byName.get(`Camera ${n}`)!.settings, {}, system);
    }
    assert.equal(byName.get('Desk mic')!.id, mic, system);
  }
});

test('the scenes follow the cameras and the mic the desk has', () => {
  // A third camera is a source for the crew to place, in no scene.
  const three = collect('linux', 3, true);
  for (const scene of three.collection.scene_order)
    assert.ok(!itemsOf(three.byName, scene.name).includes('Camera 3'));
  // One camera: no two-shot.
  const one = collect('linux', 1, true);
  assert.ok(!one.byName.has('Desk two-shot'));
  assert.ok(one.byName.has('Program with desk'));
  // No camera: Desk stays for the crew's own sources; no desk picture.
  const none = collect('linux', 0, true);
  assert.deepEqual(
    none.collection.scene_order.map((s) => s.name),
    ['Program', 'Desk', 'Break', 'Check'],
  );
  assert.deepEqual(itemsOf(none.byName, 'Desk'), [
    SOURCE_NAMES.overlay,
    'Desk mic',
  ]);
  assert.ok(!none.byName.has('Desk frame'));
  // No mic: no mic source and no mic in any scene.
  const quiet = collect('linux', 2, false);
  assert.ok(!quiet.byName.has('Desk mic'));
  assert.ok(!JSON.stringify(quiet.collection).includes('Desk mic'));
});

const show = (scene: string): Show =>
  showOf({
    version: 3,
    program: { scene, params: {} },
    preview: { scene, params: {} },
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
  assert.deepEqual(byId.boardTeams, {
    id: 'boardTeams',
    state: 'warn',
    reason: 'private',
  });
  assert.equal(byId.healthy!.state, 'fail');
  assert.deepEqual(byId.release, {
    id: 'release',
    state: 'warn',
    values: { count: 1 },
  });
  assert.equal(overall(hidden), 'fail');
});

test('standings the contest hides leave a broadcast ready, its run feed hidden with them', () => {
  const checks = preflight({
    overlayKeys: 1,
    sources: [{ standing: 'live', release: 'studio@1' }],
    release: 'studio@1',
    started: true,
    board: { data: { teams: 0, full: false } },
    runs: { failed: 403 },
    show: { data: show('board') },
    relay: noFeeds,
  });
  assert.deepEqual(
    checks.find((c) => c.id === 'runFeed'),
    { id: 'runFeed', state: 'warn', reason: 'private' },
  );
  assert.equal(overall(checks), 'warn');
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

test('the director line says whether the director is posting, before the start too', () => {
  const ready = {
    overlayKeys: 1,
    sources: [{ standing: 'live' as const, release: 'studio@1' }],
    release: 'studio@1',
    board: { data: { teams: 200, full: true } },
    runs: { data: {} },
    show: { data: show('board') },
    relay: noFeeds,
  };
  const line = (director: Parameters<typeof preflight>[0]['director']) =>
    preflight({ ...ready, director }).find((c) => c.id === 'director');
  assert.equal(line(undefined), undefined);
  assert.deepEqual(line(null), { id: 'director', state: 'unknown' });
  assert.deepEqual(line({ state: 'live', list: [] }), {
    id: 'director',
    state: 'ok',
  });
  assert.deepEqual(line({ state: 'never' }), {
    id: 'director',
    state: 'warn',
    reason: 'never',
  });
  assert.deepEqual(line({ state: 'stopped', sinceMs: 61_400 }), {
    id: 'director',
    state: 'warn',
    reason: 'stopped',
    values: { seconds: 61 },
  });
  // The director is optional: without it the broadcast still goes on air.
  assert.equal(
    overall(preflight({ ...ready, director: { state: 'never' } })),
    'warn',
  );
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

test('the director installs with its key asked for, never on the command line', () => {
  assert.equal(
    directorInstallCommand('http://10.0.0.2:3000', 7),
    'sudo ./broccoli-feeds director install --server http://10.0.0.2:3000 --contest 7',
  );
  assert.equal(
    directorUninstallCommand(7),
    'sudo ./broccoli-feeds director uninstall --contest 7',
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

test('a contest that holds its results while it runs says how, and a freeze does not', () => {
  type Hold =
    | 'always'
    | 'until_end'
    | 'until_reveal'
    | 'late'
    | 'never'
    | 'unknown';
  const at = (
    hold: Hold,
    {
      ended = false,
      whileHeld = false,
      results = 'held' as 'held' | 'open' | 'unknown',
    } = {},
  ) =>
    preflight({
      overlayKeys: 1,
      sources: [{ standing: 'live', release: 'studio@1' }],
      release: 'studio@1',
      board: { data: { teams: 200, full: true } },
      runs: { data: {} },
      show: { data: show('board') },
      relay: noFeeds,
      results: { results, hold, ended, whileHeld },
    }).find((c) => c.id === 'results');
  const warn = (reason: string) => ({ id: 'results', state: 'warn', reason });
  assert.deepEqual(at('always'), warn('always'));
  assert.deepEqual(at('until_end', { results: 'open' }), warn('untilEnd'));
  assert.deepEqual(at('until_reveal'), warn('untilReveal'));
  assert.deepEqual(at('unknown', { results: 'unknown' }), warn('unknown'));
  assert.deepEqual(
    at('until_end', { whileHeld: true }),
    warn('untilEndScreens'),
  );
  // A freeze holds only a last stretch, which the board shows; nothing
  // holds once the contest is over that the board does not say.
  assert.equal(at('late'), undefined);
  assert.equal(at('never', { results: 'open' }), undefined);
  assert.equal(at('until_end', { ended: true, results: 'open' }), undefined);
  assert.equal(at('until_reveal', { ended: true }), undefined);
});

test('the machines line names Wayland desktops, machines to confirm, then wrong teams, before other trouble', () => {
  const lines = (machines?: {
    attention: number;
    confirm?: number;
    offPlan?: number;
    wayland: number;
    noTee: number;
    copyLost: number;
    fullRate?: number;
    fullRateWhy?: string;
  }) =>
    preflight({
      overlayKeys: 1,
      sources: [{ standing: 'live', release: 'studio@1' }],
      release: 'studio@1',
      board: { data: { teams: 200, full: true } },
      runs: { data: {} },
      show: { data: show('board') },
      relay: noFeeds,
      machines: machines && {
        fullRate: 0,
        confirm: 0,
        offPlan: 0,
        ...machines,
      },
    }).find((c) => c.id === 'machines');
  assert.equal(lines(), undefined);
  assert.deepEqual(lines({ attention: 0, wayland: 0, noTee: 0, copyLost: 0 }), {
    id: 'machines',
    state: 'ok',
  });
  assert.deepEqual(lines({ attention: 3, wayland: 0, noTee: 1, copyLost: 0 }), {
    id: 'machines',
    state: 'warn',
    reason: 'attention',
    values: { count: 3 },
  });
  // A feed under another team's name is named before a machine to visit.
  assert.deepEqual(
    lines({ attention: 3, offPlan: 2, wayland: 0, noTee: 1, copyLost: 0 }),
    {
      id: 'machines',
      state: 'warn',
      reason: 'offPlan',
      values: { count: 2 },
    },
  );
  // Machines that would send nothing from the start come before that.
  assert.deepEqual(
    lines({
      attention: 3,
      confirm: 1,
      offPlan: 2,
      wayland: 0,
      noTee: 1,
      copyLost: 0,
    }),
    {
      id: 'machines',
      state: 'warn',
      reason: 'confirm',
      values: { count: 1 },
    },
  );
  assert.deepEqual(lines({ attention: 3, wayland: 2, noTee: 1, copyLost: 0 }), {
    id: 'machines',
    state: 'warn',
    reason: 'wayland',
    values: { count: 2 },
  });
  assert.deepEqual(lines({ attention: 0, wayland: 0, noTee: 4, copyLost: 0 }), {
    id: 'machines',
    state: 'warn',
    reason: 'noTee',
    values: { count: 4 },
  });
  // With on-demand on, machines sending everything are named before a lost
  // copy, with the first one's reason.
  assert.deepEqual(
    lines({
      attention: 0,
      wayland: 0,
      noTee: 4,
      copyLost: 1,
      fullRate: 7,
      fullRateWhy:
        'the relay’s order hub at http://10.0.0.5:8890 cannot be reached',
    }),
    {
      id: 'machines',
      state: 'warn',
      reason: 'fullRate',
      values: {
        count: 7,
        why: 'the relay’s order hub at http://10.0.0.5:8890 cannot be reached',
      },
    },
  );
  // A copy given up on is named before a missing tee muxer.
  assert.deepEqual(lines({ attention: 0, wayland: 0, noTee: 4, copyLost: 1 }), {
    id: 'machines',
    state: 'warn',
    reason: 'copyLost',
    values: { count: 1 },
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

test('before the start the run feed is hidden, and the line says so as fine', () => {
  const runFeed = (runs: Read<unknown>, started?: boolean | null) =>
    preflight({
      overlayKeys: 1,
      sources: [{ standing: 'live', release: 'studio@1' }],
      release: 'studio@1',
      board: { data: { teams: 3, full: true } },
      runs,
      started,
      show: { data: show('board') },
      relay: noFeeds,
    }).find((c) => c.id === 'runFeed');

  assert.deepEqual(runFeed({ failed: 403 }, false), {
    id: 'runFeed',
    state: 'ok',
    reason: 'hidden',
  });
  // Once it has started, or while that is not read, a 403 is a failure.
  assert.equal(runFeed({ failed: 403 }, true)!.state, 'fail');
  assert.equal(runFeed({ failed: 403 }, null)!.state, 'fail');
  assert.equal(runFeed({ failed: 403 })!.state, 'fail');
  // Any other failure before the start is still one.
  assert.equal(runFeed({ failed: 503 }, false)!.state, 'fail');
  assert.equal(runFeed({ data: {} }, false)!.state, 'ok');
});
