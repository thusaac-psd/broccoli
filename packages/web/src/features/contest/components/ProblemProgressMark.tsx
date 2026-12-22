import { useTranslation } from '@broccoli/web-sdk/i18n';
import type { ProblemProgress } from '@broccoli/web-sdk/submission';
import { cn } from '@broccoli/web-sdk/utils';
import {
  CheckCircle2,
  Clock,
  EyeOff,
  type LucideIcon,
  XCircle,
} from 'lucide-react';

import type { MessageKey } from '@/lib/i18n/catalog';

const MARKS: Record<
  ProblemProgress,
  { icon: LucideIcon; tone: string; label: MessageKey }
> = {
  solved: {
    icon: CheckCircle2,
    tone: 'text-green-700 dark:text-green-400',
    label: 'contests.progress.solved',
  },
  tried: {
    icon: XCircle,
    tone: 'text-red-600 dark:text-red-400',
    label: 'contests.progress.tried',
  },
  judging: {
    icon: Clock,
    tone: 'text-muted-foreground',
    label: 'contests.progress.judging',
  },
  withheld: {
    icon: EyeOff,
    tone: 'text-muted-foreground',
    label: 'submission.resultHidden',
  },
};

/**
 * Where the viewer stands on a problem: an icon with its word beside it on a
 * wide screen, and with the word for screen readers and on hover everywhere
 * else, or always (`iconOnly`).
 */
export function ProblemProgressMark({
  progress,
  iconOnly = false,
}: {
  progress: ProblemProgress;
  iconOnly?: boolean;
}) {
  const { t } = useTranslation();
  const { icon: Icon, tone, label } = MARKS[progress];
  return (
    <span
      className={cn(
        'inline-flex shrink-0 items-center gap-1.5 align-middle',
        tone,
      )}
      title={t(label)}
    >
      <Icon className="size-4" aria-hidden />
      <span className={iconOnly ? 'sr-only' : 'max-xl:sr-only'}>
        {t(label)}
      </span>
    </span>
  );
}
