import { X } from 'lucide-react';
import type { ReactNode } from 'react';

import { useTranslation } from '@/i18n';
import { Button } from '@/ui/button';

/**
 * What is selected for a bulk action, and the actions on it: shown while
 * anything is selected. When a whole page is selected and more rows match
 * the list's filters, it offers to take every match
 * (`onSelectAllMatching`).
 */
export function BulkActionBar({
  selectedCount,
  matchingCount,
  allMatching = false,
  onSelectAllMatching,
  onClear,
  children,
}: {
  /** How many rows are selected. */
  selectedCount: number;
  /** How many rows the list's filters match, when known. */
  matchingCount?: number;
  /** Every match is selected, not only the rows picked. */
  allMatching?: boolean;
  /** Offered when more rows match than are selected. */
  onSelectAllMatching?: () => void;
  onClear: () => void;
  /** The actions on the selection. */
  children: ReactNode;
}) {
  const { t } = useTranslation();
  if (selectedCount === 0 && !allMatching) return null;
  const count = allMatching ? (matchingCount ?? selectedCount) : selectedCount;
  return (
    <div
      role="region"
      aria-label={t('bulk.region')}
      className="flex flex-wrap items-center gap-2 rounded-md border border-primary/30 bg-primary/5 px-3 py-2 text-sm"
    >
      <span className="font-medium tabular-nums">
        {allMatching
          ? t('bulk.allMatchingSelected', { count })
          : t('bulk.selected', { count })}
      </span>
      {!allMatching &&
        onSelectAllMatching &&
        matchingCount !== undefined &&
        matchingCount > selectedCount && (
          <Button
            variant="link"
            className="h-8 px-1"
            onClick={onSelectAllMatching}
          >
            {t('bulk.selectAllMatching', { count: matchingCount })}
          </Button>
        )}
      <Button variant="ghost" className="h-8 gap-1" onClick={onClear}>
        <X className="h-3.5 w-3.5" />
        {t('bulk.clear')}
      </Button>
      <div className="ml-auto flex flex-wrap items-center gap-2">
        {children}
      </div>
    </div>
  );
}
