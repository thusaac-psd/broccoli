import { parseApiError, serverNow, useApiClient } from '@broccoli/web-sdk/api';
import { useAuthReady } from '@broccoli/web-sdk/auth';
import { type Contest, contestPollPace } from '@broccoli/web-sdk/contest';
import { pollInterval } from '@broccoli/web-sdk/hooks';
import { contestChannel, useLiveStatus } from '@broccoli/web-sdk/live';
import { useQuery } from '@tanstack/react-query';
import { useEffect, useState } from 'react';

/** The query key of the contest `contestId`, for refetching it from elsewhere. */
export const contestQueryKey = (contestId: number) => ['contest', contestId];

/**
 * The contest `contestId`, with the phase and plugin outage the server
 * reports. The query polls itself (`contestPollPace`): once the server clock
 * passes the instant the phase next changes, until the server reports the
 * new phase; about once a minute while the contest runs, so an outage that
 * starts or ends shows; every 10 s or so while it is paused (ten times as
 * seldom while the page hears of the contest's changes live, which tell it
 * of a resume at once); and slowly while the contest's plugin is out, until
 * it is back.
 * Every view of the contest shares this one query, so they move on together
 * and on the server's word, and a poll still in flight is never cancelled
 * for the next.
 */
export function useContestInfo(contestId: number) {
  const apiClient = useApiClient();
  const authReady = useAuthReady();
  // The contest layout refreshes the contest on every change it hears of.
  const heard = useLiveStatus(contestChannel(contestId)).state === 'live';
  const query = useQuery({
    queryKey: contestQueryKey(contestId),
    enabled: authReady && Number.isFinite(contestId),
    queryFn: async ({ signal }) => {
      const { data, error } = await apiClient.GET('/contests/{id}', {
        params: { path: { id: contestId } },
        signal,
      });
      if (error) throw error;
      return data;
    },
    refetchInterval: pollInterval<Contest>((contest) =>
      contest ? contestPollPace(contest, serverNow(), undefined, heard) : false,
    ),
  });
  return {
    contest: query.data,
    isLoading: query.isLoading,
    error: query.error,
    query,
  };
}

/**
 * Whether the contest `contestId` does not exist for this viewer (deleted,
 * never created, or hidden), from its first not-found answer until it loads.
 * A refetch of a contest that never loaded clears its error while it runs,
 * so a view that switched on the error alone would remount its panels on
 * every refetch, and their mounting would refetch again.
 */
export function useContestMissing(contestId: number): boolean {
  const { contest, error } = useContestInfo(contestId);
  const notFound = parseApiError(error)?.code === 'NOT_FOUND';
  const [missing, setMissing] = useState<number | null>(null);
  useEffect(() => {
    if (notFound) setMissing(contestId);
    else if (contest) setMissing(null);
  }, [notFound, contest, contestId]);
  return notFound || (missing === contestId && !contest);
}
