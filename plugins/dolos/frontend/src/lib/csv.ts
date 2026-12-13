import type { Pair, ReferenceMatch } from '../types.ts';
import { submissionPath } from './links.ts';

export type ExportKind = 'pairs' | 'matches';

interface Audit {
  run_id: number;
  reviewer: string | null;
  reviewed_at_utc: string | null;
}

type PairRow = Pair &
  Audit & {
    left_language: string | null;
    right_language: string | null;
  };
type MatchRow = ReferenceMatch &
  Audit & {
    language: string | null;
    reference_revision: number;
  };
export type ExportRow = PairRow | MatchRow;

interface Context {
  contestId: number;
  threshold: number;
  origin: string;
}

type Cell = string | number | boolean | null;

function escapeCell(value: Cell): string {
  if (value === null) return '';
  if (typeof value !== 'string') return String(value);
  // Quoting alone still lets spreadsheets evaluate contestant names and notes.
  const text = /^(?:[\t\r\n]|\s*[=+@-])/u.test(value) ? "'" + value : value;
  return /[",\r\n]/u.test(text) ? '"' + text.replace(/"/g, '""') + '"' : text;
}

export function csvLine(values: Cell[]): string {
  return values.map(escapeCell).join(',') + '\r\n';
}

type Columns<T> = Record<string, (row: T, context: Context) => Cell>;

// Derive the header and the values from the same ordered column definitions.
function report<T>(columns: Columns<T>) {
  const fields = Object.values(columns);
  return {
    header: '\uFEFF' + csvLine(Object.keys(columns)),
    row: (row: T, context: Context) =>
      csvLine(fields.map((field) => field(row, context))),
  };
}

function submission(context: Context, id: number) {
  return new URL(submissionPath(context.contestId, id), context.origin).href;
}

const pct = (fraction: number) => (fraction * 100).toFixed(2);
const flagged = (r: ExportRow, c: Context) => r.similarity >= c.threshold / 100;

const problem = {
  problem_label: (r) => r.label,
  problem_title: (r) => r.title,
} satisfies Columns<ExportRow>;

const result = {
  similarity_pct: (r) => pct(r.similarity),
  flagged,
  review_status: (r) => r.review,
  needs_review: (r, c) =>
    flagged(r, c) &&
    (r.review === 'unreviewed' ||
      ('versions_changed' in r && r.versions_changed)),
} satisfies Columns<ExportRow>;

const audit = {
  longest_match_fingerprints: (r) => r.longest,
  overlap_fingerprints: (r) => r.overlap,
  reviewer: (r) => r.reviewer,
  reviewed_at_utc: (r) => r.reviewed_at_utc,
  review_note: (r) => r.note,
  flag_threshold_pct: (_, c) => c.threshold.toFixed(2),
  contest_id: (_, c) => c.contestId,
  problem_id: (r) => r.problem_id,
  run_id: (r) => r.run_id,
  result_id: (r) => r.id,
} satisfies Columns<ExportRow>;

const pairs = report<PairRow>({
  ...problem,
  username_a: (r) => r.left_username,
  username_b: (r) => r.right_username,
  ...result,
  display_name_a: (r) => r.left_display_name,
  display_name_b: (r) => r.right_display_name,
  submission_id_a: (r) => r.left_submission,
  submission_id_b: (r) => r.right_submission,
  language_a: (r) => r.left_language,
  language_b: (r) => r.right_language,
  versions_changed: (r) => r.versions_changed,
  reviewed_submission_id_a: (r) => r.reviewed_left,
  reviewed_submission_id_b: (r) => r.reviewed_right,
  ...audit,
  submission_url_a: (r, c) => submission(c, r.left_submission),
  submission_url_b: (r, c) => submission(c, r.right_submission),
});

const matches = report<MatchRow>({
  ...problem,
  username: (r) => r.username,
  display_name: (r) => r.display_name,
  submission_id: (r) => r.submission_id,
  reference_label: (r) => r.reference_label,
  ...result,
  submission_coverage_pct: (r) => pct(r.submission_share),
  reference_coverage_pct: (r) => pct(r.reference_share),
  language: (r) => r.language,
  reference_language: (r) => r.reference_language,
  reference_id: (r) => r.reference_id,
  reference_revision: (r) => r.reference_revision,
  ...audit,
  submission_url: (r, c) => submission(c, r.submission_id),
});

export const csvHeader = (kind: ExportKind) =>
  ({ pairs, matches })[kind].header;

export function csvRow(row: ExportRow, context: Context) {
  return 'left_submission' in row
    ? pairs.row(row, context)
    : matches.row(row, context);
}
