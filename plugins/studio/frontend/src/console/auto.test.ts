import assert from 'node:assert/strict';
import { test } from 'node:test';

import type {
  Auto,
  Capture,
  RelayFeed,
  RelayStatus,
  Shot,
  Show,
} from '../feed/types.ts';
import type { Moment } from '../moments/moments.ts';
import {
  autoStep,
  DWELL_MS,
  FRESH_MS,
  MANUAL_QUIET_MS,
  MIN_SHOT_MS,
  REPEAT_MS,
  teamShowable,
  whyOf,
} from './auto.ts';

const board: Shot = { scene: 'board', params: {} };
const team = (id: number): Shot => ({ scene: 'team', params: { team: id } });

function showOf(patch: Partial<Show> = {}, auto: Partial<Auto> = {}): Show {
  return {
    version: 3,
    program: board,
    preview: board,
    held: false,
    on_air_at_ms: 0,
    manual_at_ms: null,
    auto: {
      driver: { console: 'a', by: 'dana', beat_at_ms: 0 },
      paused: false,
      returns_to: null,
      own: null,
      recent: [],
      last: null,
      ...auto,
    },
    ...patch,
  };
}

const moment = (id: number, kind: Moment['kind'] = 'first-solve'): Moment => ({
  id: `${kind}:${id}`,
  kind,
  weight: 100,
  team: { userId: id, name: `Team ${id}`, rank: id },
  problem: 'C',
  shot: team(id),
});

const NOW = 100_000;
const seen = (moments: Moment[], at = NOW) =>
  new Map(moments.map((m) => [m.id, at]));

function step(show: Show, moments: Moment[], extra = {}) {
  return autoStep({
    show,
    console: 'a',
    nowMs: NOW,
    moments,
    firstSeen: seen(moments),
    showable: () => true,
    ...extra,
  });
}

test('the driving console cuts to the best fresh moment, with its reason', () => {
  const found = step(showOf(), [moment(7), moment(8)]);
  assert.equal(found?.kind, 'cut');
  assert.deepEqual(found?.kind === 'cut' && found.why, {
    kind: 'first-solve',
    team: 7,
    name: 'Team 7',
    problem: 'C',
  });
});

test('only the driving console acts, and never while held or kept', () => {
  const moments = [moment(7)];
  assert.equal(step(showOf(), moments, { console: 'b' }), null);
  assert.equal(step(showOf({}, { driver: null }), moments), null);
  assert.equal(step(showOf({ held: true }), moments), null);
  assert.equal(step(showOf({}, { paused: true }), moments), null);
});

test('a step decided on a show older than its last answer waits for the answer', () => {
  // The cut answered version 4, but an effect of a render from before the
  // answer still holds version 3: deciding on it would cut to the same
  // moment again.
  const moments = [moment(7)];
  assert.equal(step(showOf({ version: 3 }), moments, { answered: 4 }), null);
  assert.equal(
    step(showOf({ version: 4 }), moments, { answered: 4 })?.kind,
    'cut',
  );
  assert.equal(
    step(showOf({ version: 5 }), moments, { answered: 4 })?.kind,
    'cut',
  );
});

test('it waits after a move by hand and for the shot on air to run', () => {
  const moments = [moment(7)];
  const handMoved = showOf({ manual_at_ms: NOW - MANUAL_QUIET_MS + 1 });
  assert.equal(step(handMoved, moments), null);
  const young = showOf({ on_air_at_ms: NOW - MIN_SHOT_MS + 1 });
  assert.equal(step(young, moments), null);
});

test('it never cuts away from a shot the director chose', () => {
  const slate = showOf({ program: { scene: 'slate', params: { slate: 1 } } });
  assert.equal(step(slate, [moment(7)]), null);
  const split = showOf({ program: { scene: 'split', params: {} } });
  assert.equal(step(split, [moment(7)]), null);
});

test('it skips stale moments, recent teams and feeds it may not show', () => {
  const moments = [moment(7), moment(8), moment(9)];
  const firstSeen = new Map([
    ['first-solve:7', NOW - FRESH_MS - 1],
    ['first-solve:8', NOW],
    ['first-solve:9', NOW],
  ]);
  const show = showOf(
    {},
    { recent: [{ team: 8, at_ms: NOW - REPEAT_MS + 1 }] },
  );
  const found = autoStep({
    show,
    console: 'a',
    nowMs: NOW,
    moments,
    firstSeen,
    showable: (id) => id !== 9,
  });
  assert.equal(found, null);
  const later = autoStep({
    show,
    console: 'a',
    nowMs: NOW,
    moments,
    firstSeen,
    showable: () => true,
  });
  assert.equal(later?.kind === 'cut' && later.moment.team?.userId, 9);
});

test('with nothing new it goes back once its own shot has run its time', () => {
  const own = showOf(
    { program: team(7), on_air_at_ms: NOW - DWELL_MS },
    { own: team(7), returns_to: board },
  );
  assert.deepEqual(step(own, []), { kind: 'return' });
  const young = showOf(
    { program: team(7), on_air_at_ms: NOW - DWELL_MS + 1 },
    { own: team(7), returns_to: board },
  );
  assert.equal(step(young, []), null);
  // The director's own team shot is not auto-cut's to leave.
  const director = showOf({ program: team(7), on_air_at_ms: 0 });
  assert.equal(step(director, []), null);
});

test('a moment already on air is no cut', () => {
  assert.equal(step(showOf({ program: team(7) }), [moment(7)]), null);
});

const feed = (state: RelayFeed['state']): RelayFeed => ({
  state,
  readers: 0,
  kbps: null,
});
const relayOf = (screen: RelayFeed, cam: RelayFeed): RelayStatus => ({
  heard_secs_ago: 1,
  addresses: [],
  up: 1,
  expected: 1,
  teams: [
    {
      user_id: 7,
      username: 't7',
      display_name: 'Team 7',
      room: null,
      seat: null,
      screen,
      cam,
      screen_thumb: screen,
      cam_thumb: cam,
    },
  ],
});
const captureOf = (patch: Partial<Capture> = {}, machine = {}): Capture => ({
  code: null,
  code_expires_in_secs: null,
  paused: false,
  thumbs: true,
  started: true,
  guessing: false,
  agents: [
    {
      id: 1,
      hostname: 'pc7',
      user_id: 7,
      username: 't7',
      display_name: 'Team 7',
      room: null,
      seat: null,
      stopped: false,
      seen_secs_ago: 1,
      report: null,
      reenrolled: false,
      ...machine,
    },
  ],
  teams: [],
  ...patch,
});

test('a team is shown only with the feed the shot plays up and its machine confirmed', () => {
  const up = relayOf(feed('up'), feed('down'));
  const args = { relayUrl: 'http://relay', team: 7 };
  assert.equal(
    teamShowable({ ...args, relay: up, capture: captureOf(), screens: true }),
    true,
  );
  // While screens may not go on air the webcam plays, and it is down.
  assert.equal(
    teamShowable({ ...args, relay: up, capture: captureOf(), screens: false }),
    false,
  );
  assert.equal(
    teamShowable({
      ...args,
      relay: up,
      capture: captureOf({ paused: true }),
      screens: true,
    }),
    false,
  );
  for (const machine of [{ stopped: true }, { reenrolled: true }]) {
    assert.equal(
      teamShowable({
        ...args,
        relay: up,
        capture: captureOf({}, machine),
        screens: true,
      }),
      false,
    );
  }
  assert.equal(
    teamShowable({ ...args, relay: null, capture: null, screens: true }),
    false,
  );
  // With no relay the team's card is the shot.
  assert.equal(
    teamShowable({
      relayUrl: null,
      relay: null,
      capture: null,
      team: 7,
      screens: true,
    }),
    true,
  );
});

test('a reason carries what the moment says, and no more', () => {
  const pass: Moment = {
    ...moment(4, 'about-to-pass'),
    passes: 'Team 3',
  };
  assert.deepEqual(whyOf(pass), {
    kind: 'about-to-pass',
    team: 4,
    name: 'Team 4',
    problem: 'C',
    passes: 'Team 3',
  });
});
