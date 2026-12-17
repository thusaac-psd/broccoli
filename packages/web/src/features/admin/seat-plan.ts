/**
 * A contest's seating read as a venue: its rooms, each room's rows of seats
 * in the order a person walks them, and what is wrong with it (two teams on
 * one seat, one machine named twice, a room spelled two ways).
 *
 * A seat is free text. Its label is read as a row and a number ("A12" is
 * row A, seat 12; "3-14" is row 3, seat 14; "27" is seat 27 of the room's
 * one row), which is enough to draw a room without a floor plan.
 */

/** A team and where it sits, as the seat chart reads it. */
export interface SeatedTeam {
  username: string;
  display_name: string;
  short_name?: string | null;
  organization?: string | null;
  room?: string | null;
  seat?: string | null;
  /** The hostname of the team's machine. */
  machine?: string | null;
  members?: readonly string[];
}

const collator = new Intl.Collator('und', {
  numeric: true,
  sensitivity: 'base',
});

/** Orders text the way seats are read: "A2" before "A10", case aside. */
export function naturalCompare(a: string, b: string): number {
  return collator.compare(a, b);
}

/** The key two spellings of one room or seat share: trimmed, case folded. */
export function placeKey(text: string | null | undefined): string {
  return (text ?? '').normalize('NFKC').trim().toLowerCase();
}

/**
 * The key rooms that read the same share: `placeKey` without spaces or
 * punctuation, so "Hall A", "hall  a" and "Hall-A" are one room typed
 * three ways.
 */
function lookalikeKey(room: string): string {
  return placeKey(room).replace(/[\s\p{P}]+/gu, '');
}

/** A seat label as a row and a number in it. */
export interface SeatPosition {
  /** The row as written ("A", "3", "" for a room of one row). */
  row: string;
  /** The seat's number in its row, or null when the label has none. */
  number: number | null;
}

/**
 * Where the seat `label` is in its room: the last run of digits is its
 * number, and what comes before it, less a trailing separator, its row.
 */
export function seatPosition(label: string): SeatPosition {
  const text = label.normalize('NFKC').trim();
  const match = /^(.*?)(\d+)\D*$/u.exec(text);
  if (!match) return { row: text, number: null };
  const row = (match[1] ?? '').replace(/[\s\-_.·#:/]+$/u, '').trim();
  return { row, number: Number(match[2]) };
}

/** One seat of a chart: its label and the teams the plan puts on it. */
export interface ChartCell {
  /** The seat as written, or null for a gap in the row's numbering. */
  seat: string | null;
  number: number | null;
  /** One team, or several when the plan seats them on one seat. */
  teams: SeatedTeam[];
}

export interface ChartRow {
  /** The row as written, "" for a room whose seats name no row. */
  label: string;
  cells: ChartCell[];
}

export interface RoomChart {
  /** The room as written, or null for teams with no room. */
  room: string | null;
  teams: number;
  seated: number;
  rows: ChartRow[];
  /** The teams of the room with no seat, in name order. */
  unseated: SeatedTeam[];
  /**
   * The seat numbers the rows share, lowest and highest, when every row is
   * numbered and they fit one grid: seat 5 of each row then sits in one
   * column, as in the room. Null when rows wrap on their own.
   */
  columns: { first: number; last: number } | null;
}

/** The most columns a room is drawn with before its rows wrap instead. */
const ALIGNED_COLUMNS_MAX = 40;

/** The longest run of missing numbers drawn as empty seats. */
const GAP_MAX = 6;

function rowCells(cells: ChartCell[]): ChartCell[] {
  const sorted = [...cells].sort(
    (a, b) =>
      (a.number ?? Infinity) - (b.number ?? Infinity) ||
      naturalCompare(a.seat ?? '', b.seat ?? ''),
  );
  const filled: ChartCell[] = [];
  for (const cell of sorted) {
    const last = filled.at(-1);
    if (last?.number != null && cell.number != null) {
      const missing = cell.number - last.number - 1;
      if (missing > 0 && missing <= GAP_MAX) {
        for (let n = last.number + 1; n < cell.number; n += 1) {
          filled.push({ seat: null, number: n, teams: [] });
        }
      }
    }
    filled.push(cell);
  }
  return filled;
}

function roomChart(room: string | null, teams: SeatedTeam[]): RoomChart {
  const rows = new Map<
    string,
    { label: string; seats: Map<string, ChartCell> }
  >();
  const unseated: SeatedTeam[] = [];
  for (const team of teams) {
    const seat = team.seat?.trim();
    if (!seat) {
      unseated.push(team);
      continue;
    }
    const position = seatPosition(seat);
    const rowKey = placeKey(position.row);
    let row = rows.get(rowKey);
    if (!row) {
      row = { label: position.row, seats: new Map() };
      rows.set(rowKey, row);
    }
    const cell = row.seats.get(placeKey(seat));
    if (cell) cell.teams.push(team);
    else {
      row.seats.set(placeKey(seat), {
        seat,
        number: position.number,
        teams: [team],
      });
    }
  }
  const chartRows = [...rows.values()]
    .sort((a, b) => naturalCompare(a.label, b.label))
    .map((row) => ({
      label: row.label,
      cells: rowCells([...row.seats.values()]),
    }));
  const numbers = chartRows.flatMap((row) =>
    row.cells.map((cell) => cell.number),
  );
  let columns: RoomChart['columns'] = null;
  if (
    chartRows.length > 1 &&
    numbers.length > 0 &&
    numbers.every((n) => n !== null)
  ) {
    const first = Math.min(...(numbers as number[]));
    const last = Math.max(...(numbers as number[]));
    if (last - first < ALIGNED_COLUMNS_MAX) columns = { first, last };
  }
  unseated.sort((a, b) => naturalCompare(a.username, b.username));
  return {
    room,
    teams: teams.length,
    seated: teams.length - unseated.length,
    rows: chartRows,
    unseated,
    columns,
  };
}

/** Two or more teams on one seat of one room. */
export interface SeatConflict {
  room: string | null;
  seat: string;
  teams: SeatedTeam[];
}

/** One machine named by two or more teams. */
export interface MachineConflict {
  machine: string;
  teams: SeatedTeam[];
}

/** A contest's seating, read. */
export interface Seating {
  total: number;
  seated: number;
  /** Rooms in natural order, the teams with no room last. */
  rooms: RoomChart[];
  conflicts: SeatConflict[];
  machineConflicts: MachineConflict[];
  /** Rooms that read the same but are spelled differently, each group in
      order of size. */
  lookalikeRooms: string[][];
}

function grouped<T>(items: readonly T[], key: (item: T) => string | null) {
  const groups = new Map<string, T[]>();
  for (const item of items) {
    const k = key(item);
    if (k === null) continue;
    const group = groups.get(k);
    if (group) group.push(item);
    else groups.set(k, [item]);
  }
  return groups;
}

/** Reads `teams` as a venue: rooms, rows, and what the plan gets wrong. */
export function readSeating(teams: readonly SeatedTeam[]): Seating {
  const byRoom = new Map<
    string,
    { room: string | null; teams: SeatedTeam[] }
  >();
  for (const team of teams) {
    const room = team.room?.trim() || null;
    // Rooms are kept as written: two spellings are two rooms to everything
    // that reads them, which is what the lookalike warning is for.
    const key = room ?? '\0';
    const entry = byRoom.get(key);
    if (entry) entry.teams.push(team);
    else byRoom.set(key, { room, teams: [team] });
  }
  const rooms = [...byRoom.values()]
    .sort((a, b) =>
      a.room === null
        ? 1
        : b.room === null
          ? -1
          : naturalCompare(a.room, b.room),
    )
    .map(({ room, teams: inRoom }) => roomChart(room, inRoom));

  const conflicts: SeatConflict[] = [];
  const seatGroups = grouped(teams, (team) =>
    team.seat?.trim() ? `${placeKey(team.room)}\0${placeKey(team.seat)}` : null,
  );
  for (const group of seatGroups.values()) {
    if (group.length < 2) continue;
    conflicts.push({
      room: group[0]!.room?.trim() || null,
      seat: group[0]!.seat!.trim(),
      teams: group,
    });
  }
  conflicts.sort(
    (a, b) =>
      naturalCompare(a.room ?? '', b.room ?? '') ||
      naturalCompare(a.seat, b.seat),
  );

  const machineConflicts: MachineConflict[] = [];
  const machineGroups = grouped(teams, (team) =>
    team.machine?.trim() ? placeKey(team.machine) : null,
  );
  for (const group of machineGroups.values()) {
    if (group.length < 2) continue;
    machineConflicts.push({ machine: group[0]!.machine!.trim(), teams: group });
  }
  machineConflicts.sort((a, b) => naturalCompare(a.machine, b.machine));

  const lookalikeRooms: string[][] = [];
  const spellings = grouped(
    rooms.filter((r) => r.room !== null),
    (r) => lookalikeKey(r.room!),
  );
  for (const group of spellings.values()) {
    if (group.length < 2) continue;
    lookalikeRooms.push(
      [...group].sort((a, b) => b.teams - a.teams).map((r) => r.room!),
    );
  }

  return {
    total: teams.length,
    seated: rooms.reduce((sum, room) => sum + room.seated, 0),
    rooms,
    conflicts,
    machineConflicts,
    lookalikeRooms,
  };
}

/** How many teams sit on a seat another team has, or name a machine another
    names. */
export function seatingProblemCount(seating: Seating): number {
  return (
    seating.conflicts.length +
    seating.machineConflicts.length +
    seating.lookalikeRooms.length
  );
}

/** A team as a seat's one line of text: its short name, or its name. */
export function teamLabel(team: SeatedTeam): string {
  return team.short_name?.trim() || team.display_name || team.username;
}
