import { useApiClient } from '@broccoli/web-sdk/api';
import { useLiveQuery } from '@broccoli/web-sdk/live';

/** The operations page's pace. */
export const OPS_PAGE_POLL_MS = 5000;
/** The pace elsewhere in the app, for the hold banner, badge and alerts. */
export const OPS_WATCH_POLL_MS = 15_000;

export const systemOverviewKey = ['system', 'overview'] as const;

export function useSystemOverview({
  enabled = true,
  every = OPS_PAGE_POLL_MS,
  inBackground = false,
}: {
  enabled?: boolean;
  /** Every observer polls at its own pace; the fastest wins. */
  every?: number;
  /** Keep polling while the tab is hidden, so alerts still arrive. */
  inBackground?: boolean;
} = {}) {
  const apiClient = useApiClient();

  return useLiveQuery({
    queryKey: systemOverviewKey,
    // `/admin/system/overview` is admin-only, so callers without the relevant
    // permission must pass `enabled: false`. Otherwise the query (which polls)
    // fires for every viewer and 403s on a loop — hooks run before a
    // component's permission-gated early return, so gating the render is not
    // enough; the fetch itself has to be gated here.
    enabled,
    pace: every,
    live: {
      pollOnly:
        "the overview's figures (queue depth, waits, latency, heartbeats) move with time",
    },
    refetchIntervalInBackground: inBackground,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/admin/system/overview');
      if (error) throw error;
      return data;
    },
  });
}
