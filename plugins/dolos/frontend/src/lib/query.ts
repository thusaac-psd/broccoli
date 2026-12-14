import type { MatchFilters, PairFilters } from '../types.ts';

export interface PageParams {
  page: number;
  per_page: number;
  search?: string;
  sort_by?: string;
  sort_order?: 'asc' | 'desc';
}

/** Lists include pagination. Exports span every page of the same query. */
export function pairQueryString(
  filters: PairFilters,
  page: Partial<PageParams>,
): string {
  const q = new URLSearchParams();
  if (page.page != null) q.set('page', String(page.page));
  if (page.per_page != null) q.set('per_page', String(page.per_page));
  if (page.search?.trim()) q.set('search', page.search.trim());
  if (page.sort_by) q.set('sort_by', page.sort_by);
  if (page.sort_order) q.set('sort_order', page.sort_order);
  if (filters.problemId != null) q.set('problem_id', String(filters.problemId));
  if (filters.userId != null) q.set('user_id', String(filters.userId));
  if (filters.withUserId != null) {
    q.set('with_user_id', String(filters.withUserId));
  }
  if (filters.review) q.set('review', filters.review);
  if (filters.minSimilarity != null) {
    q.set('min_similarity', String(filters.minSimilarity));
  }
  if (filters.flagged) q.set('flagged', 'true');
  return q.toString();
}

/** The reference match list's query string. */
export function matchQueryString(
  filters: MatchFilters,
  page: Partial<PageParams>,
): string {
  return pairQueryString(
    {
      problemId: filters.problemId,
      userId: filters.userId,
      review: filters.review,
      minSimilarity: filters.minSimilarity,
    },
    { ...page, sort_by: undefined, sort_order: undefined },
  );
}
