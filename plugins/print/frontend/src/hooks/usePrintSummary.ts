import { SITE_CHANNEL, useLiveQuery } from '@broccoli/web-sdk/live';

import { usePrintApi } from './usePrintApi';

/** Whether the contest prints, and how many of its jobs wait, for staff. */
export function usePrintSummary(contestId: number | undefined) {
  const api = usePrintApi();
  return useLiveQuery({
    queryKey: ['print', 'summary', contestId],
    queryFn: () => api.contestSummary(contestId as number),
    enabled: contestId !== undefined,
    pace: 15_000,
    // The queue's staff hear every contest's jobs on the site.
    live: {
      channel: SITE_CHANNEL,
      topics: 'print.jobs',
      minIntervalMs: 10_000,
    },
  });
}
