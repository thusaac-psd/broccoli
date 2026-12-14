import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { BoardFeed } from './feed/types.ts';
import {
  aroundTeams,
  readTeams,
  ROTATE_EVERY_MS,
  rotation,
  splitSlots,
  toggleTeam,
  topTeams,
} from './split.ts';

const board = (n: number): BoardFeed => ({
  held_back: false,
  full: true,
  problems: [],
  rows: Array.from({ length: n }, (_, i) => ({
    rank: i + 1,
    user_id: 100 + i,
    username: `t${i}`,
    display_name: `Team ${i}`,
    cells: [],
  })),
});

test('four teams or fewer fill two by two, more four by two, inside the frame', () => {
  assert.equal(splitSlots(1).length, 4);
  assert.equal(splitSlots(4).length, 4);
  assert.equal(splitSlots(5).length, 8);
  for (const slot of [...splitSlots(4), ...splitSlots(8)]) {
    assert.ok(slot.x >= 64 && slot.x + slot.w <= 1920 - 64, `${slot.x}`);
    assert.ok(slot.y >= 48 && slot.y + slot.h <= 1080 - 48 - 64, `${slot.y}`);
    assert.equal(Math.round((slot.w / slot.h) * 9), 16);
  }
});

test('a split reads each team once, at most eight', () => {
  assert.deepEqual(readTeams([3, 3, 'x', 0, -1, 2.5, 7]), [3, 7]);
  assert.deepEqual(
    readTeams(Array.from({ length: 12 }, (_, i) => i + 1)).length,
    8,
  );
  assert.deepEqual(readTeams(null), []);
});

test('picking a team adds it in place order, picking it again takes it out', () => {
  const b = board(10);
  let teams = toggleTeam(b, [], 105);
  teams = toggleTeam(b, teams, 101);
  teams = toggleTeam(b, teams, 103);
  assert.deepEqual(teams, [101, 103, 105]);
  assert.deepEqual(toggleTeam(b, teams, 103), [101, 105]);
  const full = topTeams(b, 8);
  assert.deepEqual(toggleTeam(b, full, 109), full);
});

test('top and around pick by place, around keeping the team inside the board', () => {
  const b = board(10);
  assert.deepEqual(topTeams(b, 4), [100, 101, 102, 103]);
  assert.deepEqual(aroundTeams(b, 105, 4), [104, 105, 106, 107]);
  assert.deepEqual(aroundTeams(b, 100, 4), [100, 101, 102, 103]);
  assert.deepEqual(
    aroundTeams(b, 109, 8),
    [102, 103, 104, 105, 106, 107, 108, 109],
  );
  assert.deepEqual(aroundTeams(b, 999, 4), []);
});

test('a rotating split steps down the board every twenty seconds and wraps', () => {
  const b = board(10);
  assert.deepEqual(rotation(b, 4, 0), [100, 101, 102, 103]);
  assert.deepEqual(rotation(b, 4, ROTATE_EVERY_MS), [104, 105, 106, 107]);
  assert.deepEqual(rotation(b, 4, 2 * ROTATE_EVERY_MS + 5), [108, 109]);
  assert.deepEqual(rotation(b, 4, 3 * ROTATE_EVERY_MS), [100, 101, 102, 103]);
  assert.deepEqual(rotation(board(0), 4, 0), []);
});
