import { serverNow, useApiClient } from '@broccoli/web-sdk/api';
import { useAuthReady } from '@broccoli/web-sdk/auth';
import { type Contest, contestPollPace } from '@broccoli/web-sdk/contest';
import { pollInterval } from '@broccoli/web-sdk/hooks';
import { useLiveState } from '@broccoli/web-sdk/live';
import { useQuery } from '@tanstack/react-query';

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
  const heard = useLiveState(Number.isFinite(contestId) ? contestId : null);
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
