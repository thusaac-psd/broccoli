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
