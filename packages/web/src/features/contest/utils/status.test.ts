import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  contestStatus,
  phaseHasEnded,
  phaseHasStarted,
  viewerPhase,
} from './status.ts';

test('an unactivated contest is a draft without an activate time', () => {
  assert.equal(
    contestStatus({ phase: 'unactivated', activate_time: null }),
    'draft',
  );
  assert.equal(
    contestStatus({
      phase: 'unactivated',
      activate_time: '2026-01-01T00:00:00Z',
    }),
    'scheduled',
  );
});

test('every other status is the server phase as it is', () => {
  for (const phase of [
    'upcoming',
    'running',
    'ended',
    'deactivated',
  ] as const) {
    assert.equal(
      contestStatus({ phase, activate_time: '2026-01-01T00:00:00Z' }),
      phase,
    );
  }
});

test('a contest has started once it runs', () => {
  assert.equal(phaseHasStarted('upcoming'), false);
  assert.equal(phaseHasStarted('unactivated'), false);
  assert.equal(phaseHasStarted('running'), true);
  assert.equal(phaseHasStarted('ended'), true);
});

test('a contest has ended once the server says so, not once our clock passes its end', () => {
  assert.equal(phaseHasEnded('running'), false);
  assert.equal(phaseHasEnded('upcoming'), false);
  assert.equal(phaseHasEnded('ended'), true);
  assert.equal(phaseHasEnded('deactivated'), true);
});

test('a running contest reads as the viewer lives it', () => {
  const contest = {
    phase: 'running' as const,
    start_time: '2026-01-01T10:00:00Z',
    end_time: '2026-01-01T15:00:00Z',
    timeline: {
      ends_at: '2026-01-01T15:00:00Z',
      closes_at: '2026-01-01T15:30:00Z',
    },
  };
  const at = (time: string) => Date.parse(`2026-01-01T${time}:00Z`);
  const late = {
    ...contest,
    my_window: {
      starts_at: '2026-01-01T10:30:00Z',
      ends_at: '2026-01-01T15:30:00Z',
    },
  };
  // A late starter before their own start: still to come.
  assert.equal(viewerPhase(late, at('10:10')), 'upcoming');
  assert.equal(viewerPhase(late, at('15:10')), 'running');
  // Everyone else is done once the contest's own end passes, while the late
  // starters still run.
  assert.equal(viewerPhase(contest, at('14:59')), 'running');
  assert.equal(viewerPhase(contest, at('15:10')), 'ended');
  assert.equal(
    viewerPhase({ ...contest, phase: 'ended' }, at('9:00')),
    'ended',
  );
});
