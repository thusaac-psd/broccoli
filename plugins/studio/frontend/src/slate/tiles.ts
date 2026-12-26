// A tile scoreboard: the public board as a grid of team tiles, a page at a
// time in rank order, each tile a team's rank, name, figure and a strip of
// one cell per problem. Pure, so the paging and the cells are tested apart
// from the page.

import { scoreText } from '../cells.ts';
import type { BoardCell, BoardFeed } from '../feed/types.ts';
import { hasResult, isScored } from '../standing.ts';

/** A tile and the room around it, in slate pixels. */
export const TILE = { min: 480, h: 80, gap: 12, colGap: 16 } as const;
/** The block's own rows: the clock at the top, the problem letters over
    each column, and the page line under the tiles. */
export const BAND = { head: 144, letters: 36, foot: 40 } as const;
/** A cell narrower than this has no room for its problem's letter above
    it, so the letters row is left out. */
export const LETTER_MIN = 20;

/** How many tiles fit across and down a block `w` × `h`. */
export function tileGrid(w: number, h: number): { cols: number; rows: number } {
  const cols = Math.max(
    1,
    Math.floor((w + TILE.colGap) / (TILE.min + TILE.colGap)),
  );
  const room = h - BAND.head - BAND.letters - BAND.foot - TILE.gap;
  const rows = Math.max(1, Math.floor((room + TILE.gap) / (TILE.h + TILE.gap)));
  return { cols, rows };
}

/**
 * The page on screen at `nowMs`, from 0, when `teams` teams fill pages of
 * `perPage`. Each page shows `seconds`, the first `topHold` times as long.
 * It follows server time, so every screen turns together.
 */
export function pageAt(
  nowMs: number,
  teams: number,
  perPage: number,
  seconds: number,
  topHold: number,
): { page: number; pages: number } {
  const pages = Math.max(1, Math.ceil(teams / Math.max(1, perPage)));
  if (pages === 1) return { page: 0, pages };
  const turn = seconds * 1000;
  const cycle = (pages - 1 + topHold) * turn;
  const at = ((nowMs % cycle) + cycle) % cycle;
  const first = topHold * turn;
  return {
    page: at < first ? 0 : 1 + Math.floor((at - first) / turn),
    pages,
  };
}

/** What a cell shows. */
export type CellLook =
  | 'solved'
  | 'first'
  | 'partial'
  | 'rejected'
  | 'pending'
  | 'untried';

export function cellLook(cell: BoardCell | undefined): CellLook {
  if (!cell) return 'untried';
  switch (cell.status) {
    case 'solved':
      return cell.first_solve ? 'first' : 'solved';
    case 'partial':
      return 'partial';
    case 'rejected':
      return 'rejected';
    case 'pending':
      return 'pending';
    case 'untried':
      return 'untried';
    default:
      return cell.status satisfies never;
  }
}

/** The order the legend names cells in. */
const LEGEND: readonly CellLook[] = [
  'solved',
  'first',
  'partial',
  'rejected',
  'pending',
];

/** The cells the legend names: only those the board shows somewhere. */
export function legendOf(board: BoardFeed): CellLook[] {
  const seen = new Set<CellLook>();
  for (const row of board.rows) {
    for (const cell of row.cells) seen.add(cellLook(cell));
  }
  return LEGEND.filter((look) => seen.has(look));
}

/** A tile's figure: the score in a scored contest, else solved with the
    penalty beside it. */
export function tileFigure(
  board: BoardFeed,
  row: BoardFeed['rows'][number],
): { main: string; side: string | null } | null {
  if (!hasResult(row)) return null;
  if (isScored(board)) {
    return { main: scoreText(row.score ?? 0), side: null };
  }
  return {
    main: String(row.solved ?? 0),
    side:
      row.penalty_minutes !== undefined ? String(row.penalty_minutes) : null,
  };
}
