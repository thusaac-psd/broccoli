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
  flagged: number;
  flagged_unreviewed: number;
  confirmed: number;
  pending: boolean;
  /** Whether a finished check's pairs are shown. */
  has_results: boolean;
}

export interface Overview {
  problems: ProblemStatus[];
  /** Percent. */
  flag_threshold: number;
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
}

export interface Fragment {
  /** One-based, inclusive. */
  left: [number, number];
  right: [number, number];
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
}
