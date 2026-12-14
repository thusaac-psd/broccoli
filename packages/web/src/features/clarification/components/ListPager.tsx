import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Pager } from '@broccoli/web-sdk/ui';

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
    <Pager
      className="shrink-0 border-t"
      summary={t('list.range', {
        start: page * pageSize + 1,
        end: Math.min((page + 1) * pageSize, total),
        total,
      })}
      page={page + 1}
      pageCount={pages}
      canPrevious={page > 0}
      canNext={page < pages - 1}
      onPrevious={() => onPageChange(page - 1)}
      onNext={() => onPageChange(page + 1)}
    />
  );
}
