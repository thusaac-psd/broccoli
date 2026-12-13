import { ListFilter, X } from 'lucide-react';
import { type ReactNode, useState } from 'react';

import { useTranslation } from '@/i18n';
import { Button } from '@/ui/button';
import { cn } from '@/utils';

/**
 * A list's filters in one row (`FilterDropdown`s, pickers), after its search
 * box, with a way to clear them all while any is set. On a phone the search
 * box and a Filters button share one row, and the filters open below it
 * only when asked for, so they never push the list off the screen.
 */
export function FilterBar({
  search,
  active,
  onClear,
  children,
  actions,
  className,
}: {
  /** The search box, always shown. */
  search?: ReactNode;
  /** Some filter is set. */
  active: boolean;
  onClear: () => void;
  /** The filters. */
  children?: ReactNode;
  /** Controls at the end of the row that are not filters. */
  actions?: ReactNode;
  className?: string;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const clear = active && (
    <Button variant="ghost" size="sm" className="h-8" onClick={onClear}>
      <X className="mr-1 h-4 w-4" />
      {t('filters.clear')}
    </Button>
  );
  return (
    <div
      role="group"
      aria-label={t('filters.region')}
      className={cn('flex flex-wrap items-center gap-2', className)}
    >
      {search && (
        <div className="min-w-0 flex-1 sm:max-w-sm sm:flex-initial sm:basis-72">
          {search}
        </div>
      )}
      {children && (
        <Button
          type="button"
          variant="outline"
          className="relative h-8 shrink-0 sm:hidden"
          aria-expanded={open}
          onClick={() => setOpen((o) => !o)}
        >
          <ListFilter className="h-4 w-4" />
          {t('filters.toggle')}
          {active && (
            <span
              aria-hidden
              className="absolute -right-1 -top-1 h-2.5 w-2.5 rounded-full bg-primary"
            />
          )}
        </Button>
      )}
      {children && (
        <div
          className={cn(
            'contents',
            // On a phone the filters are a grid of their own, below the
            // search, and only while open.
            'max-sm:grid max-sm:w-full max-sm:grid-cols-2 max-sm:gap-2 max-sm:[&>*]:w-full max-sm:[&>*]:min-w-0',
            !open && 'max-sm:hidden',
          )}
        >
          {children}
          {clear}
        </div>
      )}
      {!children && clear}
      {actions && (
        <div className="flex flex-wrap items-center gap-2 max-sm:w-full sm:ml-auto">
          {actions}
        </div>
      )}
    </div>
  );
}
