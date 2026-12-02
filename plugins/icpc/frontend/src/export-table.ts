import type { ScoreboardTable } from '@broccoli/web-sdk/contest';

import type { StandingsResponse } from './types';

/** The export table's column names, in the viewer's language. */
export interface ExportHeaders {
  rank: string;
  username: string;
  displayName: string;
  solved: string;
  penalty: string;
  attempts: (label: string) => string;
  time: (label: string) => string;
}

/**
 * The standings as the export table: rank, username and display name apart,
 * problems solved and penalty minutes as numbers, then each problem's
 * attempts and solve time in minutes (empty while unsolved). A rank the
 * board withholds is empty. An organizer's board that is live while
 * contestants read a frozen one exports live results, and its export is
 * labelled `liveLabel` so it is not handed to contestants by mistake.
 */
export function standingsTable(
  standings: StandingsResponse,
  headers: ExportHeaders,
  liveLabel: string,
): ScoreboardTable {
  const labels = standings.problem_labels;
  return {
    ...(standings.contestants_frozen_since_ms != null && { label: liveLabel }),
    columns: [
      headers.rank,
      headers.username,
      headers.displayName,
      headers.solved,
      headers.penalty,
      ...labels.flatMap((label) => [
        headers.attempts(label),
        headers.time(label),
      ]),
    ],
    rows: standings.rows.map((entry) => [
      entry.rank,
      entry.username,
      entry.display_name ?? null,
      entry.solved,
      entry.penalty,
      ...labels.flatMap((label) => {
        const cell = entry.problems[label];
        return [cell?.attempts ?? 0, cell?.solved ? (cell.time ?? null) : null];
      }),
    ]),
  };
}
