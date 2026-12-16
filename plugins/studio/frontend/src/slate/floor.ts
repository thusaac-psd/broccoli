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
}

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
    grid.forEach((line, row) =>
      line.forEach((name, col) => {
        const place = name ? byName.get(name.toLowerCase()) : undefined;
        if (place) cells.push({ row, col, place, team: teamOf(place) });
      }),
    );
    return [
      {
        name: props.room,
        rows: grid.length,
        cols: Math.max(0, ...grid.map((line) => line.length)),
        aisles: [],
        cells,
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
  return [...groups.keys()]
    .sort((a, b) => (a === '' ? 1 : b === '' ? -1 : collator.compare(a, b)))
    .map((name) => {
      const seated = groups
        .get(name)!
        .map((place) => ({ place, team: teamOf(place) }))
        .sort((a, b) =>
          collator.compare(sortKey(a.place, a.team), sortKey(b.place, b.team)),
        );
      const n = seated.length;
      const cols =
        props.cols > 0
          ? props.cols
          : props.rows > 0
            ? Math.ceil(n / props.rows)
            : autoCols(n);
      const rowCount = Math.max(props.rows, Math.ceil(n / Math.max(1, cols)));
      return {
        name,
        rows: rowCount,
        cols,
        aisles: aisles.filter((a) => a < cols),
        cells: seated.map(({ place, team }, i) => ({
          row: Math.floor(i / cols),
          col: i % cols,
          place,
          team,
        })),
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
