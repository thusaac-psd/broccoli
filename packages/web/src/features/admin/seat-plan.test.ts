import assert from 'node:assert/strict';
import test from 'node:test';

import {
  columnBlocks,
  deskKey,
  newSeatingIssues,
  readSeating,
  type SeatedTeam,
  seatPosition,
  seatSlots,
  teamMatches,
} from './seat-plan.ts';

const team = (
  username: string,
  room: string | null,
  seat: string | null,
  machine: string | null = null,
): SeatedTeam => ({ username, display_name: username, room, seat, machine });

test('a seat label reads as a row and a number', () => {
  assert.deepEqual(seatPosition('A12'), { row: 'A', number: 12 });
  assert.deepEqual(seatPosition('a-03'), { row: 'a', number: 3 });
  assert.deepEqual(seatPosition('3-14'), { row: '3', number: 14 });
  assert.deepEqual(seatPosition('27'), { row: '', number: 27 });
  assert.deepEqual(seatPosition('3排14座'), { row: '3排', number: 14 });
  assert.deepEqual(seatPosition('Ａ１２'), { row: 'A', number: 12 });
  assert.deepEqual(seatPosition('Stage'), { row: 'Stage', number: null });
});

test('a room is drawn as rows in walking order, with short gaps as empty seats', () => {
  const seating = readSeating([
    team('t1', 'Hall A', 'B2'),
    team('t2', 'Hall A', 'A20'),
    team('t3', 'Hall A', 'A2'),
    team('t4', 'Hall A', 'A4'),
    team('t5', 'Hall A', null),
    team('t6', null, null),
  ]);
  assert.equal(seating.total, 6);
  assert.equal(seating.seated, 4);
  assert.deepEqual(
    seating.rooms.map((r) => [r.room, r.teams, r.seated]),
    [
      ['Hall A', 5, 4],
      [null, 1, 0],
    ],
  );
  const hall = seating.rooms[0]!;
  assert.deepEqual(
    hall.rows.map((row) => [row.label, row.cells.map((c) => c.seat)]),
    [
      ['A', ['A2', null, 'A4', 'A20']],
      ['B', ['B2']],
    ],
  );
  assert.deepEqual(hall.columns, { first: 2, last: 20 });
  assert.deepEqual(
    hall.unseated.map((t) => t.username),
    ['t5'],
  );
});

test('a room whose seats name no row is one row that wraps', () => {
  const seating = readSeating([
    team('t1', 'Lab', '10'),
    team('t2', 'Lab', '9'),
  ]);
  const lab = seating.rooms[0]!;
  assert.deepEqual(
    lab.rows.map((row) => row.cells.map((c) => c.seat)),
    [['9', '10']],
  );
  assert.equal(lab.columns, null);
});

test('two teams on one seat, one machine named twice and a room spelled two ways are named', () => {
  const seating = readSeating([
    team('t1', 'Hall A', 'A1', 'lab-01'),
    team('t2', 'Hall A', 'a1', 'LAB-01'),
    team('t3', 'hall  a', 'A1'),
    team('t4', 'Hall B', 'A1'),
  ]);
  assert.deepEqual(
    seating.conflicts.map((c) => [
      c.room,
      c.seat,
      c.teams.map((t) => t.username),
    ]),
    [['Hall A', 'A1', ['t1', 't2', 't3']]],
  );
  assert.deepEqual(
    seating.machineConflicts.map((c) => [c.machine, c.teams.length]),
    [['lab-01', 2]],
  );
  assert.deepEqual(seating.lookalikeRooms, [['Hall A', 'hall  a']]);
  // One seat drawn once, holding both teams.
  const hall = seating.rooms.find((r) => r.room === 'Hall A')!;
  assert.equal(hall.rows[0]!.cells[0]!.teams.length, 2);
});

// The server's `desk_key` (`packages/server/src/models/contest.rs`) is pinned
// to the same vectors.
test('two spellings of one desk share a key', () => {
  for (const [label, key] of [
    ['A1', 'a1'],
    ['A01', 'a1'],
    ['A-1', 'a1'],
    [' a_001 ', 'a1'],
    ['Ａ１', 'a1'],
    ['Ａ－０１', 'a1'],
    ['A10', 'a10'],
    ['A0', 'a0'],
    ['A00', 'a0'],
    ['1A', '1a'],
    ['1-11', '1-11'],
    ['01 / 11', '1-11'],
    ['11-1', '11-1'],
    ['111', '111'],
    ['Hall A', 'halla'],
    ['hall-a', 'halla'],
    ['Hall 2.3-B', 'hall2-3b'],
    ['三楼 02', '三楼2'],
  ] as const) {
    assert.equal(deskKey(label), key, label);
  }
});

test('one seat written several ways is drawn once and named as a clash', () => {
  const seating = readSeating([
    team('t1', 'Hall A', 'A1'),
    team('t2', 'Hall A', 'A01'),
    team('t3', 'Hall A', 'Ａ－１'),
    team('t4', 'Hall A', 'a-2'),
  ]);
  const hall = seating.rooms[0]!;
  assert.deepEqual(
    hall.rows.map((row) => [row.label, row.cells.map((c) => c.teams.length)]),
    [['A', [3, 1]]],
  );
  assert.deepEqual(
    seating.conflicts.map((c) => c.teams.map((t) => t.username)),
    [['t1', 't2', 't3']],
  );
});

test('two seats that share a number share its place in the row', () => {
  const seating = readSeating([
    team('t1', 'Hall A', 'A12R'),
    team('t2', 'Hall A', 'A12L'),
    team('t3', 'Hall A', 'A14'),
    team('t4', 'Hall A', 'B12'),
  ]);
  const hall = seating.rooms[0]!;
  assert.deepEqual(hall.columns, { first: 12, last: 14 });
  assert.deepEqual(
    seatSlots(hall.rows[0]!.cells).map((slot) => slot.map((c) => c.seat)),
    [['A12L', 'A12R'], [null], ['A14']],
  );
  assert.deepEqual(seating.conflicts, []);
});

test('a printed row wraps into blocks of about the same width', () => {
  assert.deepEqual(columnBlocks({ first: 1, last: 12 }, 12), [
    { first: 1, last: 12 },
  ]);
  assert.deepEqual(columnBlocks({ first: 1, last: 26 }, 12), [
    { first: 1, last: 9 },
    { first: 10, last: 18 },
    { first: 19, last: 26 },
  ]);
  assert.deepEqual(columnBlocks({ first: 5, last: 17 }, 12), [
    { first: 5, last: 11 },
    { first: 12, last: 17 },
  ]);
});

test('a search finds a team by its names, its machine or its seat however written', () => {
  const t = { ...team('t1', 'Hall A', 'A01', 'lab-07'), short_name: 'THU-1' };
  for (const query of ['T1', 'thu', 'a1', 'A-1', 'a01', 'LAB-07', ' t1 ']) {
    assert.equal(teamMatches(t, query), true, query);
  }
  for (const query of ['a10', 'zju', '', '  ']) {
    assert.equal(teamMatches(t, query), false, query);
  }
});

test('only the clashes a change makes are new', () => {
  const before = [
    team('t1', 'Hall A', 'A1'),
    team('t2', 'Hall A', 'A1'),
    team('t3', 'Hall B', 'A1'),
    team('t4', 'Hall B', 'A2', 'lab-1'),
    team('t5', 'Hall B', 'A3', 'lab-1'),
  ];
  const moved = (username: string, room: string) =>
    before.map((t) => (t.username === username ? { ...t, room } : t));
  const issues = (after: SeatedTeam[]) => {
    const found = newSeatingIssues(readSeating(before), readSeating(after));
    return [
      found.conflicts.map((c) => c.teams.map((t) => t.username)),
      found.machineConflicts.length,
      found.lookalikeRooms,
    ];
  };
  assert.deepEqual(issues(before), [[], 0, []]);
  assert.deepEqual(issues(moved('t4', 'Hall C')), [[], 0, []]);
  // A third team on a seat two already share is a clash of its own.
  assert.deepEqual(issues(moved('t3', 'Hall A')), [
    [['t1', 't2', 't3']],
    0,
    [],
  ]);
  assert.deepEqual(issues(moved('t4', 'hall-a')), [
    [],
    0,
    [['Hall A', 'hall-a']],
  ]);
  // One team less on it is not.
  assert.deepEqual(issues(before.slice(1)), [[], 0, []]);
});

test('a deleted account sits nowhere', () => {
  const seating = readSeating([
    team('t1', 'Hall A', 'A1', 'lab-1'),
    { ...team('gone', 'hall-a', 'A1', 'lab-1'), is_deleted: true },
  ]);
  assert.equal(seating.total, 1);
  assert.deepEqual(
    seating.rooms.map((room) => room.room),
    ['Hall A'],
  );
  assert.deepEqual(
    [seating.conflicts, seating.machineConflicts, seating.lookalikeRooms],
    [[], [], []],
  );
});
