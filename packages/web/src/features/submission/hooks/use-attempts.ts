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

/**
 * One contestant's submissions on one problem, newest first, a page at a
 * time. A contest submission reads the contest's list, which its staff may
 * read; any other reads the platform list. The server decides what the
 * viewer may see in either.
 */
export function useAttempts(of: AttemptsOf | null) {
  const apiClient = useApiClient();
  const { user } = useAuth();
  const query = useInfiniteQuery({
    queryKey: submissionViewKeys.list(
      'attempts',
      of?.contestId ?? null,
      of?.userId,
      of?.problemId,
      viewerCacheKey(user),
    ),
    enabled: of !== null && !!user,
    initialPageParam: null as string | null,
    queryFn: ({ pageParam }) => {
      if (!of) throw new Error('useAttempts ran without a submission');
      const page = {
        cursor: pageParam,
        per_page: MAX_PER_PAGE,
        sort_by: 'created_at' as const,
        sort_order: 'desc' as const,
        userId: of.userId,
        problemId: of.problemId,
      };
      return of.contestId
        ? fetchContestSubmissions(apiClient, {
            ...page,
            contestId: of.contestId,
          })
        : fetchSubmissions(apiClient, page);
    },
    getNextPageParam: (last) =>
      last.pagination.has_more ? (last.pagination.next_cursor ?? null) : null,
  });
  const attempts: SubmissionSummary[] =
    query.data?.pages.flatMap((page) => page.data) ?? [];
  return { query, attempts };
}
