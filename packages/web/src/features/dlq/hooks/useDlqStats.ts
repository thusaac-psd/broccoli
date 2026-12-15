import { useApiClient } from '@broccoli/web-sdk/api';
import { useLiveQuery } from '@broccoli/web-sdk/live';

import { DLQ_LIVE, DLQ_POLL_MS } from '@/features/dlq/live';

export function useDlqStats({ enabled = true }: { enabled?: boolean } = {}) {
  const apiClient = useApiClient();

  return useLiveQuery({
    queryKey: ['dlq', 'stats'],
    // `/dlq/stats` requires dlq:manage. Callers that render before their own
    // permission check must pass `enabled: false`, or this read 403-loops for
    // unauthorized viewers (hooks run before an early Unauthorized return).
    enabled,
    pace: DLQ_POLL_MS,
    live: DLQ_LIVE,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/dlq/stats');
      if (error) throw error;
      return data;
    },
  });
}
