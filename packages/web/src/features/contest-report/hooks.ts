import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';
import { CONTEST_EXPORT, CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { useQuery } from '@tanstack/react-query';

import type { ReportProblem } from './report-model';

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

function useReportQuery(contestId: number, enabled: boolean) {
  const apiClient = useApiClient();
  return {
    queryKey: ['contest-report', contestId] as const,
    enabled,
    queryFn: async ({ signal }: { signal: AbortSignal }) => {
      const { data, error } = await apiClient.GET('/contests/{id}/report', {
        params: { path: { id: contestId } },
        signal,
      });
      if (error) throw error;
      return data;
    },
  };
}

/** The contest's post-contest report. */
export function useContestReport(contestId: number, enabled: boolean) {
  return useQuery(useReportQuery(contestId, enabled));
}

/** How often the overview reads the report while the contest runs. */
const LIVE_REPORT_MS = 30_000;

/**
 * How many tried and solved each problem so far, by problem id: the
 * report's numbers, followed while the contest runs.
 */
export function useProblemNumbers(
  contestId: number,
  enabled: boolean,
): ReadonlyMap<number, ReportProblem> | undefined {
  const { data } = useLiveQuery({
    ...useReportQuery(contestId, enabled),
    pace: (report) => report?.phase !== 'ended' && LIVE_REPORT_MS,
    live: {
      channel: contestChannel(contestId),
      topics: 'submissions',
      minIntervalMs: LIVE_REPORT_MS,
    },
  });
  return data && new Map(data.problems.map((p) => [p.problem_id, p]));
}
