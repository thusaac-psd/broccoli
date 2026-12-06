import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { Timestamp } from '@broccoli/web-sdk/ui';
import { Pause, UserRoundX } from 'lucide-react';

import { useContestInfo } from '@/features/contest/hooks/use-contest-info';

/** One line on every page of a contest while it is paused, with the
 * reason its organizers gave. */
export function ContestPausedBanner({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const { contest } = useContestInfo(contestId);
  const since = contest?.timeline.paused_since;
  if (contest?.phase !== 'running' || !since) return null;
  return (
    <div
      role="status"
      className="flex flex-wrap items-center gap-x-2 gap-y-0.5 border-b border-amber-500/40 bg-amber-500/10 px-4 py-1.5 text-sm text-amber-900 dark:text-amber-200"
    >
      <Pause className="h-3.5 w-3.5 shrink-0" aria-hidden />
      <span className="font-medium">{t('contest.paused.banner')}</span>
      {contest.pause_reason && (
        <span className="min-w-0 break-words">{contest.pause_reason}</span>
      )}
      <span className="shrink-0 text-xs opacity-80">
        <Timestamp value={since} />
      </span>
    </div>
  );
}

/**
 * One line for organizers while a contestant paused alone holds the contest
 * open: it runs, and its results wait, until they are resumed, so a pause
 * left on by mistake shows on every page of the contest.
 */
export function ContestHeldBanner({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const { contest } = useContestInfo(contestId);
  const since = contest?.timeline.held_since;
  if (
    contest?.phase !== 'running' ||
    !since ||
    !user?.permissions.includes(CONTEST_MANAGE)
  )
    return null;
  return (
    <div
      role="status"
      className="flex flex-wrap items-center gap-x-2 gap-y-0.5 border-b border-amber-500/40 bg-amber-500/10 px-4 py-1.5 text-sm text-amber-900 dark:text-amber-200"
    >
      <UserRoundX className="h-3.5 w-3.5 shrink-0" aria-hidden />
      <span className="font-medium">{t('contest.held.banner')}</span>
      <span className="shrink-0 text-xs opacity-80">
        <Timestamp value={since} />
      </span>
    </div>
  );
}
