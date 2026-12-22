import type { MatchFilters, PairFilters } from '../types.ts';

export interface PageParams {
  page: number;
  per_page: number;
  search?: string;
  sort_by?: string;
  sort_order?: 'asc' | 'desc';
}

/** A list's query parameters; an undefined one is not sent. */
export type ListQuery = Record<string, string | number | boolean | undefined>;

/** Lists include pagination. Exports span every page of the same query. */
export function pairQuery(
  filters: PairFilters,
  page: Partial<PageParams>,
): ListQuery {
  return {
    page: page.page,
    per_page: page.per_page,
    search: page.search?.trim() || undefined,
    sort_by: page.sort_by || undefined,
    sort_order: page.sort_order,
    problem_id: filters.problemId,
    user_id: filters.userId,
    with_user_id: filters.withUserId,
    review: filters.review,
    min_similarity: filters.minSimilarity,
    flagged: filters.flagged || undefined,
  };
}

/** The reference match list's query. */
export function matchQuery(
  filters: MatchFilters,
  page: Partial<PageParams>,
): ListQuery {
  return pairQuery(
    {
      problemId: filters.problemId,
      userId: filters.userId,
      review: filters.review,
      minSimilarity: filters.minSimilarity,
    },
    { ...page, sort_by: undefined, sort_order: undefined },
  );
}
