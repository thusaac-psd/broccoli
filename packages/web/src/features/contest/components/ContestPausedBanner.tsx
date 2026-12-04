import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Timestamp } from '@broccoli/web-sdk/ui';
import { Pause } from 'lucide-react';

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
