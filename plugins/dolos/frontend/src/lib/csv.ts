import { type CsvCell, csvHeaderLine, csvLine } from '@broccoli/web-sdk/utils';

import type { FlaggedHabits, Pair, ReferenceMatch } from '../types.ts';
import { submissionPath } from './links.ts';

export type ExportKind = 'pairs' | 'matches';

interface Audit {
  run_id: number;
  reviewer: string | null;
  reviewed_at_utc: string | null;
}

type PairRow = Pair &
  Audit & {
    /** The similarity the pair's problem is flagged from, 0..1. */
    flag_at?: number | null;
    left_language: string | null;
    right_language: string | null;
  };
type MatchRow = ReferenceMatch &
  Audit & {
    language: string | null;
    pass_id: number;
  };
export type ExportRow = PairRow | MatchRow;

interface Context {
  contestId: number;
  threshold: number;
  origin: string;
}

type Columns<T> = Record<string, (row: T, context: Context) => CsvCell>;

// Derive the header and the values from the same ordered column definitions.
function report<T>(columns: Columns<T>) {
  const fields = Object.values(columns);
  return {
    header: csvHeaderLine(Object.keys(columns)),
    row: (row: T, context: Context) =>
      csvLine(fields.map((field) => field(row, context))),
  };
}

function submission(context: Context, id: number) {
  return new URL(submissionPath(context.contestId, id), context.origin).href;
}

const pct = (fraction: number) => (fraction * 100).toFixed(2);
/** A row's flag threshold in percent: its problem's own, else the export's. */
const threshold = (r: ExportRow, c: Context) =>
  'flag_at' in r && r.flag_at != null ? r.flag_at * 100 : c.threshold;
const flagged = (r: ExportRow, c: Context) =>
  r.similarity >= threshold(r, c) / 100;

const problem = {
  problem_label: (r) => r.label,
  problem_title: (r) => r.title,
} satisfies Columns<ExportRow>;

const result = {
  similarity_pct: (r) => pct(r.similarity),
  flagged,
  review_status: (r) => r.review,
  needs_review: (r, c) =>
    flagged(r, c) && (r.review === 'unreviewed' || r.versions_changed),
} satisfies Columns<ExportRow>;

const audit = {
  longest_match_fingerprints: (r) => r.longest,
  overlap_fingerprints: (r) => r.overlap,
  reviewer: (r) => r.reviewer,
  reviewed_at_utc: (r) => r.reviewed_at_utc,
  review_note: (r) => r.note,
  flag_threshold_pct: (r, c) => threshold(r, c).toFixed(2),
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
  matched_versions: (r) => r.versions,
  versions_changed: (r) => r.versions_changed,
  reviewed_submission_id: (r) => r.reviewed_submission_id,
  reviewed_reference_id: (r) => r.reviewed_reference_id,
  reviewed_reference_revision: (r) => r.reviewed_revision,
  pass_id: (r) => r.pass_id,
  ...audit,
  submission_url: (r, c) => submission(c, r.submission_id),
});

const habitsOf = (r: FlaggedHabits, shown: boolean) =>
  r.reasons
    .filter((reason) => reason.shown === shown)
    .map((reason) => reason.habit)
    .join(' ');

const flags = report<FlaggedHabits>({
  problem_label: (r) => r.label,
  problem_title: (r) => r.title,
  username: (r) => r.username,
  display_name: (r) => r.display_name,
  submission_id: (r) => r.submission_id,
  review_status: (r) => r.review,
  needs_review: (r) => r.review === 'unreviewed' || r.review_changed,
  review_note: (r) => r.review_note,
  problems_flagged: (r) => r.problems,
  flagged_versions: (r) => r.versions,
  statement_marker: (r) => r.marker,
  assistant_comment: (r) => r.note,
  comments_stripped_from_submission_id: (r) => r.stripped_from,
  habit_score: (r) => r.score?.toFixed(2) ?? null,
  habits_shown: (r) => habitsOf(r, true),
  habits_absent: (r) => habitsOf(r, false),
  structure_score: (r) => r.structure?.score.toFixed(2) ?? null,
  structure_reference_label: (r) => r.structure?.reference_label ?? null,
  structure_shared_pct: (r) => (r.structure ? pct(r.structure.alike) : null),
  structure_submission_id: (r) => r.structure?.submission_id ?? null,
  reference_match_pct: (r) =>
    r.reference_similarity == null ? null : pct(r.reference_similarity),
  contest_id: (_, c) => c.contestId,
  problem_id: (r) => r.problem_id,
  user_id: (r) => r.user_id,
  submission_url: (r, c) => submission(c, r.submission_id),
});

/** The AI signals list as CSV: its header, and one listed row. */
export const habitsCsvHeader = flags.header;
export const habitsCsvRow = flags.row;

export const csvHeader = (kind: ExportKind) =>
  ({ pairs, matches })[kind].header;

export function csvRow(row: ExportRow, context: Context) {
  return 'left_submission' in row
    ? pairs.row(row, context)
    : matches.row(row, context);
}
