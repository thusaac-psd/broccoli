import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import { ChevronLeft, ChevronRight } from 'lucide-react';

/**
 * The page switch under a list pane: which rows are showing out of how
 * many, and previous and next. Narrow enough for a sidebar list.
 */
export function ListPager({
  page,
  pageSize,
  total,
  onPageChange,
}: {
  page: number;
  pageSize: number;
  total: number;
  onPageChange: (page: number) => void;
}) {
  const { t } = useTranslation();
  const pages = Math.ceil(total / pageSize);
  if (pages <= 1) return null;
  return (
    <nav
      aria-label={t('list.pagination')}
      className="flex shrink-0 items-center gap-2 border-t px-3 py-1.5"
    >
      <span
        className="text-xs tabular-nums text-muted-foreground"
        aria-live="polite"
      >
        {t('list.range', {
          start: page * pageSize + 1,
          end: Math.min((page + 1) * pageSize, total),
          total,
        })}
      </span>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        className="ml-auto h-7 w-7 p-0"
        aria-label={t('list.previous')}
        disabled={page === 0}
        onClick={() => onPageChange(page - 1)}
      >
        <ChevronLeft className="h-4 w-4" />
      </Button>
      <span className="text-xs tabular-nums text-muted-foreground">
        {page + 1} / {pages}
      </span>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        className="h-7 w-7 p-0"
        aria-label={t('list.next')}
        disabled={page >= pages - 1}
        onClick={() => onPageChange(page + 1)}
      >
        <ChevronRight className="h-4 w-4" />
      </Button>
    </nav>
  );
}
