import { useApiClient } from '@broccoli/web-sdk/api';
import { useLiveQuery } from '@broccoli/web-sdk/live';

import type { DlqApiFilter } from '@/features/dlq/filter';
import { DLQ_LIVE, DLQ_POLL_MS } from '@/features/dlq/live';

interface Params {
  page: number;
  perPage: number;
  filter: DlqApiFilter;
  enabled?: boolean;
}

export function useDlqList({ page, perPage, filter, enabled = true }: Params) {
  const apiClient = useApiClient();

  return useLiveQuery({
    queryKey: ['dlq', 'list', { page, perPage, filter }],
    // `/dlq` requires dlq:manage. Callers that render before their own
    // permission check must pass `enabled: false`, or this read 403-loops for
    // unauthorized viewers (hooks run before an early Unauthorized return).
    enabled,
    pace: DLQ_POLL_MS,
    live: DLQ_LIVE,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/dlq', {
        params: { query: { page, per_page: perPage, ...filter } },
      });
      if (error) throw error;
      return data;
    },
  });
}
