import { X } from 'lucide-react';
import type { ReactNode } from 'react';

import { useTranslation } from '@/i18n';
import { Button } from '@/ui/button';

/**
 * A list's filters in one row (`FilterDropdown`s, pickers, a search box),
 * with a way to clear them all while any is set. On a phone each control
 * takes a full row, so the bar reads as one even column.
 */
export function FilterBar({
  active,
  onClear,
  children,
  className,
}: {
  /** Some filter is set. */
  active: boolean;
  onClear: () => void;
  children: ReactNode;
  className?: string;
}) {
  const { t } = useTranslation();
  return (
    <div
      role="group"
      aria-label={t('filters.region')}
      className={`flex flex-wrap items-center gap-2 max-sm:[&>*]:w-full ${className ?? ''}`}
    >
      {children}
      {active && (
        <Button variant="ghost" size="sm" className="h-9" onClick={onClear}>
          <X className="mr-1 h-4 w-4" />
          {t('filters.clear')}
        </Button>
      )}
    </div>
  );
}
