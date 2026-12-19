import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { BoardFeed, BoardRow } from '../feed/types.ts';
import { readAisles } from './editor/aisles.ts';
import {
  type Cell,
  cellBox,
  type Delivery,
  fittedName,
  type FloorProps,
  gridCells,
  layoutRooms,
  type Place,
  plan,
  readDeliveries,
  readFloor,
  runMarks,
  shownDeliveries,
  textEms,
} from './floor.ts';

const row = (id: number, rank: number): BoardRow => ({
  rank,
  user_id: id,
  username: `team${id}`,
  display_name: `Team ${id}`,
  cells: [],
});
const board = (ids: number[]): BoardFeed => ({
  held_back: false,
  full: true,
  problems: [],
  rows: ids.map((id, i) => row(id, i + 1)),
});
const props = (over: Partial<FloorProps> = {}): FloorProps => ({
  room: '',
  rows: 0,
  cols: 0,
  aisles: [],
  grid: '',
  ...over,
});

const places: Place[] = [
  { user_id: 1, room: 'Hall B', seat: 'B10' },
  { user_id: 2, room: 'Hall A', seat: 'A2' },
  { user_id: 3, room: 'Hall A', seat: 'A10' },
  { user_id: 4, room: 'Hall A', hostname: 'lab-a-01' },
  { user_id: 5, room: 'Hall B', seat: 'B9' },
];

test('each room fills its rows in seat order, numbers read as numbers', () => {
  const rooms = layoutRooms(
    places,
    board([1, 2, 3, 4, 5]),
    props({ cols: 2 }),
    () => 9,
  );
  assert.deepEqual(
    rooms.map((room) => room.name),
    ['Hall A', 'Hall B'],
  );
  const a = rooms[0]!;
  // A2 before A10; a seat with no label sorts by its machine's name.
  assert.deepEqual(
    a.cells.map((c) => [c.place.user_id, c.row, c.col]),
    [
      [2, 0, 0],
      [3, 0, 1],
      [4, 1, 0],
    ],
  );
  assert.equal(a.rows, 2);
  assert.deepEqual(
    rooms[1]!.cells.map((c) => c.place.user_id),
    [5, 1],
  );
});

test('one room by name; rows alone set the columns; aisles past the last column go', () => {
  const [a, ...rest] = layoutRooms(
    places,
    null,
    props({ room: 'Hall A', rows: 1, aisles: [1, 7] }),
    () => 9,
  );
  assert.equal(rest.length, 0);
  assert.equal(a!.cols, 3);
  assert.deepEqual(a!.aisles, [1]);
  assert.equal(a!.cells[0]!.team, null);
});

test('a pasted grid places teams by seat, hostname or username, and leaves gaps', () => {
  const grid = 'A2\t\tLAB-A-01\nteam1\tnobody';
  assert.deepEqual(gridCells(grid), [
    ['A2', '', 'LAB-A-01'],
    ['team1', 'nobody'],
  ]);
  const [room] = layoutRooms(
    places,
    board([1]),
    props({ grid: `${grid}\n\n` }),
    () => 9,
  );
  assert.deepEqual(
    room!.cells.map((c) => [c.place.user_id, c.row, c.col]),
    [
      [2, 0, 0],
      [4, 0, 2],
      [1, 1, 0],
    ],
  );
  assert.equal(room!.rows, 2);
  assert.equal(room!.cols, 3);
  // A room chosen places its own seats alone: team1 sits in Hall B.
  const [hallA] = layoutRooms(
    places,
    board([1]),
    props({ room: 'Hall A', grid }),
    () => 9,
  );
  assert.equal(hallA!.name, 'Hall A');
  assert.deepEqual(
    hallA!.cells.map((c) => c.place.user_id),
    [2, 4],
  );
  // Commas split a line too.
  assert.deepEqual(gridCells('a, b,,c'), [['a', 'b', '', 'c']]);
});

test('rooms are placed side by side or stacked, whichever gives wider cells', () => {
  const room = (name: string, cols: number, rows: number) => ({
    name,
    rows,
    cols,
    aisles: [],
    cells: [],
    desk: null,
  });
  const wide = [room('A', 12, 2), room('B', 12, 2)];
  // Two wide, short rooms stack in a tall block.
  assert.equal(plan(wide, 1000, 1000).across, 1);
  // And sit side by side in a short, wide one.
  assert.equal(plan(wide, 4000, 200).across, 2);
});

test('the floor route answer is read with a guard', () => {
  assert.equal(readFloor({}), null);
  assert.deepEqual(
    readFloor({ places: [{ user_id: 1, room: 'A', seat: 3 }, { room: 'B' }] }),
    [{ user_id: 1, room: 'A', seat: undefined, hostname: undefined }],
  );
});

test('aisles are typed as numbers, in either language’s separators', () => {
  assert.deepEqual(readAisles('8, 4，4 x 0 60 12'), [4, 8, 12]);
});

test('a seat shows its team, else its own label, else nothing, never a cut name', () => {
  const seat = (
    team: Partial<BoardRow> | null,
    place: Partial<Place>,
  ): Cell => ({
    row: 0,
    col: 0,
    place: { user_id: 1, ...place },
    team: team ? { ...row(1, 1), ...team } : null,
  });
  assert.ok(Math.abs(textEms('A12') - 1.8) < 1e-9);
  assert.ok(Math.abs(textEms('第 194 队') - 5) < 1e-9);
  const named = seat({ short_name: '第 194 队' }, { seat: 'C-07' });
  assert.equal(fittedName(named, 5), '第 194 队');
  assert.equal(fittedName(named, 3), 'C-07');
  assert.equal(fittedName(named, 2), '');
  // A seat with no label falls back to its machine.
  assert.equal(
    fittedName(seat({ short_name: '第 194 队' }, { hostname: 'h1' }), 2),
    'h1',
  );
  assert.equal(fittedName(seat(null, { seat: 'B9' }), 1.2), 'B9');
});

test('a desk by row and column takes its cell, and the seats fill around it', () => {
  const hallA = places.filter((p) => p.room === 'Hall A');
  const [room] = layoutRooms(
    hallA,
    board([2, 3, 4]),
    props({ room: 'Hall A', cols: 2, desk_row: 1, desk_col: 2 }),
    () => 9,
  );
  assert.deepEqual(room!.desk, { row: 0, col: 1 });
  assert.deepEqual(
    room!.cells.map((c) => [c.place.user_id, c.row, c.col]),
    [
      [2, 0, 0],
      [3, 1, 0],
      [4, 1, 1],
    ],
  );
  // A desk past the seats grows the room to hold it.
  const [far] = layoutRooms(
    hallA,
    null,
    props({ room: 'Hall A', cols: 2, desk_row: 5, desk_col: 3 }),
    () => 9,
  );
  assert.equal(far!.rows, 5);
  assert.equal(far!.cols, 3);
  // Every room drawn: a desk by row and column belongs to none of them.
  const rooms = layoutRooms(
    places,
    null,
    props({ cols: 2, desk_row: 1, desk_col: 1 }),
    () => 9,
  );
  assert.ok(rooms.every((r) => r.desk === null));
});

test('a pasted grid places its desk at the cell that says desk', () => {
  const [room] = layoutRooms(
    places,
    null,
    props({ grid: 'A2\tA10\nDesk\t\tB9' }),
    () => 9,
  );
  assert.deepEqual(room!.desk, { row: 1, col: 0 });
  assert.deepEqual(
    room!.cells.map((c) => [c.place.user_id, c.row, c.col]),
    [
      [2, 0, 0],
      [3, 0, 1],
      [5, 1, 2],
    ],
  );
});

const solvedBoard = (): BoardFeed => ({
  held_back: true,
  full: true,
  problems: [
    { id: 10, label: 'A' },
    { id: 11, label: 'B' },
  ],
  rows: [
    { ...row(2, 1), cells: [{ status: 'solved' }, { status: 'pending' }] },
    { ...row(3, 2), cells: [{ status: 'untried' }, { status: 'solved' }] },
  ],
});

test('a delivery feed answer is read with a guard', () => {
  assert.equal(readDeliveries({}), null);
  assert.deepEqual(
    readDeliveries({
      deliveries: [
        { user_id: 2, problem_id: 10, color: '#FF0000', state: 'out' },
        { user_id: 2, problem_id: 11, color: 'red', state: 'handed' },
        { user_id: 3, problem_id: 11, state: 'lost' },
        { user_id: '3', problem_id: 11, state: 'out' },
      ],
    }),
    [
      { user_id: 2, problem_id: 10, color: '#FF0000', state: 'out' },
      { user_id: 2, problem_id: 11, color: undefined, state: 'handed' },
    ],
  );
});

test('only a delivery the board shows solved is drawn, whatever the feed lists', () => {
  const feed: Delivery[] = [
    { user_id: 3, problem_id: 11, state: 'handed' },
    // The board shows B pending for team 2 (frozen): nothing draws.
    { user_id: 2, problem_id: 11, state: 'out' },
    { user_id: 2, problem_id: 10, state: 'out' },
    { user_id: 2, problem_id: 10, state: 'handed' },
    // A team or problem the board does not list draws nothing.
    { user_id: 9, problem_id: 10, state: 'out' },
    { user_id: 2, problem_id: 99, state: 'out' },
  ];
  assert.deepEqual(
    shownDeliveries(feed, solvedBoard()).map((d) => [
      d.user_id,
      d.problem_id,
      d.state,
    ]),
    [
      [2, 10, 'out'],
      [3, 11, 'handed'],
    ],
  );
  assert.deepEqual(shownDeliveries(feed, null), []);
  assert.deepEqual(shownDeliveries(null, solvedBoard()), []);
});

test('a delivery on its way runs from the desk to a dot on its seat', () => {
  const [room] = layoutRooms(
    places.filter((p) => p.room === 'Hall A'),
    solvedBoard(),
    props({ room: 'Hall A', cols: 3, desk_row: 2, desk_col: 3 }),
    () => 9,
  );
  const shown: Delivery[] = [
    { user_id: 2, problem_id: 10, color: '#d4a72c', state: 'out' },
    { user_id: 2, problem_id: 11, state: 'handed' },
    { user_id: 3, problem_id: 11, state: 'handed' },
  ];
  const marks = runMarks(room!, shown, 200);
  const desk = cellBox(room!, 1, 2, 200);
  const seat = cellBox(room!, 0, 0, 200);
  assert.equal(marks.length, 3);
  assert.deepEqual(marks[0]!.from, {
    x: desk.x + desk.w / 2,
    y: desk.y + desk.h / 2,
  });
  // Both of a seat's dots sit on its top edge, inside it, the first right.
  assert.equal(marks[0]!.y, seat.y);
  assert.ok(marks[0]!.x > marks[1]!.x);
  assert.ok(marks[1]!.x - marks[1]!.r >= seat.x);
  assert.ok(marks[0]!.x + marks[0]!.r <= seat.x + seat.w);
  // A handed delivery has no line.
  assert.equal(marks[1]!.from, null);
  // With no desk, a delivery on its way is a dot alone.
  const bare = { ...room!, desk: null };
  assert.equal(runMarks(bare, shown, 200)[0]!.from, null);
});
