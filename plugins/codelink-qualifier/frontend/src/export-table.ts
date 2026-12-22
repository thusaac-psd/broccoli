import type { ScoreboardTable } from '@broccoli/web-sdk/contest';

import type { CreditStatus, Standing, StandingsResponse } from './types';

/** The export table's column names and words, in the viewer's language. */
export interface ExportText {
  username: string;
  displayName: string;
  points: string;
  credited: string;
  solved: string;
  qualification: string;
  qualificationTime: string;
  problemStatus: (label: string) => string;
  problemTime: (label: string) => string;
  /** A row's qualification as the board names it, or null with none yet. */
  qualificationOf: (row: Standing) => string | null;
  creditStatus: (status: CreditStatus) => string;
}

/**
 * The standings as the export table, in the board's points order: username
 * and display name apart, points, credited and solved problems as numbers,
 * the qualification and its time in seconds, then each problem's credit
 * status and accepted time in seconds (empty with no accepted solution).
 */
export function standingsTable(
  standings: Pick<StandingsResponse, 'problems' | 'rows'>,
  text: ExportText,
): ScoreboardTable {
  const problems = standings.problems;
  return {
    columns: [
      text.username,
      text.displayName,
      text.points,
      text.credited,
      text.solved,
      text.qualification,
      text.qualificationTime,
      ...problems.flatMap(({ label }) => [
        text.problemStatus(label),
        text.problemTime(label),
      ]),
    ],
    rows: standings.rows.map((row) => [
      row.username,
      row.display_name ?? null,
      row.score,
      row.credited,
      row.accepted,
      text.qualificationOf(row),
      row.qualified_at_seconds,
      ...problems.flatMap(({ problem_id }) => {
        const cell = row.problems[problem_id];
        return cell
          ? [text.creditStatus(cell.status), cell.time_seconds]
          : [null, null];
      }),
    ]),
  };
}
