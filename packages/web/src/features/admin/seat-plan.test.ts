import assert from 'node:assert/strict';
import test from 'node:test';

import { readSeating, type SeatedTeam, seatPosition } from './seat-plan.ts';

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
    [['Hall A', 'A1', ['t1', 't2']]],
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
