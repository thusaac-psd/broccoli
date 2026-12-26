import { parseApiError, serverNow, useApiClient } from '@broccoli/web-sdk/api';
import { useAuthReady } from '@broccoli/web-sdk/auth';
import { type Contest, contestInfoPace } from '@broccoli/web-sdk/contest';
import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';
import { useEffect, useState } from 'react';

/** The query key of the contest `contestId`, for refetching it from elsewhere. */
export const contestQueryKey = (contestId: number) =>
  ['contest', contestId] as const;

/**
 * The contest `contestId`, with the phase and plugin outage the server
 * reports. The query polls itself (`contestInfoPace`): once the server clock
 * passes the instant the phase next changes, until the server reports the
 * new phase; about once a minute while the contest runs, so an outage that
 * starts or ends shows; every 10 s or so while it is paused (ten times as
 * seldom while the page hears of the contest's changes live, which tell it
 * of a resume at once); about once a minute before the start and just after
 * the end while the page hears nothing live, in case either is moved; and
 * slowly while the contest's plugin is out, until it is back.
 * Every view of the contest shares this one query, so they move on together
 * and on the server's word, and a poll still in flight is never cancelled
 * for the next.
 */
export function useContestInfo(contestId: number) {
  const apiClient = useApiClient();
  const authReady = useAuthReady();
  const query = useLiveQuery({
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
    // Every view shares one subscription: an edit, a pause or a resume
    // reads the contest once. Its phase turns over with time, not with an
    // event, so its pace keeps every deadline and slows only a pause.
    pace: (contest: Contest | undefined, live) =>
      contest ? contestInfoPace(contest, serverNow(), undefined, live) : false,
    live: {
      channel: contestChannel(contestId),
      livePace: null,
    },
    // Opened before the contest is activated, it fills in once it is.
    opensLater: true,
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
