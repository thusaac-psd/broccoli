// Written from the plugin's Rust types: change those, then run its tests with
// WRITE_PLUGIN_CONTRACT=1. The tests fail while the two differ.

/** What the plugin holds its callers to. */
export const LIMITS = {
  MAX_ADD: 500,
  MAX_NOTE_LEN: 2000,
} as const;

export type AddReferencesRequest =
  | {
      references: Array<NewReference>;
    }
  | {
      zip: string;
    };

export type Added = {
  added: number;
  /**
   * Already held.
   */
  skipped: number;
};

/**
 * A submitted version, in the order the contestant sent them.
 */
export type Attempt = {
  id: number;
  user_id: number;
  username: string;
  display_name: string | null;
  problem_id: number;
  label: string;
  title: string;
  language: string;
  verdict: import('@broccoli/web-sdk/submission').Verdict | null;
  status: import('@broccoli/web-sdk/submission').SubmissionStatus;
  score: number | null;
  created_at: string;
  attempt: number;
  previous_id: number | null;
  elapsed_ms: number;
  bytes: number;
  match_id: number | null;
  match_similarity: number | null;
  /**
   * What the AI signals list flags this version for.
   */
  ai_flags: Array<FlagKind>;
};

export type Cluster = {
  problem_id: number;
  label: string | null;
  title: string | null;
  members: Array<ClusterMember>;
  pair_ids: Array<number>;
  max_similarity: number;
  mean_similarity: number;
};

export type ClusterMember = {
  user_id: number;
  username: string;
  display_name: string | null;
  submission_id: number;
};

/**
 * The body of every answer but a page's.
 */
export type Data<T> = {
  data: T;
};

export type DeleteReferencesRequest = {
  ids?: Array<number>;
  problem_id?: number;
};

export type Deleted = {
  deleted: number;
};

export type Export = {
  kind: ExportKind;
  /**
   * Absent for the entire query, including when the query has no filters.
   */
  ids?: Array<number>;
};

export type ExportCreated = {
  id: string;
  pages: number;
  /**
   * Percent: the flag threshold of a row that has none of its own.
   */
  threshold: number;
};

export type ExportKind = 'pairs' | 'matches';

export type ExportRow = ExportedPair | ExportedMatch;

/**
 * A reference match as an export page holds it.
 */
export type ExportedMatch = {
  run_id: number;
  pass_id: number;
  language: string | null;
  reviewer: string | null;
  reviewed_at_utc: string | null;
  id: number;
  problem_id: number;
  label: string | null;
  title: string | null;
  grammar: string;
  submission_id: number;
  user_id: number;
  username: string;
  display_name: string | null;
  /**
   * Whether the contestant is disqualified from the contest now.
   */
  disqualified: boolean;
  reference_id: number;
  reference_label: string;
  reference_language: string;
  reference_revision: number;
  versions: number;
  best: boolean;
  reviewed_submission_id: number | null;
  reviewed_reference_id: number | null;
  reviewed_revision: number | null;
  versions_changed: boolean;
  /**
   * 0..=1.
   */
  similarity: number;
  submission_share: number;
  reference_share: number;
  longest: number;
  overlap: number;
  review: Review;
  note: string;
};

/**
 * A pair as an export page holds it.
 */
export type ExportedPair = {
  run_id: number;
  /**
   * The similarity the pair's problem is flagged from, 0..=1.
   */
  flag_at: number | null;
  left_language: string | null;
  right_language: string | null;
  reviewer: string | null;
  reviewed_at_utc: string | null;
  id: number;
  problem_id: number;
  label: string | null;
  title: string | null;
  grammar: string;
  left_submission: number;
  right_submission: number;
  left_user: number;
  right_user: number;
  left_username: string;
  left_display_name: string | null;
  right_username: string;
  right_display_name: string | null;
  /**
   * Whether each contestant is disqualified from the contest now.
   */
  left_disqualified: boolean;
  right_disqualified: boolean;
  /**
   * 0..=1.
   */
  similarity: number;
  longest: number;
  overlap: number;
  reviewed_left: number | null;
  reviewed_right: number | null;
  versions_changed: boolean;
  review: Review;
  note: string;
  /**
   * When each side was submitted, read only where a view places the pair
   * in time: the pair list and the timeline lookup.
   */
  left_at?: string;
  right_at?: string;
};

/**
 * A reason a submission is on the AI signals list.
 */
export type FlagKind =
  | 'marker'
  | 'comment'
  | 'stripped'
  | 'habits'
  | 'structure';

/**
 * A contestant's highest-scoring flagged submission on a problem.
 */
export type Flagged = {
  problem_id: number;
  label: string | null;
  title: string | null;
  user_id: number;
  username: string;
  display_name: string | null;
  /**
   * Whether the contestant is disqualified from the contest now.
   */
  disqualified: boolean;
  submission_id: number;
  /**
   * The submission's score under the contest's profile, when it has one.
   */
  score: number | null;
  /**
   * A comment in it that an assistant wrote to the person it answered.
   */
  note: string | null;
  /**
   * The contestant's earlier submission with the same code, whose
   * comments this one is stripped of.
   */
  stripped_from: number | null;
  /**
   * The statement marker it holds.
   */
  marker: string | null;
  /**
   * How far toward its problem's references the submission's structure
   * sits, when that is among the highest of the contest, with the
   * reference it is most like and the share of shapes they have in common.
   */
  structure: Structure | null;
  /**
   * The contestant's flagged versions on this problem.
   */
  versions: number;
  /**
   * The problems this contestant is flagged on.
   */
  problems: number;
  /**
   * The contestant's reference match on the problem, when there is one.
   */
  match_id: number | null;
  reference_similarity: number | null;
  /**
   * The decision on this contestant and problem, shared with their
   * reference match, and whether it was made on another version.
   */
  review: Review;
  review_note: string;
  review_changed: boolean;
  reasons: Array<Reason>;
};

/**
 * What one submission is listed for.
 */
export type Flags = {
  submission_id: number;
  problem_id: number;
  user_id: number;
  kinds: Array<FlagKind>;
};

/**
 * A matched run of code as a stored result holds it: an
 * [`engine::Fragment`], or its lines alone.
 */
export type Fragment = {
  /**
   * First and last line, one-based and inclusive.
   */
  left: [number, number];
  right: [number, number];
  /**
   * `[start row, start column, end row, end column]` of the exact code:
   * zero-based, columns in UTF-8 bytes, the end inclusive.
   */
  left_span?: [number, number, number, number];
  right_span?: [number, number, number, number];
  length: number;
};

/**
 * A [`Page`] of the AI signals list, with what it is judged from.
 */
export type HabitPage = {
  data: Array<Flagged>;
  pagination: Pagination;
  profile: ProfileStatus;
  flag_one_in: number;
  /**
   * Rows across the contest with no decision on what they show now.
   */
  to_review: number;
  /**
   * Problems whose accepted submissions have a structure score.
   */
  structure_problems: number;
  structure_needs: StructureNeeds;
};

export type HabitReviewRequest = {
  /**
   * Each listed row, as its problem and contestant.
   */
  rows: Array<[number, number]>;
  status: Review;
  note?: string;
};

export type ImportLanguage = {
  id: string;
  name: string;
  extensions: Array<string>;
};

/**
 * What an import takes.
 */
export type ImportOptions = {
  zip_bytes: number;
  source_bytes: number;
  expanded_bytes: number;
  max_files: number;
  languages: Array<ImportLanguage>;
};

export type Likeness = {
  problem_id: number;
  label: string | null;
  title: string | null;
  user_id: number;
  username: string;
  display_name: string | null;
  submission_id: number;
  score: number;
  alike: number;
  reference_id: number;
  reference_label: string;
  fragments: Array<Fragment>;
  left: Program;
  right: Program;
};

export type MatchDetail = {
  match: MatchRow;
  left_total: number;
  right_total: number;
  fragments: Array<Fragment>;
  left: Program;
  right: Program;
};

export type MatchReviewRequest = {
  match_ids: Array<number>;
  status: Review;
  note?: string;
};

export type MatchRow = {
  id: number;
  problem_id: number;
  label: string | null;
  title: string | null;
  grammar: string;
  submission_id: number;
  user_id: number;
  username: string;
  display_name: string | null;
  /**
   * Whether the contestant is disqualified from the contest now.
   */
  disqualified: boolean;
  reference_id: number;
  reference_label: string;
  reference_language: string;
  reference_revision: number;
  versions: number;
  best: boolean;
  reviewed_submission_id: number | null;
  reviewed_reference_id: number | null;
  reviewed_revision: number | null;
  versions_changed: boolean;
  /**
   * 0..=1.
   */
  similarity: number;
  submission_share: number;
  reference_share: number;
  longest: number;
  overlap: number;
  review: Review;
  note: string;
};

/**
 * One reference as staff add it.
 */
export type NewReference = {
  problem_id: number;
  /**
   * The submission language it is written in, as contestants submit it
   * (`cpp`, `python3`, ...).
   */
  language: string;
  /**
   * Where it came from, such as the model and prompt that wrote it.
   */
  label: string;
  source: string;
};

export type Overview = {
  problems: Array<ProblemStatus>;
  /**
   * Percent: the threshold of a problem that has none of its own.
   */
  flag_threshold: number;
  /**
   * Whether each problem is flagged from its own threshold.
   */
  flag_per_problem: boolean;
  /**
   * Percent.
   */
  reference_flag_threshold: number;
  import_options: ImportOptions;
  /**
   * Percent.
   */
  min_similarity: number;
  auto_check: boolean;
  contest_ended: boolean;
  auto_queued: boolean;
};

/**
 * A page of a list.
 */
export type Page<T> = {
  data: Array<T>;
  pagination: Pagination;
};

export type Pagination = {
  page: number;
  per_page: number;
  total: number;
  total_pages: number;
};

export type PairDetail = {
  pair: PairRow;
  left_total: number;
  right_total: number;
  fragments: Array<Fragment>;
  left: Program;
  right: Program;
};

export type PairRow = {
  id: number;
  problem_id: number;
  label: string | null;
  title: string | null;
  grammar: string;
  left_submission: number;
  right_submission: number;
  left_user: number;
  right_user: number;
  left_username: string;
  left_display_name: string | null;
  right_username: string;
  right_display_name: string | null;
  /**
   * Whether each contestant is disqualified from the contest now.
   */
  left_disqualified: boolean;
  right_disqualified: boolean;
  /**
   * 0..=1.
   */
  similarity: number;
  longest: number;
  overlap: number;
  reviewed_left: number | null;
  reviewed_right: number | null;
  versions_changed: boolean;
  review: Review;
  note: string;
  /**
   * When each side was submitted, read only where a view places the pair
   * in time: the pair list and the timeline lookup.
   */
  left_at?: string;
  right_at?: string;
};

/**
 * Code many contestants share, which the checks leave out, by an example.
 */
export type Passage = {
  id: number;
  submission_id: number;
  language: string;
  problem_id: number;
  label: string;
  title: string;
  first_line: number;
  last_line: number;
  holders: number;
  length: number;
};

/**
 * One problem as a reference generator needs it.
 */
export type ProblemBrief = {
  problem_id: number;
  label: string;
  title: string;
  /**
   * The statement, as the problem page shows it (Markdown).
   */
  statement: string;
  /**
   * Milliseconds.
   */
  time_limit: number;
  /**
   * KiB.
   */
  memory_limit: number;
};

export type ProblemStatus = {
  problem_id: number;
  label: string;
  title: string;
  run_id: number | null;
  run_status: RunStatus | null;
  run_trigger: Trigger | null;
  run_error: string | null;
  run_created_at: string | null;
  run_finished_at: string | null;
  submissions: number | null;
  pairs: number | null;
  /**
   * The similarity the shown run's pairs are flagged from, 0..=1.
   */
  flag_at: number | null;
  /**
   * Whether that threshold is the problem's own.
   */
  flag_own: boolean;
  /**
   * Pairs at or above the flag threshold in the newest finished run.
   */
  flagged: number;
  flagged_unreviewed: number;
  confirmed: number;
  /**
   * Whether a newer run than the one shown is queued or running.
   */
  pending: boolean;
  /**
   * Whether a finished run's pairs are shown, even when a newer check
   * failed.
   */
  has_results: boolean;
  /**
   * Contestants' submissions the shown check did not see as they are now:
   * sent, judged or rejudged since it started.
   */
  outdated: number;
  /**
   * Reference solutions the problem holds now.
   */
  reference_count: number;
  /**
   * The newest comparison can still be working while an older one is shown.
   */
  reference_status: RunStatus | null;
  reference_error: string | null;
  reference_pass_id: number | null;
  /**
   * Contestants whose strongest match in the published pass is flagged.
   */
  reference_flagged: number;
  reference_flagged_unreviewed: number;
};

/**
 * What the habits view says about the contest's profile.
 */
export type ProfileStatus = {
  fitted: boolean;
  /**
   * References long enough to count habits in, and how many a profile
   * needs.
   */
  model_programs: number;
  needed_programs: number;
  field_programs: number;
};

/**
 * One of two programs shown side by side.
 */
export type Program = {
  language: string;
  source: string;
};

export type Queued = {
  queued: number;
};

/**
 * One habit behind a flag: shown by the program, or one people show that
 * it lacks.
 */
export type Reason = {
  habit: string;
  shown: boolean;
};

export type ReferenceBrief = {
  contest_id: number;
  problems: Array<ProblemBrief>;
  /**
   * Languages contestants submitted in, most used first.
   */
  languages: Array<string>;
};

export type ReferenceRow = {
  id: number;
  problem_id: number;
  label: string;
  language: string;
  lines: number;
  added_at: string;
};

export type ReferenceSource = {
  id: number;
  problem_id: number;
  label: string;
  language: string;
  source: string;
};

/**
 * A reviewer's decision on a pair.
 */
export type Review = 'unreviewed' | 'confirmed' | 'dismissed';

export type ReviewRequest = {
  pair_ids: Array<number>;
  status: Review;
  note?: string;
};

export type RunRequest = {
  /**
   * The problems to check; every problem of the contest when left out.
   */
  problem_ids?: Array<number>;
};

/**
 * Where a check or a comparison with the references is.
 */
export type RunStatus = 'queued' | 'running' | 'done' | 'failed';

export type SharedUser = {
  user_id: number;
  username: string;
  display_name: string | null;
};

/**
 * A submission's structure score and the reference it is most like.
 */
export type Structure = {
  /**
   * The contestant's version on the problem that scores highest.
   */
  submission_id: number;
  score: number;
  reference_id: number;
  reference_label: string;
  alike: number;
};

/**
 * What a problem needs before its structure is scored.
 */
export type StructureNeeds = {
  references: number;
  submissions: number;
};

export type SubmissionLinks = {
  /**
   * The strongest pairs holding each submission, most similar first.
   */
  pairs: Array<PairRow>;
  /**
   * Each submission's closest reference, most similar first.
   */
  matches: Array<MatchRow>;
  /**
   * What the AI signals list flags each submission for.
   */
  flags: Array<Flags>;
};

export type Trigger = 'manual' | 'auto';

export type Updated = {
  updated: number;
};

/** What each route answers with, and the body it reads. */
export interface Routes {
  'GET /api/plugins/dolos/contests/{contest_id}/overview': {
    answer: Data<Overview>;
  };
  'POST /api/plugins/dolos/contests/{contest_id}/runs': {
    answer: Data<Queued>;
    body: RunRequest;
  };
  'GET /api/plugins/dolos/contests/{contest_id}/pairs': {
    answer: Page<PairRow>;
  };
  'GET /api/plugins/dolos/contests/{contest_id}/pairs/{pair_id}': {
    answer: Data<PairDetail>;
  };
  'GET /api/plugins/dolos/contests/{contest_id}/submission-links': {
    answer: Data<SubmissionLinks>;
  };
  'GET /api/plugins/dolos/contests/{contest_id}/clusters': {
    answer: Data<Array<Cluster>>;
  };
  'POST /api/plugins/dolos/contests/{contest_id}/reviews': {
    answer: Data<Updated>;
    body: ReviewRequest;
  };
  'GET /api/plugins/dolos/contests/{contest_id}/reference-brief': {
    answer: Data<ReferenceBrief>;
  };
  'GET /api/plugins/dolos/contests/{contest_id}/references': {
    answer: Data<Array<ReferenceRow>>;
  };
  'GET /api/plugins/dolos/contests/{contest_id}/references/{reference_id}': {
    answer: Data<ReferenceSource>;
  };
  'POST /api/plugins/dolos/contests/{contest_id}/references': {
    answer: Data<Added>;
    body: AddReferencesRequest;
  };
  'POST /api/plugins/dolos/contests/{contest_id}/references/delete': {
    answer: Data<Deleted>;
    body: DeleteReferencesRequest;
  };
  'GET /api/plugins/dolos/contests/{contest_id}/reference-matches': {
    answer: Page<MatchRow>;
  };
  'GET /api/plugins/dolos/contests/{contest_id}/habits': {
    answer: HabitPage;
  };
  'GET /api/plugins/dolos/contests/{contest_id}/reference-matches/{match_id}': {
    answer: Data<MatchDetail>;
  };
  'GET /api/plugins/dolos/contests/{contest_id}/habits/structure/{submission_id}': {
    answer: Data<Likeness>;
  };
  'POST /api/plugins/dolos/contests/{contest_id}/habits/reviews': {
    answer: Data<Updated>;
    body: HabitReviewRequest;
  };
  'POST /api/plugins/dolos/contests/{contest_id}/reference-reviews': {
    answer: Data<Updated>;
    body: MatchReviewRequest;
  };
  'GET /api/plugins/dolos/contests/{contest_id}/history': {
    answer: Page<Attempt>;
  };
  'GET /api/plugins/dolos/contests/{contest_id}/common/{sample_id}': {
    answer: Data<Array<string>>;
  };
  'GET /api/plugins/dolos/contests/{contest_id}/common': {
    answer: Page<Passage>;
  };
  'GET /api/plugins/dolos/contests/{contest_id}/common/{sample_id}/users': {
    answer: Page<SharedUser>;
  };
  'POST /api/plugins/dolos/contests/{contest_id}/references/{reference_id}/edit': {
    answer: Data<Updated>;
    body: NewReference;
  };
  'POST /api/plugins/dolos/contests/{contest_id}/exports': {
    answer: Data<ExportCreated>;
    body: Export;
  };
  'GET /api/plugins/dolos/contests/{contest_id}/exports/{export_id}/{page}': {
    answer: Data<Array<ExportRow>>;
  };
}
