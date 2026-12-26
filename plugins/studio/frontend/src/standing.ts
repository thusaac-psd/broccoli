import type { BoardFeed, BoardRow } from './feed/types.ts';

/**
 * A board that ranks by points (IOI style) rather than by problems: it says
 * the most a problem scores, or gives a team a total. A board that hides its
 * totals, or has no team yet, still says the first.
 */
export function isScored(board: BoardFeed): boolean {
  return (
    board.problems.some((problem) => problem.max_score !== undefined) ||
    board.rows.some((row) => row.score !== undefined)
  );
}

/**
 * The teams a figure counts, in board order: every row but the disqualified,
 * which the board shows and counts nowhere. A share is of these.
 */
export function countedRows(board: BoardFeed): BoardRow[] {
  return board.rows.filter((row) => !row.disqualified);
}

/**
 * The board says nothing of who solved what: its contest keeps the standings
 * from the public (`full` is off), or each problem's results. A count from it
 * would be a zero nobody earned, so nothing draws one.
 */
export function hidesResults(board: BoardFeed): boolean {
  return !board.full || board.problem_results_hidden === true;
}

/**
 * A scored board that gives no team's total: its contest hides them, so its
 * rows stand in no order of merit and none of them has "0".
 */
export function hidesTotals(board: BoardFeed): boolean {
  return (
    isScored(board) &&
    board.rows.length > 0 &&
    board.rows.every((row) => row.score === undefined)
  );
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
 * Whether `row` has a result yet: a problem solved or a point scored. Until
 * it has, its rank and figures say nothing (every team level at zero shares
 * the first place), so the broadcast shows its name alone.
 */
export function hasResult(row: BoardRow): boolean {
  return (row.solved ?? 0) > 0 || (row.score ?? 0) > 0;
}

/** The place to name for `row`: its rank once it has a result, else none. */
export function placeOf(row: BoardRow): number | undefined {
  return hasResult(row) ? row.rank : undefined;
}

/**
 * The number the board shows for `row`: its rank once it has a result, or,
 * before its place is final, where it stands as revealed so far. None for a
 * row with no result, a disqualified row, or a row that carries neither.
 */
export function standingOf(
  row: BoardRow,
): { place: number; final: boolean } | undefined {
  const rank = placeOf(row);
  if (rank !== undefined) return { place: rank, final: true };
  if (!hasResult(row) || row.disqualified || row.position === undefined) {
    return undefined;
  }
  return { place: row.position, final: false };
}

/**
 * The figures to show for `row`: its solved count and penalty minutes, or
 * its score, once it has a result; none before.
 */
export function figuresOf(row: BoardRow): {
  solved?: number;
  penalty?: number;
  score?: number;
} {
  if (!hasResult(row)) return {};
  return {
    solved: row.solved,
    penalty: row.penalty_minutes,
    score: row.score,
  };
}

/**
 * The podium place `row` holds, 1 to 3, or undefined: none without a
 * result, so a board where every team is level at zero marks nobody. A
 * place, not a medal: a contest gives as many of each as it likes, which
 * only its ceremony knows, so the three places wear one colour.
 */
export function podium(row: BoardRow): 1 | 2 | 3 | undefined {
  const rank = placeOf(row);
  if (rank === undefined || rank < 1 || rank > 3) return undefined;
  return rank as 1 | 2 | 3;
}
