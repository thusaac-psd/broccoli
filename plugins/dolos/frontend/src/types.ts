export type Review = 'unreviewed' | 'confirmed' | 'dismissed';

export type RunStatus = 'queued' | 'running' | 'done' | 'failed';

export interface ProblemStatus {
  problem_id: number;
  label: string;
  title: string;
  run_id: number | null;
  run_status: RunStatus | null;
  run_trigger: 'manual' | 'auto' | null;
  run_error: string | null;
  run_created_at: string | null;
  run_finished_at: string | null;
  submissions: number | null;
  pairs: number | null;
  /** The similarity the shown pairs are flagged from, 0..1. */
  flag_at: number | null;
  /** Whether that threshold is the problem's own, not the fixed one. */
  flag_own: boolean;
  flagged: number;
  flagged_unreviewed: number;
  confirmed: number;
  pending: boolean;
  /** Whether a finished check's pairs are shown. */
  has_results: boolean;
  /** Reference solutions the problem holds now. */
  reference_count: number;
  reference_status: RunStatus | null;
  reference_error: string | null;
  /** The published comparison, even while another runs. */
  reference_pass_id: number | null;
  /** Contestants whose strongest reference match is flagged. */
  reference_flagged: number;
  reference_flagged_unreviewed: number;
}

export interface ImportOptions {
  zip_bytes: number;
  source_bytes: number;
  expanded_bytes: number;
  max_files: number;
  languages: { id: string; name: string; extensions: string[] }[];
}

export interface Overview {
  import_options: ImportOptions;
  reference_flag_threshold: number;
  problems: ProblemStatus[];
  /** Percent: the threshold of a problem that has none of its own. */
  flag_threshold: number;
  /** Whether each problem is flagged from its own threshold. */
  flag_per_problem: boolean;
  /** Percent. */
  min_similarity: number;
  auto_check: boolean;
  contest_ended: boolean;
  auto_queued: boolean;
}

export interface Pair {
  id: number;
  problem_id: number;
  label: string | null;
  title: string | null;
  grammar: string;
  left_submission: number;
  right_submission: number;
  left_user: number;
  right_user: number;
  reviewed_left: number | null;
  reviewed_right: number | null;
  versions_changed: boolean;
  left_username: string;
  left_display_name: string | null;
  right_username: string;
  right_display_name: string | null;
  /** 0..1. */
  similarity: number;
  longest: number;
  overlap: number;
  review: Review;
  note: string;
  /** When each side was submitted (ISO 8601), where a list places the pair in time. */
  left_at?: string;
  right_at?: string;
}

/** What the current results say about the submissions on a timeline page. */
export interface SubmissionLinks {
  /** The strongest pairs holding each submission, most similar first. */
  pairs: Pair[];
  /** Each submission's closest reference, most similar first. */
  matches: ReferenceMatch[];
  /** What the AI signals list flags each submission for. */
  flags: AiFlags[];
}

/** A reason a submission is on the AI signals list. */
export type AiFlagKind =
  | 'marker'
  | 'comment'
  | 'stripped'
  | 'habits'
  | 'structure';

export interface AiFlags {
  submission_id: number;
  problem_id: number;
  user_id: number;
  kinds: AiFlagKind[];
}

/** `[start row, start column, end row, end column]`: zero-based, columns in UTF-8 bytes, the end inclusive. */
export type Span = [number, number, number, number];

export interface Fragment {
  /** One-based, inclusive. */
  left: [number, number];
  right: [number, number];
  /** The exact matched code. A stored result may carry only the lines. */
  left_span?: Span;
  right_span?: Span;
  length: number;
}

export interface PairDetail {
  pair: Pair;
  left_total: number;
  right_total: number;
  fragments: Fragment[];
  left: { language: string; source: string };
  right: { language: string; source: string };
}

export interface ClusterMember {
  user_id: number;
  username: string;
  display_name: string | null;
  submission_id: number;
}

export interface Cluster {
  problem_id: number;
  label: string | null;
  title: string | null;
  members: ClusterMember[];
  pair_ids: number[];
  max_similarity: number;
  mean_similarity: number;
}

export interface Paged<T> {
  data: T[];
  pagination: {
    page: number;
    per_page: number;
    total: number;
    total_pages: number;
  };
}

export interface PairFilters {
  problemId?: number;
  userId?: number;
  /** With `userId`: only the pairs of these two contestants. */
  withUserId?: number;
  review?: Review;
  /** Percent. */
  minSimilarity?: number;
  /** Only flagged pairs, each by its problem's threshold. */
  flagged?: boolean;
}

/** A submission's closest reference solution in the current results. */
export interface ReferenceMatch {
  id: number;
  problem_id: number;
  label: string | null;
  title: string | null;
  grammar: string;
  submission_id: number;
  user_id: number;
  username: string;
  display_name: string | null;
  reference_id: number;
  reference_label: string;
  reference_language: string;
  reference_revision: number;
  best: boolean;
  versions: number;
  versions_changed: boolean;
  reviewed_submission_id: number | null;
  reviewed_reference_id: number | null;
  reviewed_revision: number | null;
  submission_share: number;
  reference_share: number;
  /** 0..1. */
  similarity: number;
  longest: number;
  overlap: number;
  review: Review;
  note: string;
}

/** A match with both programs: the submission left, the reference right. */
export interface ReferenceMatchDetail {
  match: ReferenceMatch;
  left_total: number;
  right_total: number;
  fragments: Fragment[];
  left: { language: string; source: string };
  right: { language: string; source: string };
}

export interface MatchFilters {
  problemId?: number;
  userId?: number;
  review?: Review;
  /** Percent. */
  minSimilarity?: number;
}

export interface HabitFilters {
  problemId?: number;
  userId?: number;
  review?: Review;
}

/** One habit behind a flag: shown, or one people show that is absent. */
export interface HabitReason {
  habit: string;
  shown: boolean;
}

/** A contestant's highest-scoring flagged submission on a problem. */
export interface FlaggedHabits {
  problem_id: number;
  label: string | null;
  title: string | null;
  user_id: number;
  username: string;
  display_name: string | null;
  submission_id: number;
  /** Absent while the contest has no profile. */
  score: number | null;
  /** A comment an assistant wrote to the person it answered. */
  note: string | null;
  /** The earlier submission with the same code and its comments. */
  stripped_from: number | null;
  /** The word hidden in a statement that it repeats. */
  marker: string | null;
  /** Set when the structure of a version is among the closest to the AI references. */
  structure: FlaggedStructure | null;
  versions: number;
  problems: number;
  match_id: number | null;
  reference_similarity: number | null;
  /** The decision on this contestant and problem, shared with AI matches. */
  review: Review;
  review_note: string;
  /** The decision was made on another version. */
  review_changed: boolean;
  reasons: HabitReason[];
}

/** How a contestant's closest version on a problem sits beside the AI references. */
export interface FlaggedStructure {
  submission_id: number;
  score: number;
  reference_id: number;
  reference_label: string;
  /** The share of the two programs' shapes that both have, 0..=1. */
  alike: number;
}

/** A structure-flagged submission beside the reference it is most like. */
export interface Likeness {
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
  fragments: Fragment[];
  left: { language: string; source: string };
  right: { language: string; source: string };
}

export interface HabitProfile {
  fitted: boolean;
  model_programs: number;
  needed_programs: number;
  field_programs: number;
}

export interface HabitPage extends Paged<FlaggedHabits> {
  profile: HabitProfile;
  flag_one_in: number;
  /** Rows across the contest with no decision yet. */
  to_review: number;
  /** Problems whose accepted submissions have a structure score. */
  structure_problems: number;
  /** What a problem needs before its structure is scored. */
  structure_needs: { references: number; submissions: number };
}

/** A stored reference solution, without its source. */
export interface Reference {
  id: number;
  problem_id: number;
  label: string;
  language: string;
  lines: number;
  added_at: string;
}

export interface ReferenceSource {
  id: number;
  problem_id: number;
  label: string;
  language: string;
  source: string;
}

/** One reference as it is added, and as the generator writes it. */
export interface NewReference {
  problem_id: number;
  language: string;
  label: string;
  source: string;
}

/** What the reference generator reads: the contest's problems. */
export interface ReferenceBrief {
  contest_id: number;
  problems: {
    problem_id: number;
    label: string;
    title: string;
    statement: string;
    time_limit: number;
    memory_limit: number;
  }[];
  /** Languages contestants submitted in, most used first. */
  languages: string[];
}

interface ProblemRow {
  id: number;
  problem_id: number;
  label: string;
  title: string;
  language: string;
}
interface Author {
  username: string;
  display_name: string | null;
}
export interface Attempt extends ProblemRow, Author {
  elapsed_ms: number;
  user_id: number;
  created_at: string;
  bytes: number;
  score: number | null;
  verdict: import('@broccoli/web-sdk/submission').Verdict | null;
  status: import('@broccoli/web-sdk/submission').SubmissionStatus;
  /** What the AI signals list flags this version for. */
  ai_flags: AiFlagKind[];
  match_id: number | null;
  match_similarity: number | null;
  previous_id: number | null;
  attempt: number;
}
export interface Passage extends ProblemRow {
  submission_id: number;
  first_line: number;
  last_line: number;
  length: number;
  holders: number;
}
export interface AnalysisRows {
  history: Attempt;
  common: Passage;
}
export interface SharedUser extends Author {
  user_id: number;
}
