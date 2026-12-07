import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth, viewerCacheKey } from '@broccoli/web-sdk/auth';
import { pollInterval } from '@broccoli/web-sdk/hooks';
import { useProblemPresentation } from '@broccoli/web-sdk/problem';
import { useQuery } from '@tanstack/react-query';

import { fetchContestProblemList } from '@/features/contest/api/fetch-contest-problem-list';
import { useContestContentGate } from '@/features/contest/hooks/use-contest-content-gate';
import { problemListRefetchInterval } from '@/features/contest/utils/problem-refresh';

/**
 * The problems of `contestId` the viewer may see. Every view of the list
 * shares this query, so all of them refresh together: periodically while
 * the contest runs (see `problemListRefetchInterval`).
 *
 * The list is fetched once the contest is open to this viewer
 * (`useContestContentGate`), and the moment it opens (when it typically
 * goes from hidden to full); `awaitingStart` says the viewer waits for that.
 */
export function useContestProblems(contestId: number | null | undefined) {
  const apiClient = useApiClient();
  const { user } = useAuth();
  const presentation = useProblemPresentation(contestId, user?.id);
  const id = contestId ?? NaN;
  const { contest, awaitingStart, ready } = useContestContentGate(contestId);

  const query = useQuery({
    queryKey: ['contest-problems', contestId, viewerCacheKey(user)],
    enabled: ready,
    queryFn: () => fetchContestProblemList(apiClient, id),
    refetchInterval: pollInterval(() => problemListRefetchInterval(contest)),
  });

  return {
    ...query,
    awaitingStart,
    data:
      presentation.allowedProblemIds === null
        ? query.data
        : query.data?.filter((problem) =>
            presentation.allowedProblemIds!.includes(problem.problem_id),
          ),
  };
}
