import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';

import type { components } from '@/api/schema';
import { useApiClient } from '@/api/use-api-client';
import { useAuth } from '@/auth/use-auth';
import { CONTEST_MANAGE } from '@/permissions';

/** A contestant's standing disqualification, as the host keeps it. */
export type ParticipantDisqualification =
  components['schemas']['ParticipantDisqualification'];

/** One contestant's disqualification state. */
export type DisqualificationStatus =
  components['schemas']['DisqualificationStatus'];

/** The longest reason the host keeps, in characters. */
export const DISQUALIFICATION_REASON_MAX = 500;

/**
 * The query key of every disqualification read of `contestId`; a change
 * refreshes them all, and the contest's participant lists too.
 */
export const disqualificationKeys = {
  all: (contestId: number) => ['contest-disqualification', contestId] as const,
  one: (contestId: number, userId: number) =>
    ['contest-disqualification', contestId, userId] as const,
};

/**
 * Whether the signed-in user may disqualify contestants: organizers
 * (`contest:manage`).
 */
export function useCanDisqualify(): boolean {
  return useAuth().user?.permissions.includes(CONTEST_MANAGE) ?? false;
}

/**
 * One contestant's disqualification state in `contestId`, for organizers:
 * `data.disqualification` is set while they are disqualified.
 */
export function useParticipantDisqualification(
  contestId: number,
  userId: number | null,
) {
  const api = useApiClient();
  const allowed = useCanDisqualify();
  return useQuery({
    queryKey: disqualificationKeys.one(contestId, userId ?? 0),
    enabled: allowed && userId !== null,
    queryFn: async ({ signal }) => {
      const { data, error } = await api.GET(
        '/contests/{id}/participants/{user_id}/disqualification',
        {
          params: { path: { id: contestId, user_id: userId! } },
          signal,
        },
      );
      if (error) throw error;
      return data;
    },
  });
}

/**
 * Disqualifies or reinstates contestants of `contestId`. Resolves to the
 * contestants as the change left them; contestants already in the state
 * asked for are left as they are. Every open read of the contest's
 * disqualifications and participants refreshes.
 */
export function useSetDisqualification(contestId: number) {
  const api = useApiClient();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (change: {
      userIds: number[];
      disqualified: boolean;
      reason: string;
    }) => {
      const { data, error } = await api.POST(
        '/contests/{id}/participants/disqualification',
        {
          params: { path: { id: contestId } },
          body: {
            user_ids: change.userIds,
            disqualified: change.disqualified,
            reason: change.reason,
          },
        },
      );
      if (error) throw error;
      return data;
    },
    onSettled: () => {
      void queryClient.invalidateQueries({
        queryKey: disqualificationKeys.all(contestId),
      });
      void queryClient.invalidateQueries({
        queryKey: ['contest-participants', contestId],
      });
    },
  });
}
