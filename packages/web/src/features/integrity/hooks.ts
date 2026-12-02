import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth, useAuthReady } from '@broccoli/web-sdk/auth';
import { CONTEST_REVIEW_ACTIVITY } from '@broccoli/web-sdk/permissions';
import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { useEffect, useState } from 'react';

export type ActivityScope = 'contest' | 'all';

/** Whether the viewer may review contestants' activity. */
export function useCanReviewActivity(): boolean {
  const { user } = useAuth();
  return !!user?.permissions.includes(CONTEST_REVIEW_ACTIVITY);
}

export const integrityKeys = {
  review: (contestId: number) => ['integrity', contestId, 'review'] as const,
  contestant: (contestId: number, userId: number, scope: ActivityScope) =>
    ['integrity', contestId, 'contestant', userId, scope] as const,
  search: (contestId: number, q: string) =>
    ['integrity', contestId, 'search', q] as const,
};

/** The contest's review: who has leads and which addresses were shared. */
export function useActivityReview(contestId: number) {
  const apiClient = useApiClient();
  const authReady = useAuthReady();
  const allowed = useCanReviewActivity();
  return useQuery({
    queryKey: integrityKeys.review(contestId),
    enabled: authReady && allowed && Number.isFinite(contestId),
    queryFn: async ({ signal }) => {
      const { data, error } = await apiClient.GET('/contests/{id}/activity', {
        params: { path: { id: contestId } },
        signal,
      });
      if (error) throw error;
      return data;
    },
  });
}

/** One contestant's activity in the contest; disabled while `userId` is null. */
export function useContestantActivity(
  contestId: number,
  userId: number | null,
  scope: ActivityScope,
) {
  const apiClient = useApiClient();
  const authReady = useAuthReady();
  const allowed = useCanReviewActivity();
  return useQuery({
    queryKey: integrityKeys.contestant(contestId, userId ?? 0, scope),
    enabled:
      authReady && allowed && Number.isFinite(contestId) && userId !== null,
    placeholderData: keepPreviousData,
    queryFn: async ({ signal }) => {
      const { data, error } = await apiClient.GET(
        '/contests/{id}/activity/{user_id}',
        {
          params: {
            path: { id: contestId, user_id: userId ?? 0 },
            query: { scope },
          },
          signal,
        },
      );
      if (error) throw error;
      return data;
    },
  });
}

/** `value`, once it has stayed the same for `delayMs`. */
function useDebounced<T>(value: T, delayMs: number): T {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), delayMs);
    return () => clearTimeout(timer);
  }, [value, delayMs]);
  return settled;
}

/** Participants whose name contains `text`, as the reviewer types. */
export function useParticipantSearch(contestId: number, text: string) {
  const apiClient = useApiClient();
  const authReady = useAuthReady();
  const allowed = useCanReviewActivity();
  const q = useDebounced(text.trim(), 150);
  return useQuery({
    queryKey: integrityKeys.search(contestId, q),
    enabled: authReady && allowed && q.length > 0,
    placeholderData: keepPreviousData,
    staleTime: 30_000,
    queryFn: async ({ signal }) => {
      const { data, error } = await apiClient.GET(
        '/contests/{id}/activity/search',
        { params: { path: { id: contestId }, query: { q } }, signal },
      );
      if (error) throw error;
      return data;
    },
  });
}
