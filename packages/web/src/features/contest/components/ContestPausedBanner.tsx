import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Timestamp } from '@broccoli/web-sdk/ui';
import { Pause } from 'lucide-react';

import { useContestInfo } from '@/features/contest/hooks/use-contest-info';

/** One line on every page of a contest while it is paused. */
export function ContestPausedBanner({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const { contest } = useContestInfo(contestId);
  const since = contest?.timeline.paused_since;
  if (contest?.phase !== 'running' || !since) return null;
  return (
    <div
      role="status"
      className="flex items-center gap-2 border-b border-amber-500/40 bg-amber-500/10 px-4 py-1.5 text-sm text-amber-900 dark:text-amber-200"
    >
      <Pause className="h-3.5 w-3.5 shrink-0" aria-hidden />
      <span className="font-medium">{t('contest.paused.banner')}</span>
      <span className="text-xs opacity-80">
        <Timestamp value={since} />
      </span>
    </div>
  );
}
