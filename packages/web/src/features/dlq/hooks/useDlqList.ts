import { useApiClient } from '@broccoli/web-sdk/api';
import { pollInterval } from '@broccoli/web-sdk/hooks';
import { useQuery } from '@tanstack/react-query';

import type { DlqApiFilter } from '@/features/dlq/filter';

interface Params {
  page: number;
  perPage: number;
  filter: DlqApiFilter;
  enabled?: boolean;
}

const REFETCH_INTERVAL_MS = 10_000;

export function useDlqList({ page, perPage, filter, enabled = true }: Params) {
  const apiClient = useApiClient();

  return useQuery({
    queryKey: ['dlq', 'list', { page, perPage, filter }],
    // `/dlq` requires dlq:manage. Callers that render before their own
    // permission check must pass `enabled: false`, or this poll 403-loops for
    // unauthorized viewers (hooks run before an early Unauthorized return).
    enabled,
    refetchInterval: pollInterval(REFETCH_INTERVAL_MS),
    refetchIntervalInBackground: false,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/dlq', {
        params: { query: { page, per_page: perPage, ...filter } },
      });
      if (error) throw error;
      return data;
    },
  });
}
