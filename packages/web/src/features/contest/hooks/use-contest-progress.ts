import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth, viewerCacheKey } from '@broccoli/web-sdk/auth';
import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';
import { LIST_POLL_MS, submissionViewKeys } from '@broccoli/web-sdk/submission';

import { fetchContestProgress } from '@/features/contest/api/fetch-contest-progress';
import { useContestContentGate } from '@/features/contest/hooks/use-contest-content-gate';

/**
 * Where the viewer stands on each problem of `contestId`, by problem id: a
 * problem they have not submitted to is absent. It is one of the contest's
 * submission lists, so a new submission or a change in what the viewer may
 * see reads it again with them.
 */
export function useContestProgress(contestId: number | null | undefined) {
  const apiClient = useApiClient();
  const { user } = useAuth();
  const { ready } = useContestContentGate(contestId);
  const id = contestId ?? NaN;

  const { data } = useLiveQuery({
    queryKey: submissionViewKeys.list(
      'contest',
      String(contestId),
      'progress',
      viewerCacheKey(user),
    ),
    enabled: ready && !!user,
    queryFn: () => fetchContestProgress(apiClient, id),
    pace: (progress) =>
      [...(progress?.values() ?? [])].includes('judging') && LIST_POLL_MS,
    live: {
      channel: contestChannel(contestId),
      topics: 'submission',
      invalidates: submissionViewKeys.list('contest', String(contestId)),
      spreadMs: 0,
      minIntervalMs: LIST_POLL_MS,
    },
  });
  return data;
}
