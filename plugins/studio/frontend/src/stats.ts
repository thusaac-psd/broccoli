import type { BoardFeed, BoardRow } from './feed/types.ts';

/** One problem's line of the stats scene, counted from the public board. */
export interface ProblemStats {
  id: number;
  label: string;
  /** Teams on the board: what the shares are of. */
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
 * pending, never as solved or rejected. A disqualified team counts like the
 * rest, since the board still shows its cells.
 */
export function problemStats(board: BoardFeed): ProblemStats[] {
  return board.problems.map((problem, column) => {
    const line: ProblemStats = {
      id: problem.id,
      label: problem.label,
      teams: board.rows.length,
      solved: 0,
      partial: 0,
      pending: 0,
      rejected: 0,
      tried: 0,
      first: null,
    };
    for (const row of board.rows) {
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
