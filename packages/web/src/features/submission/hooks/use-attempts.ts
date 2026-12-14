import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth, viewerCacheKey } from '@broccoli/web-sdk/auth';
import {
  type SubmissionSummary,
  submissionViewKeys,
} from '@broccoli/web-sdk/submission';
import { useInfiniteQuery } from '@tanstack/react-query';

import { MAX_PER_PAGE } from '@/features/submission/api/fetch-all-pages';
import { fetchContestSubmissions } from '@/features/submission/api/fetch-contest-submissions';
import { fetchSubmissions } from '@/features/submission/api/fetch-submissions';

/** Whose attempts on which problem, as a submission names them. */
export interface AttemptsOf {
  userId: number;
  problemId: number;
  contestId?: number | null;
}

/** Which submissions a paged list reads; every field narrows it. */
export interface SubmissionFilter {
  contestId?: number | null;
  userId?: number | null;
  problemId?: number | null;
  /** Free text the server matches against username and problem title. */
  q?: string | null;
  /** Only this verdict, as the server names it. */
  verdict?: string | null;
}

/**
 * Submissions matching `filter`, newest first, a page at a time. A contest's
 * submissions read the contest's list, which its staff may read; any other
 * reads the platform list. The server decides what the viewer may see in
 * either.
 */
export function useSubmissionPages(
  name: string,
  filter: SubmissionFilter | null,
) {
  const apiClient = useApiClient();
  const { user } = useAuth();
  const query = useInfiniteQuery({
    queryKey: submissionViewKeys.list(
      name,
      filter?.contestId ?? null,
      filter?.userId ?? null,
      filter?.problemId ?? null,
      filter?.q ?? null,
      filter?.verdict ?? null,
      viewerCacheKey(user),
    ),
    enabled: filter !== null && !!user,
    initialPageParam: null as string | null,
    queryFn: ({ pageParam }) => {
      if (!filter) throw new Error('useSubmissionPages ran without a filter');
      const page = {
        cursor: pageParam,
        per_page: MAX_PER_PAGE,
        sort_by: 'created_at' as const,
        sort_order: 'desc' as const,
        userId: filter.userId,
        problemId: filter.problemId,
        q: filter.q,
        verdict: filter.verdict,
      };
      return filter.contestId
        ? fetchContestSubmissions(apiClient, {
            ...page,
            contestId: filter.contestId,
          })
        : fetchSubmissions(apiClient, page);
    },
    getNextPageParam: (last) =>
      last.pagination.has_more ? (last.pagination.next_cursor ?? null) : null,
  });
  const submissions: SubmissionSummary[] =
    query.data?.pages.flatMap((page) => page.data) ?? [];
  return { query, submissions };
}

/** One contestant's submissions on one problem, newest first. */
export function useAttempts(of: AttemptsOf | null) {
  const { query, submissions } = useSubmissionPages('attempts', of);
  return { query, attempts: submissions };
}
