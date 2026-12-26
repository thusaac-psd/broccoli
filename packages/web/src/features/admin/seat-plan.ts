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
  /** Whether the account is deleted, so the team sits nowhere. */
  is_deleted?: boolean;
}

const collator = new Intl.Collator('und', {
  numeric: true,
  sensitivity: 'base',
});

/** Orders text the way seats are read: "A2" before "A10", case aside. */
export function naturalCompare(a: string, b: string): number {
  return collator.compare(a, b);
}

/**
 * The key the spellings of one room or one seat share: "A1", "a01", "A-1"
 * and "Ａ１" are one desk, and so are "Hall A" and "hall-a". A separator
 * counts only between two digits, so "1-11" is not "11-1". A copy of
 * `desk_key` in the server's `models/contest.rs`, since the browser reads a
 * sheet before it is sent; pinned by `two spellings of one desk share a key`.
 * A machine is not a desk: "lab-1" and "lab-01" are two hosts.
 */
export function deskKey(text: string | null | undefined): string {
  return (text ?? '')
    .normalize('NFKC')
    .toLowerCase()
    .replace(/(?<=[0-9])[\s\-_./]+(?=[0-9])/gu, '|')
    .replace(/[\s\-_./]+/gu, '')
    .replaceAll('|', '-')
    .replace(/[0-9]+/g, (digits) => digits.replace(/^0+(?=[0-9])/, ''));
}

/** The key two spellings of one machine's hostname share. */
function machineKey(hostname: string): string {
  return hostname.trim().toLowerCase();
}

/**
 * Whether a search for `query` finds `team`: by what it is called, its
 * machine, or its seat, whichever way either is written. An empty search
 * finds none.
 */
export function teamMatches(team: SeatedTeam, query: string): boolean {
  const text = query.trim().toLowerCase();
  if (text === '') return false;
  return (
    [
      team.username,
      team.display_name,
      team.short_name,
      team.organization,
      team.seat,
      team.machine,
    ].some((field) => field?.toLowerCase().includes(text)) ||
    (!!team.seat && deskKey(team.seat) === deskKey(text))
  );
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

/**
 * A row's cells as the places along it: seats that share a number ("A12L"
 * and "A12R") share one place, so the seats after them keep their column.
 */
export function seatSlots(cells: readonly ChartCell[]): ChartCell[][] {
  const slots: ChartCell[][] = [];
  for (const cell of cells) {
    const last = slots.at(-1);
    if (last && cell.number !== null && last[0]!.number === cell.number) {
      last.push(cell);
    } else slots.push([cell]);
  }
  return slots;
}

/**
 * The columns of a room as blocks of at most `max`, of about the same width
 * each, for a page too narrow for the whole row.
 */
export function columnBlocks(
  { first, last }: { first: number; last: number },
  max: number,
): { first: number; last: number }[] {
  const size = Math.ceil(
    (last - first + 1) / Math.ceil((last - first + 1) / max),
  );
  const blocks = [];
  for (let at = first; at <= last; at += size) {
    blocks.push({ first: at, last: Math.min(at + size - 1, last) });
  }
  return blocks;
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
    const rowKey = deskKey(position.row);
    let row = rows.get(rowKey);
    if (!row) {
      row = { label: position.row, seats: new Map() };
      rows.set(rowKey, row);
    }
    const cell = row.seats.get(deskKey(seat));
    if (cell) cell.teams.push(team);
    else {
      row.seats.set(deskKey(seat), {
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

/**
 * Reads `everyone` as a venue: rooms, rows, and what the plan gets wrong. A
 * deleted account's team takes no seat.
 */
export function readSeating(everyone: readonly SeatedTeam[]): Seating {
  const teams = everyone.filter((team) => !team.is_deleted);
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
    team.seat?.trim() ? `${deskKey(team.room)}\0${deskKey(team.seat)}` : null,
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
    team.machine?.trim() ? machineKey(team.machine) : null,
  );
  for (const group of machineGroups.values()) {
    if (group.length < 2) continue;
    machineConflicts.push({ machine: group[0]!.machine!.trim(), teams: group });
  }
  machineConflicts.sort((a, b) => naturalCompare(a.machine, b.machine));

  const lookalikeRooms: string[][] = [];
  const spellings = grouped(
    rooms.filter((r) => r.room !== null),
    (r) => deskKey(r.room),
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

/**
 * `after` with only what it gets wrong that `before` did not: a clash that
 * holds a team it did not hold before, and a room spelled a new way.
 */
export function newSeatingIssues(before: Seating, after: Seating): Seating {
  const usernames = (teams: readonly SeatedTeam[]) =>
    teams.map((team) => team.username);
  const fresh = (now: readonly string[], had: readonly string[][]) =>
    !had.some((group) => now.every((name) => group.includes(name)));
  const seats = before.conflicts.map((c) => usernames(c.teams));
  const machines = before.machineConflicts.map((c) => usernames(c.teams));
  return {
    ...after,
    conflicts: after.conflicts.filter((c) => fresh(usernames(c.teams), seats)),
    machineConflicts: after.machineConflicts.filter((c) =>
      fresh(usernames(c.teams), machines),
    ),
    lookalikeRooms: after.lookalikeRooms.filter((rooms) =>
      fresh(rooms, before.lookalikeRooms),
    ),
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
