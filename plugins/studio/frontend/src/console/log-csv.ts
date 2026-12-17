// The show log as a CSV file: every move on the show and every opening of
// a team's recordings, oldest first, in one table a spreadsheet opens.
// Kept apart from React so it unit-tests.

import type { AutoNote, Shot } from '../feed/types.ts';

/** The byte-order mark that tells a spreadsheet the file is UTF-8. */
const BOM = String.fromCharCode(0xfeff);

/** One move, as the log export answers it. */
export interface ExportedMove {
  action: string;
  shot?: Shot | null;
  held: boolean;
  /** UTC, to the millisecond. */
  at: string;
  by: string;
  note?: AutoNote | null;
}

/** One opening of a team's recordings, as the log export answers it. */
export interface ExportedPlayback {
  user_id: number;
  username?: string | null;
  display_name?: string | null;
  viewer: string;
  /** UTC, to the millisecond. */
  at: string;
}

/** The log export's answer. */
export interface LogExport {
  moves: ExportedMove[];
  playbacks: ExportedPlayback[];
  /** A list stopped at the server's cap. */
  truncated: boolean;
}

/** The words the file is written in, from the reader's language. */
export interface CsvWords {
  /** The header row. */
  header: [
    time: string,
    kind: string,
    action: string,
    what: string,
    team: string,
    by: string,
  ];
  /** The kind of a move on the show. */
  move: string;
  /** The kind and the action of an opening of a team's recordings. */
  playback: string;
  opened: string;
  /** A move's action, by its key. */
  action: (action: string) => string;
  /** What a move put up: its note, else its scene. */
  what: (move: ExportedMove) => string;
}

/**
 * One cell: quoted where it holds a comma, a quote or a line break, and
 * kept from reading as a formula in a spreadsheet, since names come from
 * contestants and staff.
 */
export function csvCell(value: string): string {
  const safe = /^[=+\-@\t\r]/.test(value) ? `'${value}` : value;
  return /[",\r\n]/.test(safe) ? `"${safe.replace(/"/g, '""')}"` : safe;
}

/**
 * The file: a byte-order mark, so a spreadsheet reads it as UTF-8, then the
 * header and one row per move or playback, oldest first, lines ended with
 * CRLF.
 */
export function logCsv(data: LogExport, words: CsvWords): string {
  const rows: { at: string; order: number; cells: string[] }[] = [
    ...data.moves.map((move, order) => ({
      at: move.at,
      order,
      cells: [
        move.at,
        words.move,
        words.action(move.action),
        words.what(move),
        '',
        move.by,
      ],
    })),
    ...data.playbacks.map((playback, order) => ({
      at: playback.at,
      order: data.moves.length + order,
      cells: [
        playback.at,
        words.playback,
        words.opened,
        '',
        playback.display_name || playback.username || String(playback.user_id),
        playback.viewer,
      ],
    })),
  ];
  // UTC text of one shape sorts as its time; a tie keeps moves first, each
  // list in its own order.
  rows.sort((a, b) => (a.at < b.at ? -1 : a.at > b.at ? 1 : a.order - b.order));
  const lines = [words.header, ...rows.map((row) => row.cells)].map((cells) =>
    cells.map(csvCell).join(','),
  );
  return `${BOM}${lines.join('\r\n')}\r\n`;
}
