import type { Review } from './contract.gen';

export type {
  Attempt,
  Cluster,
  ClusterMember,
  ExportKind,
  ExportRow,
  Fragment,
  HabitPage,
  ImportOptions,
  Likeness,
  NewReference,
  Overview,
  PairDetail,
  Passage,
  ProblemStatus,
  ReferenceBrief,
  ReferenceSource,
  Review,
  RunStatus,
  SharedUser,
  SubmissionLinks,
} from './contract.gen';
export type {
  FlagKind as AiFlagKind,
  Flags as AiFlags,
  Flagged as FlaggedHabits,
  Structure as FlaggedStructure,
  ProfileStatus as HabitProfile,
  Reason as HabitReason,
  Page as Paged,
  PairRow as Pair,
  ReferenceRow as Reference,
  MatchRow as ReferenceMatch,
  MatchDetail as ReferenceMatchDetail,
} from './contract.gen';

/** `[start row, start column, end row, end column]`, as `Fragment` holds it. */
export type Span = [number, number, number, number];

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
