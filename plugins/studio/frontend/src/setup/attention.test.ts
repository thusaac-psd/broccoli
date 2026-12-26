import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { Venue } from '../contract.gen.ts';
import type { Capture, CaptureMachine } from '../feed/types.ts';
import {
  machineTrouble,
  relayTrouble,
  silentScreens,
  watched,
} from './attention.ts';

const START = Date.parse('2026-06-01T09:00:00Z');
const contest = (phase: string) => ({
  phase,
  start_time: '2026-06-01T09:00:00Z',
});

test('a broadcast is watched from half an hour before the start until the end', () => {
  assert.equal(watched(contest('upcoming'), START - 31 * 60_000), false);
  assert.equal(watched(contest('upcoming'), START - 30 * 60_000), true);
  assert.equal(watched(contest('running'), START + 60_000), true);
  assert.equal(watched(contest('ended'), START + 60_000), false);
});

test('a relay never heard of and one gone quiet are told apart', () => {
  assert.equal(relayTrouble(null), 'never');
  assert.equal(relayTrouble(10), 'silent');
  assert.equal(relayTrouble(2), null);
});

const machine = (
  hostname: string,
  over: Partial<CaptureMachine>,
): CaptureMachine => ({
  id: 1,
  hostname,
  user_id: 7,
  username: 'team7',
  display_name: 'Team 7',
  room: 'A',
  seat: '01',
  stopped: false,
  seen_secs_ago: 3,
  report: {
    cameras: [],
    screen: true,
    wayland: false,
    cam_running: true,
    screen_running: true,
    replay_secs: null,
    restarts: 0,
    last_error: null,
    version: '1.0.0',
    hostname: 'a-01',
    no_tee: false,
    copy_lost: [],
    hub: false,
    fallback: null,
    no_meter: false,
    activity: null,
    rates: [],
    cpu_busy: null,
  },
  reenrolled: false,
  identity_changed: false,
  plan_team: null,
  plan_machine: null,
  ...over,
});

test('names machines gone silent and those to confirm, never one staff stopped', () => {
  const view = {
    paused: false,
    started: true,
    agents: [
      machine('a-01', {}),
      machine('a-02', { seen_secs_ago: 40 }),
      machine('a-03', { seen_secs_ago: 40, stopped: true }),
      machine('a-04', { reenrolled: true }),
      machine('a-05', { plan_team: 'Team 8' }),
    ],
  } as Capture;
  assert.deepEqual(machineTrouble(view), {
    silent: ['a-02'],
    held: ['a-04'],
    moved: ['a-05'],
  });
  assert.deepEqual(machineTrouble({ ...view, paused: true }), {
    silent: [],
    held: [],
    moved: [],
  });
});

test('names the paired screens unheard when the venue was read', () => {
  const screen = (name: string | null, seen_at_ms: number) => ({
    name,
    seen_at_ms,
  });
  const venue = {
    screens: [
      screen('Left projector', START - 5_000),
      screen('Lobby TV', START - 31_000),
      screen(null, START - 60_000),
    ],
  } as Venue;
  assert.deepEqual(silentScreens(venue, START), ['Lobby TV']);
});
