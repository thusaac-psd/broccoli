import { useApiClient } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useQuery } from '@tanstack/react-query';
import { useCallback, useMemo } from 'react';

/** Every participant of a contest, for the staff who write to them. */
export function useContestParticipants(contestId: number) {
  const apiClient = useApiClient();
  return useQuery({
    queryKey: ['contest-participants', contestId],
    queryFn: async () => {
      const { data, error } = await apiClient.GET(
        '/contests/{id}/participants',
        { params: { path: { id: contestId } } },
      );
      if (error) throw error;
      return data;
    },
  });
}

/** How a participant's room and seat read together, or undefined for neither. */
export function usePlaceText() {
  const { t } = useTranslation();
  return useCallback(
    (p: { room?: string | null; seat?: string | null }) => {
      if (p.room && p.seat) {
        return t('clarification.place', { room: p.room, seat: p.seat });
      }
      return p.room || p.seat || undefined;
    },
    [t],
  );
}

/**
 * Where each participant sits, by user id. Undefined until the participants
 * are read, for one with no seat, and for an account that is not one: a
 * judge answers without it.
 */
export function useParticipantPlaces(contestId: number) {
  const { data } = useContestParticipants(contestId);
  const placeText = usePlaceText();
  const places = useMemo(
    () => new Map(data?.map((p) => [p.user_id, placeText(p)])),
    [data, placeText],
  );
  return (userId: number | null | undefined) =>
    userId == null ? undefined : places.get(userId);
}
