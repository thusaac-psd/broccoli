// How a typed search finds a team, one rule for every list that searches the
// board: the standings, the feed wall and the MC's tablet. Kept apart from
// React so it unit-tests.
import type { BoardRow } from './types.ts';

/** Where a team sits; a field the contest has not set is left out. */
export interface Seat {
  room?: string | null;
  seat?: string | null;
}

/** Each team's room and seat, by user id. */
export type Seats = ReadonlyMap<number, Seat>;

/** Where a team sits, as the director reads it off a desk: "A-12". */
export function seatLabel(where: Seat | undefined): string | null {
  if (!where?.seat) return null;
  return where.room ? `${where.room} ${where.seat}` : where.seat;
}

const fold = (text: string) => text.normalize('NFKC').toLowerCase();

/**
 * How well `row` answers `query`, by its name, username, short name, school,
 * members, or its seat with or without the room: 2 where one of them starts
 * with it, 1 where one holds it, 0 for no match. A blank query matches
 * every team.
 */
export function teamMatch(
  row: BoardRow,
  query: string,
  seat?: Seat,
): 0 | 1 | 2 {
  const q = fold(query.trim());
  let best: 0 | 1 = 0;
  for (const text of [
    row.display_name,
    row.username,
    row.short_name,
    row.organization,
    ...(row.members ?? []),
    seatLabel(seat),
    seat?.seat,
  ]) {
    if (!text) continue;
    const at = fold(text).indexOf(q);
    if (at === 0) return 2;
    if (at > 0) best = 1;
  }
  return best;
}
