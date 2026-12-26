import type { ScoreboardTable } from '@broccoli/web-sdk/contest';

import type { ScoreboardResponse } from './types';

/** The export table's column names, in the viewer's language. */
export interface ExportHeaders {
  rank: string;
  /** The rank cell of a disqualified contestant ("DQ"). */
  disqualified: string;
  username: string;
  displayName: string;
  totalScore: string;
  totalTime: string;
  score: (label: string) => string;
}

/**
 * The scoreboard as the export table: rank, username and display name
 * apart, the total score and total time in seconds as numbers, then each
 * problem's score (0 with no score yet). What the viewer's feedback level
 * withholds (a total, the problem scores) and a rank the board withholds
 * are empty; a disqualified contestant's rank reads `disqualified`.
 */
export function scoreboardTable(
  scoreboard: Pick<ScoreboardResponse, 'problems' | 'rankings'>,
  headers: ExportHeaders,
): ScoreboardTable {
  const problems = scoreboard.problems;
  return {
    columns: [
      headers.rank,
      headers.username,
      headers.displayName,
      headers.totalScore,
      headers.totalTime,
      ...problems.map(({ label }) => headers.score(label)),
    ],
    rows: scoreboard.rankings.map((entry) => {
      const cells = entry.problems
        ? new Map(entry.problems.map((cell) => [cell.problem_id, cell.score]))
        : null;
      return [
        entry.disqualified ? headers.disqualified : entry.rank,
        entry.username,
        entry.display_name ?? null,
        entry.total_score ?? null,
        entry.total_time_seconds ?? null,
        ...problems.map(({ problem_id }) =>
          cells ? (cells.get(problem_id) ?? 0) : null,
        ),
      ];
    }),
  };
}
