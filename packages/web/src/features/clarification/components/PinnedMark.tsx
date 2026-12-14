import type { Clarification } from '@broccoli/web-sdk/clarification';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Badge } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { Pin } from 'lucide-react';

/**
 * Marks an announcement staff pinned on top of the Q&A: a badge in a
 * thread's header, a small inline mark in a compact list row. Renders
 * nothing for a thread that is not pinned.
 */
export function PinnedMark({
  clarification,
  compact = false,
  className,
}: {
  clarification: Pick<Clarification, 'pinned_at'>;
  compact?: boolean;
  className?: string;
}) {
  const { t } = useTranslation();
  if (clarification.pinned_at == null) return null;
  if (compact) {
    return (
      <span
        className={cn(
          'inline-flex shrink-0 items-center gap-0.5 whitespace-nowrap text-xs font-medium text-blue-700 dark:text-blue-300',
          className,
        )}
      >
        <Pin className="h-3 w-3" />
        {t('clarification.pin.badge')}
      </span>
    );
  }
  return (
    <Badge
      variant="outline"
      className={cn(
        'shrink-0 gap-1 whitespace-nowrap border-blue-200 text-blue-700 dark:border-blue-800 dark:text-blue-300',
        className,
      )}
    >
      <Pin className="h-3 w-3" />
      {t('clarification.pin.badge')}
    </Badge>
  );
}
