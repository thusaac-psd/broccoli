import { serverNow, useApiClient } from '@broccoli/web-sdk/api';
import type { Contest } from '@broccoli/web-sdk/contest';
import { useLiveQuery } from '@broccoli/web-sdk/live';

/** Staff look for missing contestants from this long before the start. */
const OPENS_BEFORE_MS = 60 * 60_000;
const ATTENDANCE_POLL_MS = 30_000;

/**
 * Who has not signed in to `contest`, from an hour before it starts until it
 * ends: outside that time nobody is expected at their seat.
 */
export function useContestAttendance(contest: Contest | undefined) {
  const apiClient = useApiClient();
  const contestId = contest?.id ?? NaN;
  const expected = () =>
    !!contest &&
    serverNow() >= Date.parse(contest.start_time) - OPENS_BEFORE_MS &&
    serverNow() < Date.parse(contest.end_time);
  const query = useLiveQuery({
    queryKey: ['contest-attendance', contestId],
    enabled: !!contest,
    queryFn: async ({ signal }) => {
      if (!expected()) return null;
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
