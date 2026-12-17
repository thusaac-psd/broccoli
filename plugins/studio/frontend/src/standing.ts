import type { BoardFeed, BoardRow } from './feed/types.ts';

/** A board that ranks by points (IOI style) rather than by problems. */
export function isScored(board: BoardFeed): boolean {
  return board.rows.some((row) => row.score !== undefined);
}

/**
 * How far `row` trails `ahead`, in the board's own terms: points where the
 * contest scores, else problems, else penalty minutes when the problems are
 * level.
 */
export type Gap =
  | { by: 'points'; count: number }
  | { by: 'problems'; count: number }
  | { by: 'minutes'; count: number };

export function gapTo(row: BoardRow, ahead: BoardRow, scored: boolean): Gap {
  if (scored) {
    return {
      by: 'points',
      count: Math.abs((ahead.score ?? 0) - (row.score ?? 0)),
    };
  }
  const problems = (ahead.solved ?? 0) - (row.solved ?? 0);
  if (problems !== 0) return { by: 'problems', count: Math.abs(problems) };
  return {
    by: 'minutes',
    count: Math.abs((row.penalty_minutes ?? 0) - (ahead.penalty_minutes ?? 0)),
  };
}

/**
 * The podium place `row` holds, 1 to 3, or undefined. A team with nothing
 * solved and no points holds none, so a board where every team is level at
 * zero, as before the start, marks nobody.
 */
export function podium(row: BoardRow): 1 | 2 | 3 | undefined {
  const rank = row.rank;
  if (rank === undefined || rank < 1 || rank > 3) return undefined;
  if ((row.solved ?? 0) <= 0 && (row.score ?? 0) <= 0) return undefined;
  return rank as 1 | 2 | 3;
}
