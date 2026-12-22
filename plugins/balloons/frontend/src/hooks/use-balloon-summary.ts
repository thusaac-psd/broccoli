import { useLiveQuery } from '@broccoli/web-sdk/live';

import { balloonKeys, balloonsLive, useBalloonsApi } from '../lib/api';

/** How often the waiting balloons are counted. */
const SUMMARY_POLL_MS = 15_000;

/** Whether the contest uses balloons, and how many wait. */
export function useBalloonSummary(contestId: number | undefined) {
  const api = useBalloonsApi(contestId ?? 0);
  return useLiveQuery({
    queryKey: balloonKeys.summary(contestId ?? 0),
    queryFn: () => api.summary(),
    enabled: contestId !== undefined,
    pace: SUMMARY_POLL_MS,
    // Balloons held for the end join the queue when the contest ends, which
    // no event tells: the count keeps its pace.
    live: { ...balloonsLive(contestId), livePace: null },
  });
}
