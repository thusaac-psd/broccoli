import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import type { Contest, ContestWindowInputs } from '@broccoli/web-sdk/contest';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { useQuery } from '@tanstack/react-query';

/**
 * The viewer's own window in `contest` when they start late, else `null`.
 * Asked for only when someone in the contest starts late (its `closes_at`
 * is past its `ends_at`), so a contest where everyone starts together costs
 * no request. Asked again whenever the contest's timeline moves or the
 * contest changes: setting an offset touches the contest's `updated_at`,
 * and the contest's live event refreshes the contest
 * (`ContestLiveRefresh`), so the viewer's own window, countdown and
 * Submit/Run gate follow an offset change at once.
 */
export function useMyContestWindow(
  contest: Contest | undefined,
): ContestWindowInputs | null {
  const apiClient = useApiClient();
  const { user } = useAuth();
  const someoneStartsLate =
    !!contest &&
    !!contest.timeline.closes_at &&
    contest.timeline.closes_at !== contest.timeline.ends_at;
  const enabled =
    someoneStartsLate && !!user && !user.permissions.includes(CONTEST_MANAGE);
  const { data } = useQuery({
    queryKey: [
      'contest-my-info',
      contest?.id,
      contest?.timeline.ends_at,
      contest?.timeline.closes_at,
      contest?.timeline.paused_since,
      contest?.updated_at,
    ],
    enabled,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/contests/{id}/me', {
        params: { path: { id: contest!.id } },
      });
      if (error) throw error;
      return data;
    },
  });
  if (!enabled || !data || data.start_offset_seconds === 0) return null;
  return data.window ?? null;
}
