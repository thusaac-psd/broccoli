import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { CONTEST_EXPORT, CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { useQuery } from '@tanstack/react-query';

/** Whether the viewer may read contest reports. */
export function useCanReadReport(): boolean {
  const { user } = useAuth();
  return !!user?.permissions.includes(CONTEST_MANAGE);
}

/** Whether the viewer may start a contest archive. */
export function useCanArchive(): boolean {
  const { user } = useAuth();
  return !!user?.permissions.includes(CONTEST_EXPORT);
}

/** The contest's post-contest report. */
export function useContestReport(contestId: number, enabled: boolean) {
  const apiClient = useApiClient();
  return useQuery({
    queryKey: ['contest-report', contestId],
    enabled,
    queryFn: async ({ signal }) => {
      const { data, error } = await apiClient.GET('/contests/{id}/report', {
        params: { path: { id: contestId } },
        signal,
      });
      if (error) throw error;
      return data;
    },
  });
}
