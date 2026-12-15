import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { CaptureMachine, MachineReport } from '../feed/types.ts';
import {
  expiresIn,
  machineNeedsAttention,
  machineState,
  needsAttention,
  troubleFirst,
} from './machines.ts';

const report = (cam: boolean, screen: boolean): MachineReport => ({
  cameras: ['USB Camera'],
  screen: true,
  cam_running: cam,
  screen_running: screen,
  restarts: 0,
  last_error: null,
  version: '1.0.0',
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
  ...over,
});

test('a machine that has not beaten lately is silent, whatever else holds', () => {
  assert.equal(machineState(machine({ seen_secs_ago: null }), false), 'silent');
  assert.equal(machineState(machine({ seen_secs_ago: 30 }), false), 'silent');
  assert.equal(
    machineState(machine({ seen_secs_ago: 45, user_id: null }), true),
    'silent',
  );
  assert.equal(machineState(machine({ report: null }), false), 'silent');
});

test('a heard machine without a team is unassigned before stopped or paused', () => {
  assert.equal(
    machineState(machine({ user_id: null, stopped: true }), true),
    'unassigned',
  );
  assert.equal(machineState(machine({ stopped: true }), true), 'stopped');
  assert.equal(machineState(machine(), true), 'paused');
});

test('an assigned machine reads its feeds', () => {
  assert.equal(machineState(machine(), false), 'capturing');
  assert.equal(
    machineState(machine({ report: report(false, true) }), false),
    'screenOnly',
  );
  assert.equal(
    machineState(machine({ report: report(true, false) }), false),
    'camOnly',
  );
  assert.equal(
    machineState(machine({ report: report(false, false) }), false),
    'failing',
  );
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
    false,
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
