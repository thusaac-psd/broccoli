import {
  ChevronLeft,
  ChevronRight,
  ChevronsLeft,
  ChevronsRight,
} from 'lucide-react';
import type { ReactNode } from 'react';

import { useTranslation } from '@/i18n';
import { Button } from '@/ui/button';
import { cn } from '@/utils';

/**
 * The page switch under every paged list and table: what is showing on the
 * left, then first, previous, the page number, next and last on the right.
 * First and last appear only when the list can jump there (a cursor-paged
 * list cannot).
 */
export function Pager({
  summary,
  page,
  pageCount,
  canPrevious,
  canNext,
  onPrevious,
  onNext,
  onFirst,
  onLast,
  className,
}: {
  /** What is showing, such as "21–40 of 112". */
  summary?: ReactNode;
  /** The current page, from 1; `null` when it is not known. */
  page: number | null;
  /** How many pages there are, when known. */
  pageCount?: number | null;
  canPrevious: boolean;
  canNext: boolean;
  onPrevious: () => void;
  onNext: () => void;
  onFirst?: () => void;
  onLast?: () => void;
  className?: string;
}) {
  const { t } = useTranslation();
  return (
    <nav
      aria-label={t('list.pagination')}
      className={cn('flex min-h-9 items-center gap-2 px-3 py-1', className)}
    >
      <span
        className="min-w-0 truncate text-xs tabular-nums text-muted-foreground"
        aria-live="polite"
      >
        {summary}
      </span>
      <div className="ml-auto flex shrink-0 items-center gap-0.5">
        {onFirst && (
          <Button
            type="button"
            aria-label={t('table.firstPage')}
            variant="ghost"
            size="icon"
            className="h-7 w-7"
            onClick={onFirst}
            disabled={!canPrevious}
          >
            <ChevronsLeft className="h-3.5 w-3.5" />
          </Button>
        )}
        <Button
          type="button"
          aria-label={t('table.previousPage')}
          variant="ghost"
          size="icon"
          className="h-7 w-7"
          onClick={onPrevious}
          disabled={!canPrevious}
        >
          <ChevronLeft className="h-3.5 w-3.5" />
        </Button>
        <span className="px-1.5 text-xs tabular-nums text-muted-foreground">
          {page == null
            ? '…'
            : pageCount != null
              ? `${page} / ${Math.max(pageCount, 1)}`
              : page}
        </span>
        <Button
          type="button"
          aria-label={t('table.nextPage')}
          variant="ghost"
          size="icon"
          className="h-7 w-7"
          onClick={onNext}
          disabled={!canNext}
        >
          <ChevronRight className="h-3.5 w-3.5" />
        </Button>
        {onLast && (
          <Button
            type="button"
            aria-label={t('table.lastPage')}
            variant="ghost"
            size="icon"
            className="h-7 w-7"
            onClick={onLast}
            disabled={!canNext}
          >
            <ChevronsRight className="h-3.5 w-3.5" />
          </Button>
        )}
      </div>
    </nav>
  );
}
