import { useApiClient } from '@broccoli/web-sdk/api';
import { useQuery } from '@tanstack/react-query';

export function problemReadinessQueryKey(problemId: number) {
  return ['readiness', 'problem', problemId] as const;
}

export function contestReadinessQueryKey(contestId: number) {
  return ['readiness', 'contest', contestId] as const;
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
