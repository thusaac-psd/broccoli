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
 * The export button's label for `standings`: an organizer's board that is
 * live while contestants read a frozen one exports live results, so its
 * export says `liveLabel` and is not handed to contestants by mistake.
 * Any other board keeps the default label.
 */
export function exportLabel(
  standings: Pick<StandingsResponse, 'contestants_frozen_since_ms'>,
  liveLabel: string,
): string | undefined {
  return standings.contestants_frozen_since_ms != null ? liveLabel : undefined;
}

/**
 * The standings as the export table: rank, username and display name apart,
 * problems solved and penalty minutes as numbers, then each problem's
 * attempts and solve time in minutes (empty while unsolved). A rank the
 * board withholds is empty.
 */
export function standingsTable(
  standings: Pick<StandingsResponse, 'problem_labels' | 'rows'>,
  headers: ExportHeaders,
): ScoreboardTable {
  const labels = standings.problem_labels;
  return {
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
