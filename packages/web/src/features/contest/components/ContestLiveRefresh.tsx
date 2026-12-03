import { useLiveRefresh } from '@broccoli/web-sdk/live';

import { contestQueryKey } from '../hooks/use-contest-info';

/**
 * Reads contest `contestId` and its problem list again whenever the
 * contest changes (an edit, a problem added or removed), on every page of
 * the contest. Mounted once, by the contest layout. Renders nothing.
 */
export function ContestLiveRefresh({ contestId }: { contestId: number }) {
  useLiveRefresh(contestId, 'contest', contestQueryKey(contestId));
  useLiveRefresh(contestId, 'contest', ['contest-problems', contestId]);
  return null;
}
