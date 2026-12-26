// Which cells of the board light: those solved since the board before.

import type { BoardFeed, CellStatus } from './feed/types.ts';

/** A cell's id on the board: its team and its problem. */
export const cellId = (team: number, problem: number | undefined): string =>
  `${team}:${problem}`;

/** The team whose cell `id` is. */
export const teamOfCell = (id: string): number => parseInt(id, 10);

/** Every cell's status on one board, by `cellId`. */
export type CellStates = ReadonlyMap<string, CellStatus>;

export function cellStates(board: BoardFeed): CellStates {
  return new Map(
    board.rows.flatMap((row) =>
      row.cells.map((cell, j): [string, CellStatus] => [
        cellId(row.user_id, board.problems[j]?.id),
        cell.status,
      ]),
    ),
  );
}

/** The cells solved on `board` that `before` showed unsolved. A cell the
    board before did not list (a team added since) is not news. */
export function newlySolved(before: CellStates, board: BoardFeed): string[] {
  return board.rows.flatMap((row) =>
    row.cells.flatMap((cell, j) => {
      const id = cellId(row.user_id, board.problems[j]?.id);
      const was = before.get(id);
      return cell.status === 'solved' && was !== undefined && was !== 'solved'
        ? [id]
        : [];
    }),
  );
}
