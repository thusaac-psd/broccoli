import type { HabitFilters, MatchFilters, PairFilters } from '../types.ts';

/**
 * Query keys. Every key starts with `all(contestId)`, element for element and
 * of the same types, so invalidating `all` after a review or a finished check
 * refreshes every view of the contest. They are strings only, since the SDK's
 * DataTable takes a `string[]` key.
 */
export const keys = {
  all: (contestId: number): string[] => ['dolos', String(contestId)],
  overview: (contestId: number) => [...keys.all(contestId), 'overview'],
  pairs: (contestId: number, filters: PairFilters) => [
    ...keys.all(contestId),
    'pairs',
    JSON.stringify(filters),
  ],
  pair: (contestId: number, pairId: number) => [
    ...keys.all(contestId),
    'pair',
    String(pairId),
  ],
  clusters: (contestId: number, problemId?: number) => [
    ...keys.all(contestId),
    'clusters',
    problemId == null ? 'all' : String(problemId),
  ],
  contestant: (contestId: number, userId: number, page: number) => [
    ...keys.all(contestId),
    'contestant',
    String(userId),
    String(page),
  ],
  matches: (contestId: number, filters: MatchFilters) => [
    ...keys.all(contestId),
    'matches',
    JSON.stringify(filters),
  ],
  habits: (contestId: number, filters: HabitFilters) => [
    ...keys.all(contestId),
    'habits',
    JSON.stringify(filters),
  ],
  match: (contestId: number, matchId: number) => [
    ...keys.all(contestId),
    'match',
    String(matchId),
  ],
  habitsToReview: (contestId: number) => [
    ...keys.all(contestId),
    'habits-to-review',
  ],
  likeness: (contestId: number, submissionId: number) => [
    ...keys.all(contestId),
    'likeness',
    String(submissionId),
  ],
  references: (contestId: number, problemId: number) => [
    ...keys.all(contestId),
    'references',
    String(problemId),
  ],
  reference: (contestId: number, referenceId: number) => [
    ...keys.all(contestId),
    'reference',
    String(referenceId),
  ],
  /** Keyed by the page's submissions, so every row of a page shares one request. */
  submissionLinks: (contestId: number, ids: readonly number[]) => [
    ...keys.all(contestId),
    'submission-links',
    ids.join(','),
  ],
  between: (contestId: number, userId: number, withUserId?: number) => [
    ...keys.all(contestId),
    'between',
    String(userId),
    String(withUserId ?? ''),
  ],
};
