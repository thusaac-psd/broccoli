import { useTranslation } from '@broccoli/web-sdk/i18n';
import type { SubmissionListPagination } from '@broccoli/web-sdk/submission';
import { Pager } from '@broccoli/web-sdk/ui';

/**
 * Previous/next controls for a cursor-paged submission list. The server
 * withholds the total when a visibility plugin may hide matching
 * submissions; the pager then shows the page number alone and follows
 * `has_more`. `page` is `null` when the page number is unknown (a deep link
 * to a later page).
 */
export function SubmissionListPager({
  pagination,
  page,
  hasPrevious,
  onNext,
  onPrevious,
}: {
  pagination: SubmissionListPagination | undefined;
  page: number | null;
  hasPrevious: boolean;
  onNext: (cursor: string) => void;
  onPrevious: () => void;
}) {
  const { t } = useTranslation();
  if (!pagination) return null;
  const {
    per_page: perPage,
    total,
    total_pages: totalPages,
    next_cursor: nextCursor,
  } = pagination;
  if (!hasPrevious && !nextCursor) return null;

  return (
    <Pager
      className="px-0"
      summary={
        total != null && page != null
          ? t('list.range', {
              start: (page - 1) * perPage + 1,
              end: Math.min(page * perPage, total),
              total,
            })
          : null
      }
      page={page}
      pageCount={totalPages}
      canPrevious={hasPrevious}
      canNext={!!nextCursor}
      onPrevious={onPrevious}
      onNext={() => nextCursor && onNext(nextCursor)}
    />
  );
}
