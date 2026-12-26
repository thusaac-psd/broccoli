import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { CaptureMachine, MachineReport } from '../feed/types.ts';
import {
  bySeat,
  cpuLoad,
  expiresIn,
  machineNeedsAttention,
  machineState,
  needsAttention,
  offPlan,
  troubleFirst,
} from './machines.ts';

const report = (cam: boolean, screen: boolean): MachineReport => ({
  cameras: ['USB Camera'],
  screen: true,
  wayland: false,
  cam_running: cam,
  screen_running: screen,
  replay_secs: null,
  hostname: '',
  restarts: 0,
  last_error: null,
  version: '1.0.0',
  no_tee: false,
  copy_lost: [],
  hub: false,
  fallback: null,
  no_meter: false,
  activity: null,
  rates: [],
  cpu_busy: null,
});

const machine = (over: Partial<CaptureMachine> = {}): CaptureMachine => ({
  id: 1,
  hostname: 'lab-a-01',
  user_id: 7,
  username: 'team7',
  display_name: 'Team 7',
  room: 'A',
  seat: '01',
  stopped: false,
  seen_secs_ago: 3,
  report: report(true, true),
  reenrolled: false,
  identity_changed: false,
  plan_team: null,
  plan_machine: null,
  ...over,
});

test('a machine that has not beaten lately is silent, whatever else holds', () => {
  assert.equal(
    machineState(machine({ seen_secs_ago: null }), {
      paused: false,
      started: false,
      over: false,
    }),
    'silent',
  );
  assert.equal(
    machineState(machine({ seen_secs_ago: 30 }), {
      paused: false,
      started: false,
      over: false,
    }),
    'silent',
  );
  assert.equal(
    machineState(machine({ seen_secs_ago: 45, user_id: null }), {
      paused: true,
      started: false,
      over: false,
    }),
    'silent',
  );
  assert.equal(
    machineState(machine({ report: null }), {
      paused: false,
      started: false,
      over: false,
    }),
    'silent',
  );
});

test('a heard machine without a team is unassigned before stopped or paused', () => {
  assert.equal(
    machineState(machine({ user_id: null, stopped: true }), {
      paused: true,
      started: false,
      over: false,
    }),
    'unassigned',
  );
  assert.equal(
    machineState(machine({ stopped: true }), {
      paused: true,
      started: false,
      over: false,
    }),
    'stopped',
  );
  assert.equal(
    machineState(machine(), { paused: true, started: false, over: false }),
    'paused',
  );
});

test('an assigned machine reads its feeds', () => {
  assert.equal(
    machineState(machine(), { paused: false, started: false, over: false }),
    'capturing',
  );
  assert.equal(
    machineState(machine({ report: report(false, true) }), {
      paused: false,
      started: false,
      over: false,
    }),
    'screenOnly',
  );
  assert.equal(
    machineState(machine({ report: report(true, false) }), {
      paused: false,
      started: false,
      over: false,
    }),
    'camOnly',
  );
  assert.equal(
    machineState(machine({ report: report(false, false) }), {
      paused: false,
      started: false,
      over: false,
    }),
    'failing',
  );
});

test('a machine enrolled again is held once the contest starts', () => {
  const again = machine({ reenrolled: true });
  assert.equal(
    machineState(again, { paused: false, started: false, over: false }),
    'capturing',
  );
  assert.equal(
    machineState(again, { paused: false, started: true, over: false }),
    'unconfirmed',
  );
  assert.equal(
    machineState(machine({ reenrolled: true, stopped: true }), {
      paused: false,
      started: true,
      over: false,
    }),
    'stopped',
  );
  assert.equal(needsAttention('unconfirmed'), true);
});

test('only states someone must act on need attention', () => {
  assert.equal(needsAttention('capturing'), false);
  assert.equal(needsAttention('stopped'), false);
  assert.equal(needsAttention('paused'), false);
  assert.equal(needsAttention('silent'), true);
  assert.equal(needsAttention('camOnly'), true);
});

test('trouble comes first, then by hostname', () => {
  const sorted = troubleFirst(
    [
      machine({ id: 1, hostname: 'b-ok' }),
      machine({ id: 2, hostname: 'a-ok' }),
      machine({ id: 3, hostname: 'z-silent', seen_secs_ago: null }),
      machine({ id: 4, hostname: 'c-new', reenrolled: true }),
      machine({ id: 5, hostname: 'd-free', user_id: null }),
      machine({ id: 6, hostname: 'e-stopped', stopped: true }),
      machine({ id: 7, hostname: 'f-screen', report: report(false, true) }),
    ],
    { paused: false, started: false, over: false },
  );
  assert.deepEqual(
    sorted.map(({ machine }) => machine.hostname),
    ['z-silent', 'f-screen', 'd-free', 'c-new', 'e-stopped', 'a-ok', 'b-ok'],
  );
  assert.equal(machineNeedsAttention(sorted[3].machine, sorted[3].state), true);
  assert.equal(
    machineNeedsAttention(sorted[5].machine, sorted[5].state),
    false,
  );
});

test('a code expiry rounds up to the minute', () => {
  assert.deepEqual(expiresIn(86_400), { hours: 24, minutes: 0 });
  assert.deepEqual(expiresIn(61), { hours: 0, minutes: 2 });
  assert.deepEqual(expiresIn(3_599), { hours: 1, minutes: 0 });
  assert.deepEqual(expiresIn(-5), { hours: 0, minutes: 0 });
});

test('a machine whose feed sends under its rate is behind and needs someone', () => {
  const switches = { paused: false, started: false, over: false };
  const rated = (camFps: number, screenFps: number) =>
    machine({
      report: {
        ...report(true, true),
        rates: [
          { feed: 'cam', fps: camFps, want: 30 },
          { feed: 'screen', fps: screenFps, want: 5 },
        ],
        cpu_busy: 0.98,
      },
    });
  assert.equal(machineState(rated(29.8, 4.9), switches), 'capturing');
  assert.equal(machineState(rated(27, 4.5), switches), 'capturing');
  assert.equal(machineState(rated(10, 5), switches), 'behind');
  assert.equal(machineState(rated(30, 1.7), switches), 'behind');
  assert.equal(needsAttention('behind'), true);
  // The screen behind on an idle CPU is behind too; its row says the CPU
  // is not the cause.
  const idle = rated(30, 2);
  idle.report!.cpu_busy = 0.2;
  assert.equal(machineState(idle, switches), 'behind');
  assert.equal(cpuLoad(0.2), 'idle');
  assert.equal(cpuLoad(0.9), 'busy');
  assert.equal(cpuLoad(null), null);
  // A missing feed comes before a slow one.
  const sorted = troubleFirst(
    [
      { ...rated(10, 5), id: 1, hostname: 'a' },
      { ...machine({ report: report(true, false) }), id: 2, hostname: 'b' },
    ],
    switches,
  );
  assert.deepEqual(
    sorted.map(({ state }) => state),
    ['camOnly', 'behind'],
  );
});

test('a team the seat plan has elsewhere needs someone, though both feeds run', () => {
  const swapped = machine({
    id: 2,
    hostname: 'lab-a-02',
    plan_team: 'Team 8',
    plan_machine: 'lab-a-10',
  });
  assert.equal(offPlan(machine()), false);
  assert.equal(offPlan(machine({ plan_machine: 'lab-a-10' })), true);
  assert.equal(offPlan(swapped), true);
  assert.equal(machineNeedsAttention(swapped, 'capturing'), true);
  assert.deepEqual(
    troubleFirst([machine(), swapped], {
      paused: false,
      started: true,
      over: false,
    }).map(({ machine: { hostname } }) => hostname),
    ['lab-a-02', 'lab-a-01'],
  );
});

test('teams and machines are listed as people read their seats and names', () => {
  const team = (room: string | null, seat: string | null, user_id: number) => ({
    user_id,
    username: `team${user_id}`,
    display_name: `Team ${user_id}`,
    room,
    seat,
  });
  assert.deepEqual(
    bySeat([
      team(null, null, 6),
      team('Hall 10', 'A1', 5),
      team('Hall 2', 'A10', 3),
      team('Hall 2', 'B1', 4),
      team('Hall 2', 'A2', 2),
      team('Hall 2', 'A1', 1),
    ]).map(({ user_id }) => user_id),
    [1, 2, 3, 4, 5, 6],
  );
  assert.deepEqual(
    troubleFirst(
      ['pc10', 'pc2'].map((hostname, id) => machine({ id, hostname })),
      { paused: false, started: true, over: false },
    ).map(({ machine: { hostname } }) => hostname),
    ['pc2', 'pc10'],
  );
});

test('once the contest is over no machine needs anyone', () => {
  const over = { paused: false, started: true, over: true };
  for (const left of [
    machine(),
    machine({ seen_secs_ago: 900 }),
    machine({ user_id: null, plan_team: 'Team 8' }),
    machine({ reenrolled: true }),
  ]) {
    assert.equal(machineState(left, over), 'over');
    assert.equal(machineNeedsAttention(left, 'over'), false);
  }
});
