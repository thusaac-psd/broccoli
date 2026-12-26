import { serverNow, useApiClient } from '@broccoli/web-sdk/api';
import type { Contest } from '@broccoli/web-sdk/contest';
import { useLiveQuery } from '@broccoli/web-sdk/live';

import { attendanceExpected } from '@/features/contest/utils/attendance';

const ATTENDANCE_POLL_MS = 30_000;

/**
 * Who has not signed in to `contest`, while contestants are expected at
 * their seats (`attendanceExpected`).
 */
export function useContestAttendance(contest: Contest | undefined) {
  const apiClient = useApiClient();
  const contestId = contest?.id ?? NaN;
  const query = useLiveQuery({
    queryKey: ['contest-attendance', contestId],
    enabled: !!contest,
    queryFn: async ({ signal }) => {
      if (!contest || !attendanceExpected(contest, serverNow())) return null;
      const { data, error } = await apiClient.GET('/contests/{id}/attendance', {
        params: { path: { id: contestId } },
        signal,
      });
      if (error) throw error;
      return data;
    },
    pace: ATTENDANCE_POLL_MS,
    live: { pollOnly: 'a sign-in is not an event of the contest' },
  });
  return query;
}
