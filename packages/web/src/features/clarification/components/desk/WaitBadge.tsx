import { useServerNow } from '@broccoli/web-sdk/api';
import type { Clarification } from '@broccoli/web-sdk/clarification';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { cn } from '@broccoli/web-sdk/utils';
import { Clock } from 'lucide-react';

import { minutesSince, waitingSince, waitLevel } from '../../queue';

const LEVEL_CLASS = {
  fresh: 'text-muted-foreground',
  aging: 'text-amber-700 dark:text-amber-400',
  overdue: 'text-red-600 dark:text-red-400 font-semibold',
} as const;

/** How long the asker has waited for a judge, colored as it grows urgent. */
export function WaitBadge({
  clarification,
  className,
}: {
  clarification: Clarification;
  className?: string;
}) {
  const { t } = useTranslation();
  const now = useServerNow(30_000);
  const minutes = minutesSince(waitingSince(clarification), now);
  const label =
    minutes < 1
      ? t('clarification.desk.waitedNow')
      : minutes < 60
        ? t('clarification.desk.waitedMinutes', { count: minutes })
        : t('clarification.desk.waitedHours', {
            count: Math.floor(minutes / 60),
          });
  return (
    <span
      className={cn(
        'inline-flex shrink-0 items-center gap-1 text-xs tabular-nums',
        LEVEL_CLASS[waitLevel(minutes)],
        className,
      )}
      title={t('clarification.desk.waitedTitle')}
    >
      <Clock className="h-3 w-3" />
      {label}
    </span>
  );
}
