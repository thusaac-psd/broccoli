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

function field(cell: ScoreboardCell): string {
  if (cell === null) return '';
  if (typeof cell === 'number') return String(cell);
  const text = FORMULA_START.test(cell) ? `'${cell}` : cell;
  return /[",\r\n]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text;
}

/**
 * `table` as an RFC 4180 CSV document: a header line of its columns, then
 * one line per row, CRLF line ends, a field quoted when it holds a comma, a
 * quote or a line break. It starts with a byte-order mark, so a spreadsheet
 * reads it as UTF-8 and a name in any script survives.
 */
export function tableCsv(table: ScoreboardTable): string {
  const lines = [table.columns, ...table.rows].map((cells) =>
    cells.map(field).join(','),
  );
  return `\uFEFF${lines.map((line) => `${line}\r\n`).join('')}`;
}

/** Saves `table` as the CSV file `filename`. */
export function downloadCsv(table: ScoreboardTable, filename: string): void {
  const url = URL.createObjectURL(
    new Blob([tableCsv(table)], { type: 'text/csv;charset=utf-8' }),
  );
  const link = document.createElement('a');
  link.href = url;
  link.download = filename;
  document.body.appendChild(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 0);
}
