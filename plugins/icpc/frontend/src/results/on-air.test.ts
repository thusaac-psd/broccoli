import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { Beat, CeremonyStatus } from './board.ts';
import { appliedOn, meet, retryDelay, wireSpot } from './on-air.ts';

const beats: Beat[] = [
  { kind: 'arm', step: 0 },
  { kind: 'resolve', step: 0 },
  { kind: 'finalize', step: 1 },
  { kind: 'award', step: 1 },
];

test('a beat goes to the server as its step and kind', () => {
  assert.deepEqual(wireSpot(beats, -1), { at: 'start' });
  assert.deepEqual(wireSpot(beats, 0), { at: 'beat', step: 0, beat: 'arm' });
  assert.deepEqual(wireSpot(beats, 3), {
    at: 'beat',
    step: 1,
    beat: 'award',
  });
  assert.deepEqual(wireSpot(beats, 4), { at: 'end' });
});

test('an arm applies nothing of its step, every other beat all of it', () => {
  assert.equal(appliedOn({ at: 'start' }, 5), 0);
  assert.equal(appliedOn({ at: 'beat', step: 2, beat: 'arm' }, 5), 2);
  assert.equal(appliedOn({ at: 'beat', step: 2, beat: 'resolve' }, 5), 3);
  assert.equal(appliedOn({ at: 'beat', step: 4, beat: 'award' }, 5), 5);
  assert.equal(appliedOn({ at: 'end' }, 5), 5);
});

test('retries wait longer each time, never past ten seconds', () => {
  assert.deepEqual(
    [1, 2, 3, 4, 5, 9].map(retryDelay),
    [1000, 2000, 4000, 8000, 10_000, 10_000],
  );
});

test('a presenter goes on with its own ceremony and meets another as taken', () => {
  const on: CeremonyStatus = {
    presenter: 'p1',
    seq: 12,
    spot: { at: 'start' },
    medals: { gold: 1, silver: 1, bronze: 1 },
    board_changed: false,
  };
  assert.deepEqual(meet(null, 'p1'), { action: 'start', seq: 0 });
  assert.deepEqual(meet(on, 'p1'), { action: 'move', seq: 12 });
  assert.deepEqual(meet(on, 'p2'), { action: 'taken', seq: 0 });
});
