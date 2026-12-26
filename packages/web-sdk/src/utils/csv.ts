import { saveBlob } from './save-blob.ts';

/**
 * One CSV field: text, a number, a boolean (written `true` or `false`), or
 * empty.
 */
export type CsvCell = string | number | boolean | null;

/**
 * A table as data: its column names and one row of cells per entry, in
 * column order. A scoreboard's export table is one.
 */
export interface CsvTable {
  readonly columns: readonly string[];
  readonly rows: readonly (readonly CsvCell[])[];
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
 * A text cell a spreadsheet would read as a formula: one that starts with
 * `=`, `+`, `-` or `@`, after any whitespace a spreadsheet trims first, or
 * with a tab, a carriage return or a line feed. Any `'` before it counts
 * with it, so a cell that already reads like a guarded one is guarded too and
 * `unguardFormula` gives back exactly what was written.
 */
const FORMULA_START = /^'*(?:[\t\r\n]|\s*[=+\-@])/u;

/**
 * `text` as a spreadsheet may hold it: text it would run as a formula gets a
 * leading `'`, so it is shown as text instead. Quoting the field does not
 * stop a spreadsheet from evaluating it, and a cell's text is often someone
 * else's (a contestant's display name, a review note), so it must never run
 * in the organizer's spreadsheet.
 */
export function guardFormula(text: string): string {
  return FORMULA_START.test(text) ? `'${text}` : text;
}

/**
 * The text a cell of a sheet this app saved holds: without the `'`
 * `guardFormula` put before it, and unchanged when it has none.
 */
export function unguardFormula(text: string): string {
  return text.startsWith("'") && FORMULA_START.test(text)
    ? text.slice(1)
    : text;
}

function field(cell: CsvCell, verbatim: boolean): string {
  if (cell === null) return '';
  if (typeof cell !== 'string') return String(cell);
  const text = verbatim ? cell : guardFormula(cell);
  return /[",\r\n]/u.test(text) ? `"${text.replaceAll('"', '""')}"` : text;
}

function line(cells: readonly CsvCell[], verbatim: readonly boolean[]): string {
  const fields = cells.map((cell, index) =>
    field(cell, verbatim[index] ?? false),
  );
  return `${fields.join(',')}\r\n`;
}

/**
 * `cells` as one RFC 4180 CSV line, CRLF-terminated: a field quoted when it
 * holds a comma, a quote or a line break, and a text cell that would run as
 * a formula marked as text (see `tableCsv`).
 */
export function csvLine(cells: readonly CsvCell[]): string {
  return line(cells, []);
}

/**
 * The first line of a CSV document: a byte-order mark, so a spreadsheet
 * reads the file as UTF-8 and a name in any script survives, then `columns`
 * as a line. A caller that writes a document a line at a time starts it with
 * this and follows it with `csvLine`s.
 */
export function csvHeaderLine(columns: readonly string[]): string {
  return `\uFEFF${csvLine(columns)}`;
}

/**
 * `table` as an RFC 4180 CSV document: a header line of its columns, then
 * one line per row, CRLF line ends, a field quoted when it holds a comma, a
 * quote or a line break. It starts with a byte-order mark, so a spreadsheet
 * reads it as UTF-8 and a name in any script survives. A text cell a
 * spreadsheet would run as a formula is marked as text with a leading `'`,
 * except in a `verbatim` column.
 */
export function tableCsv(
  table: CsvTable,
  { verbatim = [] }: CsvOptions = {},
): string {
  const exact = table.columns.map((column) => verbatim.includes(column));
  return (
    csvHeaderLine(table.columns) +
    table.rows.map((cells) => line(cells, exact)).join('')
  );
}

/**
 * Saves the CSV document `parts` (its header line, then its lines, as text
 * or blobs) as the file `filename`. The link is in the document when it is
 * clicked and its object URL outlives the click, since a browser may ignore
 * a detached link or cancel a download whose URL is revoked before it
 * starts.
 */
export function saveCsv(parts: BlobPart[], filename: string): void {
  saveBlob(new Blob(parts, { type: 'text/csv;charset=utf-8' }), filename);
}

/** Saves `table` as the CSV file `filename`. */
export function downloadCsv(
  table: CsvTable,
  filename: string,
  options?: CsvOptions,
): void {
  saveCsv([tableCsv(table, options)], filename);
}
