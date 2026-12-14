import { useTranslation } from '@broccoli/web-sdk/i18n';
import { cn } from '@broccoli/web-sdk/utils';

import { type RunLook, runLook } from '../cells.ts';
import type { FeedRun } from '../feed/types.ts';

/** How a run's verdict reads on the console: coloured text, no fill. */
const VERDICT: Record<RunLook['kind'], string> = {
  first: 'text-emerald-600 dark:text-emerald-400 font-semibold',
  ok: 'text-emerald-600 dark:text-emerald-400',
  part: 'text-amber-600 dark:text-amber-400',
  no: 'text-red-600 dark:text-red-400',
  wait: 'text-muted-foreground',
  judging: 'text-sky-600 dark:text-sky-400',
};

/**
 * A run's verdict as the overlays read it (`runLook`): a run the board
 * holds back says only that it was submitted, a scored run its points.
 */
export function RunVerdict({
  run,
  heldBack,
  className,
}: {
  run: FeedRun;
  heldBack: boolean;
  className?: string;
}) {
  const { t } = useTranslation();
  const look = runLook(run, heldBack);
  return (
    <span className={cn(VERDICT[look.kind], className)}>
      {look.score !== undefined
        ? t('studio.screen.run.scored', { score: look.score })
        : t(`studio.screen.run.${look.says}`)}
    </span>
  );
}
