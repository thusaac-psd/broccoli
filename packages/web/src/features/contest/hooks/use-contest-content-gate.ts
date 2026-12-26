import { useServerTimeReached } from '@broccoli/web-sdk/api';
import { useAuth, useAuthReady } from '@broccoli/web-sdk/auth';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';

import { useContestInfo } from '@/features/contest/hooks/use-contest-info';
import { useMyContestWindow } from '@/features/contest/hooks/use-my-contest-window';
import { phaseHasStarted } from '@/features/contest/utils/status';

/**
 * Whether the viewer may fetch what a contest shows once it starts (its
 * problems, its attachments). The server serves them only once the contest
 * has started, and to a contestant who starts late only from their own
 * start, unless the viewer manages contests. `ready` says to fetch now;
 * `awaitingStart` says the viewer waits for the start, `awaitingOwnStart`
 * that it is their own, later one.
 */
export function useContestContentGate(contestId: number | null | undefined) {
  const authReady = useAuthReady();
  const { user } = useAuth();
  const { contest } = useContestInfo(contestId ?? NaN);
  const canManage = !!user?.permissions.includes(CONTEST_MANAGE);
  const ownWindow = useMyContestWindow(contest);
  const ownStarted = useServerTimeReached(
    ownWindow ? Date.parse(ownWindow.starts_at) : null,
  );
  const awaitingOwnStart = !canManage && !!ownWindow && !ownStarted;
  const awaitingStart =
    !!contest &&
    !canManage &&
    (!phaseHasStarted(contest.phase) || awaitingOwnStart);
  const ready =
    authReady && !!contest && ownWindow !== undefined && !awaitingStart;

  return { contest, canManage, awaitingStart, awaitingOwnStart, ready };
}
