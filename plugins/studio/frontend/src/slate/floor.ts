// A floor map's seats, laid out: each room a grid of cells, from the rows,
// columns and aisles a block names or a grid pasted from a spreadsheet, and
// the cell size that fits every room into the block.

import type { BoardFeed, BoardRow } from '../feed/types.ts';

const collator = new Intl.Collator(undefined, {
  numeric: true,
  sensitivity: 'base',
});

/** One team's place, as the `floor` route answers it. */
export interface Place {
  user_id: number;
  room?: string;
  seat?: string;
  hostname?: string;
}

/** The places in the `floor` route's answer, each read with a guard;
    null for an answer that is not one. */
export function readFloor(body: unknown): Place[] | null {
  const places = (body as { places?: unknown } | null)?.places;
  if (!Array.isArray(places)) return null;
  const text = (value: unknown) =>
    typeof value === 'string' ? value : undefined;
  return places.flatMap((raw: unknown) => {
    const place = raw as Record<string, unknown> | null;
    if (!place || typeof place.user_id !== 'number') return [];
    return [
      {
        user_id: place.user_id,
        room: text(place.room),
        seat: text(place.seat),
        hostname: text(place.hostname),
      },
    ];
  });
}

/** The rooms teams sit in, by name, in order. */
export const floorRooms = (places: Place[] | null): string[] =>
  [
    ...new Set(
      (places ?? []).flatMap((place) => (place.room ? [place.room] : [])),
    ),
  ].sort(collator.compare);

/** How a floor block lays its seats out. */
export interface FloorProps {
  /** One room by name, or every room for "". */
  room: string;
  /** 0: as many as the room needs. */
  rows: number;
  /** 0: what fits the block best. */
  cols: number;
  /** The columns an aisle follows, counted from 1. */
  aisles: number[];
  /** Pasted from a spreadsheet: a row a line, a cell a seat label, hostname
      or username; an empty cell is no seat. Set, it places every seat of
      `room`, or of every room for "". */
  grid: string;
  /** The plugin whose delivery feed the map draws (as the contest's feed
      lookup names it); unset or "" draws none. */
  deliveries?: string;
  /** Where the desk deliveries leave from, counted from 1, in a block that
      lays out one room by rows and columns; unset or 0 for no desk. A
      pasted grid names its desk with a `desk` cell instead. */
  desk_row?: number;
  desk_col?: number;
}

/** A seat in its room's grid. */
export interface Cell {
  row: number;
  col: number;
  place: Place;
  /** The team's row on the public board; null for a team it does not list. */
  team: BoardRow | null;
}

export interface Room {
  /** "" for seats with no room. */
  name: string;
  rows: number;
  cols: number;
  aisles: number[];
  cells: Cell[];
  /** The desk deliveries leave from, where the layout names one. */
  desk: { row: number; col: number } | null;
}

/** The text of a pasted grid's cell that marks the desk. */
const DESK = 'desk';

/** Where a place sorts in its room: by seat label, then machine. */
const sortKey = (place: Place, team: BoardRow | null): string =>
  place.seat ?? place.hostname ?? team?.username ?? '';

/** The cells of a pasted grid: a row a line, cells split by tabs (a
    spreadsheet's copy) or commas. */
export function gridCells(text: string): string[][] {
  const lines = text.replace(/\r/g, '').split('\n');
  while (lines.length > 0 && lines[lines.length - 1]!.trim() === '') {
    lines.pop();
  }
  return lines.map((line) =>
    line.split(line.includes('\t') ? '\t' : ',').map((cell) => cell.trim()),
  );
}

/**
 * The rooms `props` draws of `places`, each team with its board row.
 * A grid names its seats; otherwise each room's teams fill its rows in seat
 * order, `cols` across where the block names it and `autoCols` where not.
 */
export function layoutRooms(
  places: Place[],
  board: BoardFeed | null,
  props: FloorProps,
  autoCols: (seats: number) => number,
): Room[] {
  const rows = new Map<number, BoardRow>();
  for (const row of board?.rows ?? []) rows.set(row.user_id, row);
  const teamOf = (place: Place) => rows.get(place.user_id) ?? null;

  if (props.grid.trim() !== '') {
    const byName = new Map<string, Place>();
    for (const place of places) {
      if (props.room !== '' && place.room !== props.room) continue;
      const team = teamOf(place);
      for (const name of [place.seat, place.hostname, team?.username]) {
        if (name) byName.set(name.toLowerCase(), place);
      }
    }
    const grid = gridCells(props.grid);
    const cells: Cell[] = [];
    let desk: Room['desk'] = null;
    grid.forEach((line, row) =>
      line.forEach((name, col) => {
        const place = name ? byName.get(name.toLowerCase()) : undefined;
        if (place) cells.push({ row, col, place, team: teamOf(place) });
        else if (name.toLowerCase() === DESK) desk ??= { row, col };
      }),
    );
    return [
      {
        name: props.room,
        rows: grid.length,
        cols: Math.max(0, ...grid.map((line) => line.length)),
        aisles: [],
        cells,
        desk,
      },
    ];
  }

  const groups = new Map<string, Place[]>();
  for (const place of places) {
    const room = place.room ?? '';
    if (props.room !== '' && room !== props.room) continue;
    groups.set(room, [...(groups.get(room) ?? []), place]);
  }
  const aisles = props.aisles.filter((a) => a > 0).sort((a, b) => a - b);
  // A desk by row and column belongs to one room, so it stands only where
  // the block draws one.
  const deskAt =
    groups.size === 1 && (props.desk_row ?? 0) > 0 && (props.desk_col ?? 0) > 0
      ? { row: props.desk_row! - 1, col: props.desk_col! - 1 }
      : null;
  return [...groups.keys()]
    .sort((a, b) => (a === '' ? 1 : b === '' ? -1 : collator.compare(a, b)))
    .map((name) => {
      const seated = groups
        .get(name)!
        .map((place) => ({ place, team: teamOf(place) }))
        .sort((a, b) =>
          collator.compare(sortKey(a.place, a.team), sortKey(b.place, b.team)),
        );
      // The desk takes a cell of its own, which the seats fill around.
      const n = seated.length + (deskAt ? 1 : 0);
      const cols = Math.max(
        props.cols > 0
          ? props.cols
          : props.rows > 0
            ? Math.ceil(n / props.rows)
            : autoCols(n),
        deskAt ? deskAt.col + 1 : 0,
      );
      const desk = deskAt ? deskAt.row * cols + deskAt.col : -1;
      const at = (i: number) => (desk >= 0 && i >= desk ? i + 1 : i);
      const last = seated.length > 0 ? at(seated.length - 1) : -1;
      const rowCount = Math.max(
        props.rows,
        Math.ceil((last + 1) / Math.max(1, cols)),
        deskAt ? deskAt.row + 1 : 0,
      );
      return {
        name,
        rows: rowCount,
        cols,
        aisles: aisles.filter((a) => a < cols),
        cells: seated.map(({ place, team }, i) => ({
          row: Math.floor(at(i) / cols),
          col: at(i) % cols,
          place,
          team,
        })),
        desk: deskAt,
      };
    });
}

/** A cell's height for its width, and the gaps, in cell widths. */
export const SHAPE = { height: 0.5, gap: 0.08, aisle: 0.5 };
/** A room's heading and the room between rooms, in slate pixels. */
export const ROOM = { head: 48, gap: 48 };

/** Where a room's column `col` starts, in cell widths from its left. */
export const colAt = (room: Room, col: number): number =>
  col * (1 + SHAPE.gap) +
  room.aisles.filter((a) => a <= col).length * SHAPE.aisle;

/** A room's size in cell widths. */
const roomSize = (room: Room) => ({
  w: room.cols > 0 ? colAt(room, room.cols - 1) + 1 : 0,
  h: room.rows > 0 ? room.rows * (SHAPE.height + SHAPE.gap) - SHAPE.gap : 0,
});

/** The rooms placed in a grid of rooms, `across` to a line, and the width
    of a cell that fits them all in `w` × `h`. */
export interface Plan {
  cell: number;
  across: number;
  /** Each room's top left, in slate pixels from the block's. */
  at: { x: number; y: number }[];
}

/** The plan with the widest cells for `rooms` in `w` × `h`. */
export function plan(rooms: Room[], w: number, h: number): Plan {
  let best: Plan = { cell: 0, across: 1, at: [] };
  for (let across = 1; across <= rooms.length; across += 1) {
    const lines = Math.ceil(rooms.length / across);
    const widths = Array.from({ length: across }, () => 0);
    const heights = Array.from({ length: lines }, () => 0);
    rooms.forEach((room, i) => {
      const size = roomSize(room);
      widths[i % across] = Math.max(widths[i % across]!, size.w);
      heights[Math.floor(i / across)] = Math.max(
        heights[Math.floor(i / across)]!,
        size.h,
      );
    });
    const units = {
      w: widths.reduce((a, b) => a + b, 0),
      h: heights.reduce((a, b) => a + b, 0),
    };
    const roomW = w - ROOM.gap * (across - 1);
    const roomH = h - ROOM.head * lines - ROOM.gap * (lines - 1);
    const cell = Math.min(
      units.w > 0 ? roomW / units.w : 0,
      units.h > 0 ? roomH / units.h : 0,
    );
    if (cell <= best.cell) continue;
    const at = rooms.map((_, i) => {
      const col = i % across;
      const line = Math.floor(i / across);
      return {
        x:
          widths.slice(0, col).reduce((a, b) => a + b, 0) * cell +
          col * ROOM.gap,
        y:
          heights.slice(0, line).reduce((a, b) => a + b, 0) * cell +
          line * (ROOM.head + ROOM.gap),
      };
    });
    best = { cell, across, at };
  }
  return best;
}

/** The column count that gives `rooms` of these sizes the widest cells in
    `w` × `h`, every room laid out at the same count. */
export function bestCols(
  sizes: number[],
  w: number,
  h: number,
  rooms: (cols: number) => Room[],
): number {
  const most = Math.max(1, ...sizes);
  let best = { cols: 1, cell: 0 };
  for (let cols = 1; cols <= Math.min(60, most); cols += 1) {
    const { cell } = plan(rooms(cols), w, h);
    if (cell > best.cell) best = { cols, cell };
  }
  return best.cols;
}

/** The name a seat shows: the team's short name, else its name, else the
    seat's own label. */
export const seatName = (cell: Cell): string =>
  cell.team?.short_name ??
  cell.team?.display_name ??
  cell.place.seat ??
  cell.place.hostname ??
  '';

/** About how wide `text` sets, in ems: a Han, kana or Hangul character or
    a full-width form one em, anything else six tenths of one. */
export function textEms(text: string): number {
  let ems = 0;
  for (const char of text) {
    const code = char.codePointAt(0)!;
    const wide =
      (code >= 0x1100 && code <= 0x115f) ||
      (code >= 0x2e80 && code <= 0xa4cf) ||
      (code >= 0xac00 && code <= 0xd7a3) ||
      (code >= 0xf900 && code <= 0xfaff) ||
      (code >= 0xfe30 && code <= 0xfe4f) ||
      (code >= 0xff00 && code <= 0xff60) ||
      (code >= 0xffe0 && code <= 0xffe6) ||
      code >= 0x20000;
    ems += wide ? 1 : 0.6;
  }
  return ems;
}

/** The name a seat `room` ems wide shows: [`seatName`] when it fits, else
    the seat's own label, else nothing, so a seat never shows a name cut
    to its first characters. */
export function fittedName(cell: Cell, room: number): string {
  const label = cell.place.seat ?? cell.place.hostname;
  for (const name of [seatName(cell), label]) {
    if (name && textEms(name) <= room) return name;
  }
  return '';
}

/** A hand-out a `deliveries` feed lists: on its way to a team's seat, or
    handed over a moment ago. */
export interface Delivery {
  user_id: number;
  problem_id: number;
  /** The problem's colour, as `#rrggbb`. */
  color?: string;
  state: 'out' | 'handed';
}

const COLOR = /^#[0-9a-f]{6}$/i;

/** The deliveries in a `deliveries` feed's answer, each read with a guard;
    null for an answer that is not one. */
export function readDeliveries(body: unknown): Delivery[] | null {
  const list = (body as { deliveries?: unknown } | null)?.deliveries;
  if (!Array.isArray(list)) return null;
  return list.flatMap((raw: unknown) => {
    const d = raw as Record<string, unknown> | null;
    if (
      !d ||
      typeof d.user_id !== 'number' ||
      typeof d.problem_id !== 'number' ||
      (d.state !== 'out' && d.state !== 'handed')
    ) {
      return [];
    }
    return [
      {
        user_id: d.user_id,
        problem_id: d.problem_id,
        color:
          typeof d.color === 'string' && COLOR.test(d.color)
            ? d.color
            : undefined,
        state: d.state,
      },
    ];
  });
}

/**
 * The deliveries a map may draw: only those for a cell the public board
 * shows solved, so a feed that runs ahead of the board, or lists a solve a
 * rejudge took back, puts nothing on air the board does not. In the
 * board's problem order, one a team and problem.
 */
export function shownDeliveries(
  deliveries: Delivery[] | null | undefined,
  board: BoardFeed | null,
): Delivery[] {
  if (!deliveries || !board) return [];
  const column = new Map(board.problems.map((p, i) => [p.id, i]));
  const rows = new Map(board.rows.map((row) => [row.user_id, row]));
  const seen = new Set<string>();
  return deliveries
    .filter((d) => {
      const i = column.get(d.problem_id);
      const cell = i === undefined ? undefined : rows.get(d.user_id)?.cells[i];
      const key = `${d.user_id}:${d.problem_id}`;
      if (cell?.status !== 'solved' || seen.has(key)) return false;
      seen.add(key);
      return true;
    })
    .sort(
      (a, b) =>
        a.user_id - b.user_id ||
        column.get(a.problem_id)! - column.get(b.problem_id)!,
    );
}

/** Where row `row`, column `col` of `room` sits, in slate pixels from the
    room's top left, for cells `cell` wide. */
export function cellBox(
  room: Room,
  row: number,
  col: number,
  cell: number,
): { x: number; y: number; w: number; h: number } {
  const h = cell * SHAPE.height;
  return {
    x: colAt(room, col) * cell,
    y: ROOM.head + row * (h + SHAPE.gap * cell),
    w: cell,
    h,
  };
}

/** A delivery as a map draws it: a dot on its seat's top edge and, while it
    is on its way, a line to it from the desk. */
export interface RunMark {
  user_id: number;
  problem_id: number;
  state: Delivery['state'];
  color: string | undefined;
  /** The dot's centre and radius. */
  x: number;
  y: number;
  r: number;
  /** Where the line starts: the desk's centre; null for no line. */
  from: { x: number; y: number } | null;
}

/**
 * The marks of `room` for `shown` (`shownDeliveries`), cells `cell` wide.
 * A seat's dots line up from its right along its top edge, in the board's
 * problem order, as many as fit; a delivery on its way draws its line only
 * where the room has a desk.
 */
export function runMarks(
  room: Room,
  shown: Delivery[],
  cell: number,
): RunMark[] {
  const seats = new Map(room.cells.map((c) => [c.place.user_id, c]));
  const desk = room.desk
    ? cellBox(room, room.desk.row, room.desk.col, cell)
    : null;
  const from = desk ? { x: desk.x + desk.w / 2, y: desk.y + desk.h / 2 } : null;
  const r = Math.max(5, Math.min(14, Math.round(cell * SHAPE.height * 0.14)));
  const step = r * 2.6;
  const fits = Math.max(1, Math.floor((cell - r) / step));
  const placed = new Map<number, number>();
  const marks: RunMark[] = [];
  for (const d of shown) {
    const seat = seats.get(d.user_id);
    if (!seat) continue;
    const k = placed.get(d.user_id) ?? 0;
    if (k >= fits) continue;
    placed.set(d.user_id, k + 1);
    const box = cellBox(room, seat.row, seat.col, cell);
    marks.push({
      user_id: d.user_id,
      problem_id: d.problem_id,
      state: d.state,
      color: d.color,
      x: box.x + box.w - r * 1.6 - k * step,
      y: box.y,
      r,
      from: d.state === 'out' ? from : null,
    });
  }
  return marks;
}
