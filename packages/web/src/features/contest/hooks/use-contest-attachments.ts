import { useApiClient } from '@broccoli/web-sdk/api';
import { useQuery } from '@tanstack/react-query';

import {
  contestAttachmentsQueryKey,
  fetchContestAttachments,
} from '@/features/contest/api/contest-attachments';
import { useContestContentGate } from '@/features/contest/hooks/use-contest-content-gate';

/**
 * The files attached to contest `contestId` as a whole. Fetched under the
 * same gate as its problems: once the contest is open to this viewer, from
 * the start for contestants and at any time for organizers.
 */
export function useContestAttachments(contestId: number) {
  const apiClient = useApiClient();
  const { canManage, awaitingStart, ready } = useContestContentGate(contestId);

  const query = useQuery({
    queryKey: contestAttachmentsQueryKey(contestId),
    enabled: ready,
    queryFn: () => fetchContestAttachments(apiClient, contestId),
  });

  return { ...query, canManage, awaitingStart };
}
