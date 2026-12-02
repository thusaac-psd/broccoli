import { useApiClient } from '@broccoli/web-sdk/api';
import { type QueryClient, useQuery } from '@tanstack/react-query';

/**
 * The cache key every readiness shares: what a problem or contest lacks
 * follows its test data, its configs, its checker source and the plugins,
 * so any of those changing refetches all of them.
 */
export const READINESS_QUERY_KEY = ['readiness'] as const;

export function problemReadinessQueryKey(problemId: number) {
  return [...READINESS_QUERY_KEY, 'problem', problemId];
}

export function contestReadinessQueryKey(contestId: number) {
  return [...READINESS_QUERY_KEY, 'contest', contestId];
}

/** Refetch every readiness shown. */
export function invalidateReadiness(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: READINESS_QUERY_KEY });
}

/** What the problem still lacks before it can be judged. */
export function useProblemReadiness(
  problemId: number,
  { enabled = true }: { enabled?: boolean } = {},
) {
  const apiClient = useApiClient();
  return useQuery({
    queryKey: problemReadinessQueryKey(problemId),
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/problems/{id}/readiness', {
        params: { path: { id: problemId } },
      });
      if (error) throw error;
      return data;
    },
    enabled,
  });
}

/** What the contest and each of its problems still lack. */
export function useContestReadiness(
  contestId: number,
  { enabled = true }: { enabled?: boolean } = {},
) {
  const apiClient = useApiClient();
  return useQuery({
    queryKey: contestReadinessQueryKey(contestId),
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/contests/{id}/readiness', {
        params: { path: { id: contestId } },
      });
      if (error) throw error;
      return data;
    },
    enabled,
  });
}
