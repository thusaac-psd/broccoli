import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { BoardFeed } from './feed/types.ts';
import {
  aroundTeams,
  insetOf,
  readTeams,
  ROTATE_EVERY_MS,
  rotation,
  SPLIT_AREA,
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

test('four teams or fewer fill two by two, more four by two, the whole area above the bar', () => {
  assert.equal(splitSlots(1).length, 4);
  assert.equal(splitSlots(4).length, 4);
  assert.equal(splitSlots(5).length, 8);
  for (const cells of [splitSlots(4), splitSlots(8)]) {
    const right = Math.max(...cells.map(({ cell }) => cell.x + cell.w));
    const bottom = Math.max(...cells.map(({ cell }) => cell.y + cell.h));
    assert.equal(right, SPLIT_AREA.x + SPLIT_AREA.w);
    assert.equal(bottom, SPLIT_AREA.y + SPLIT_AREA.h);
    for (const { cell, video } of cells) {
      assert.ok(cell.x >= 64 && cell.y >= 48, `${cell.x},${cell.y}`);
      // Above the bar, which starts 48 + 64 px from the foot.
      assert.ok(cell.y + cell.h <= 1080 - 48 - 64 - 16, `${cell.y}`);
      assert.ok(video.x >= cell.x && video.x + video.w <= cell.x + cell.w);
      assert.ok(video.y >= cell.y && video.y + video.h <= cell.y + cell.h);
      assert.equal(Math.round((video.w / video.h) * 9), 16);
    }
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

test('a slot’s webcam sits inside its screen, in the bottom right corner', () => {
  for (const { video } of [...splitSlots(4), ...splitSlots(8)]) {
    const cam = insetOf(video);
    assert.ok(cam.x > video.x + video.w / 2 && cam.y > video.y + video.h / 2);
    assert.ok(cam.x + cam.w < video.x + video.w);
    assert.ok(cam.y + cam.h < video.y + video.h);
    assert.ok(Math.abs(cam.w / cam.h - 16 / 9) < 0.05);
  }
});
