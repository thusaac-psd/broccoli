import { contestChannel, useLiveTopic } from '@broccoli/web-sdk/live';
import { useQueryClient } from '@tanstack/react-query';

import { contestQueryKey } from '../hooks/use-contest-info';

/**
 * Reads contest `contestId` and its problem list again whenever the
 * contest changes (an edit, a problem added or removed), on every page of
 * the contest. Mounted once, by the contest layout. Renders nothing.
 */
export function ContestLiveRefresh({ contestId }: { contestId: number }) {
  const queryClient = useQueryClient();
  useLiveTopic(contestChannel(contestId), 'contest', () => {
    void queryClient.invalidateQueries({
      queryKey: contestQueryKey(contestId),
    });
    void queryClient.invalidateQueries({
      queryKey: ['contest-problems', contestId],
    });
  });
  return null;
}
