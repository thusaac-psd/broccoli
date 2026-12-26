import type { BoardFeed, BoardRow } from './feed/types.ts';
import { countedRows } from './standing.ts';

/** One problem's line of the stats scene, counted from the public board. */
export interface ProblemStats {
  id: number;
  label: string;
  /** The teams counted: what the shares are of. */
  teams: number;
  /** Teams that solved it (a full score, where the contest scores). */
  solved: number;
  /** Teams with a score below full. */
  partial: number;
  /** Teams whose tries the board holds back. */
  pending: number;
  /** Teams that tried and have none of the above. */
  rejected: number;
  /** Teams that tried at all. */
  tried: number;
  /** Who solved it first, and at which contest minute where the board says. */
  first: { row: BoardRow; minute?: number } | null;
}

/**
 * Solved and tried per problem, and who solved each first, from the public
 * board alone: while the board holds results back, a held try counts as
 * pending, never as solved or rejected. A disqualified team counts nowhere,
 * as on the contest's own scoreboard. A board that hides its problems'
 * results (`problem_results_hidden`) has nothing to count: its lines are all
 * zero and say nothing.
 */
export function problemStats(board: BoardFeed): ProblemStats[] {
  const rows = countedRows(board);
  return board.problems.map((problem, column) => {
    const line: ProblemStats = {
      id: problem.id,
      label: problem.label,
      teams: rows.length,
      solved: 0,
      partial: 0,
      pending: 0,
      rejected: 0,
      tried: 0,
      first: null,
    };
    for (const row of rows) {
      const cell = row.cells[column];
      if (!cell || cell.status === 'untried') continue;
      line.tried += 1;
      switch (cell.status) {
        case 'solved':
          line.solved += 1;
          if (cell.first_solve && !line.first) {
            line.first = { row, minute: cell.solved_minute };
          }
          break;
        case 'partial':
          line.partial += 1;
          break;
        case 'pending':
          line.pending += 1;
          break;
        case 'rejected':
          line.rejected += 1;
          break;
        default:
          cell.status satisfies never;
      }
    }
    return line;
  });
}

/**
 * What to say of a problem no team has solved on the board, a key under
 * `studio.screen.stats.`: nobody solved it only once the contest is over and
 * every result shows; while a try's result is still to come, that it is.
 */
export function unsolvedSays(
  line: ProblemStats,
  { heldBack, ended }: { heldBack: boolean; ended: boolean },
): 'unsolved' | 'awaiting' | 'neverSolved' {
  const waiting = line.pending > 0;
  if (ended) return heldBack || waiting ? 'awaiting' : 'neverSolved';
  return heldBack && waiting ? 'awaiting' : 'unsolved';
}
