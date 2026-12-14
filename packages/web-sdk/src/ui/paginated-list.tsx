import { Fragment, type ReactNode, useEffect, useState } from 'react';

import { useTranslation } from '@/i18n';
import { pageOutOfRange } from '@/ui/page-range';
import { Pager } from '@/ui/pager';

/** Render one page of a local or server-paged list, retaining original indices. */
export function PaginatedList<T>({
  items,
  pageSize = 20,
  children,
  onPageChange,
  pagination,
  loading = false,
}: {
  items: readonly T[];
  pageSize?: number;
  children: (items: readonly T[], offset: number) => ReactNode;
  onPageChange?: (page: number) => void;
  pagination?: {
    page: number;
    per_page: number;
    total: number;
    total_pages: number;
  } | null;
  loading?: boolean;
}) {
  const { t } = useTranslation();
  const [requestedPage, setPage] = useState(0);
  const size = pagination?.per_page ?? Math.max(1, Math.floor(pageSize));
  const total = pagination?.total ?? items.length;
  const pageCount = Math.max(1, Math.ceil(total / size));
  const page = pagination
    ? pagination.page - 1
    : Math.min(requestedPage, pageCount - 1);
  const offset = page * size;

  // A server page left past the end, after the list shrank under it, moves
  // to the last page that exists.
  const outOfRange = pagination ? pageOutOfRange(pagination) : null;
  useEffect(() => {
    if (outOfRange !== null) onPageChange?.(outOfRange);
  }, [outOfRange, onPageChange]);

  function changePage(next: number) {
    setPage(next);
    onPageChange?.(next + 1);
  }

  return (
    <div className="space-y-2">
      <Fragment key={page}>
        {children(
          pagination ? items : items.slice(offset, offset + size),
          offset,
        )}
      </Fragment>
      {pageCount > 1 && (
        <Pager
          className="px-0"
          summary={t('list.range', {
            start: offset + 1,
            end: Math.min(offset + size, total),
            total,
          })}
          page={page + 1}
          pageCount={pageCount}
          canPrevious={!loading && page > 0}
          canNext={!loading && page < pageCount - 1}
          onPrevious={() => changePage(page - 1)}
          onNext={() => changePage(page + 1)}
        />
      )}
    </div>
  );
}
