import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import type { Contest, ContestWindowInputs } from '@broccoli/web-sdk/contest';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { useQuery } from '@tanstack/react-query';

/**
 * The viewer's own window in `contest` when an organizer has timed them
 * apart from it (a late start, extra time, or a pause of their own), else
 * `null`. Asked for only when someone in the contest is timed apart (its
 * `closes_at` is past its `ends_at`), so a contest where everyone runs
 * together costs no request. Not keyed on `closes_at`: while a contestant
 * is paused alone the server derives it from the current time, so it moves
 * on every read. Asked again whenever the contest's end or pause moves or
 * the contest changes: a time change touches the contest's
 * `updated_at`, and the contest's live event refreshes the contest
 * (`useContestInfo` hears it), so the viewer's own window, countdown and
 * Submit/Run gate follow a change at once. `undefined` while it is being
 * asked for the first time, so a page that reads nothing before the
 * viewer's own start can wait for it.
 */
export function useMyContestWindow(
  contest: Contest | undefined,
): ContestWindowInputs | null | undefined {
  const apiClient = useApiClient();
  const { user } = useAuth();
  const someoneTimedApart =
    !!contest &&
    !!contest.timeline.closes_at &&
    contest.timeline.closes_at !== contest.timeline.ends_at;
  const enabled =
    someoneTimedApart && !!user && !user.permissions.includes(CONTEST_MANAGE);
  const query = useQuery({
    queryKey: [
      'contest-my-info',
      contest?.id,
      contest?.timeline.ends_at,
      contest?.timeline.paused_since,
      contest?.updated_at,
    ],
    enabled,
    // The last window of this contest stands while a new one is asked for,
    // so the countdown and the Submit/Run gate never fall back to the
    // contest's own times for the length of a request.
    placeholderData: (previous, previousQuery) =>
      previousQuery?.queryKey[1] === contest?.id ? previous : undefined,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/contests/{id}/me', {
        params: { path: { id: contest!.id } },
      });
      if (error) throw error;
      return data;
    },
  });
  const state = useQueryState(query);
  // A failed read leaves the viewer on the contest's own time: the server
  // still holds them to theirs, and says so if they act outside it.
  if (state.status === 'loading') return undefined;
  const data =
    state.status === 'data' || state.status === 'empty'
      ? state.data
      : undefined;
  if (!enabled || !data?.window) return null;
  const extraSeconds = data.extra_seconds ?? 0;
  const timedApart =
    data.start_offset_seconds !== 0 ||
    extraSeconds !== 0 ||
    !!data.window.paused_since ||
    Date.parse(data.window.ends_at) !== Date.parse(contest.timeline.ends_at);
  if (!timedApart) return null;
  return { ...data.window, extra_ms: extraSeconds * 1000 };
}
