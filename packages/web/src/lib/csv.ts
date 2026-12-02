import type {
  ScoreboardCell,
  ScoreboardTable,
} from '@broccoli/web-sdk/contest';

/**
 * A text cell a spreadsheet would read as a formula: one that starts with
 * `=`, `+`, `-` or `@` (or a tab or carriage return before one). A display
 * name is the contestant's own text, so it must never run in the
 * organizer's spreadsheet.
 */
const FORMULA_START = /^[=+\-@\t\r]/;

function field(cell: ScoreboardCell, verbatim: boolean): string {
  if (cell === null) return '';
  if (typeof cell === 'number') return String(cell);
  const text = !verbatim && FORMULA_START.test(cell) ? `'${cell}` : cell;
  return /[",\r\n]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text;
}

export interface CsvOptions {
  /**
   * Columns whose text is written exactly as it is, never marked as text
   * against running as a formula: text a reader copies character for
   * character, such as a password, which a mark would change.
   */
  verbatim?: readonly string[];
}

/**
 * `table` as an RFC 4180 CSV document: a header line of its columns, then
 * one line per row, CRLF line ends, a field quoted when it holds a comma, a
 * quote or a line break. It starts with a byte-order mark, so a spreadsheet
 * reads it as UTF-8 and a name in any script survives.
 */
export function tableCsv(
  table: ScoreboardTable,
  { verbatim = [] }: CsvOptions = {},
): string {
  const exact = table.columns.map((column) => verbatim.includes(column));
  const lines = [
    table.columns.map((column) => field(column, false)).join(','),
    ...table.rows.map((cells) =>
      cells.map((cell, index) => field(cell, exact[index] ?? false)).join(','),
    ),
  ];
  return `\uFEFF${lines.map((line) => `${line}\r\n`).join('')}`;
}

/** Saves `table` as the CSV file `filename`. */
export function downloadCsv(
  table: ScoreboardTable,
  filename: string,
  options?: CsvOptions,
): void {
  const url = URL.createObjectURL(
    new Blob([tableCsv(table, options)], { type: 'text/csv;charset=utf-8' }),
  );
  const link = document.createElement('a');
  link.href = url;
  link.download = filename;
  document.body.appendChild(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 0);
}
