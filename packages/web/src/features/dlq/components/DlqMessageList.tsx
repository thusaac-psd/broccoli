import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Checkbox,
  TABLE_HEAD_CELL,
  TABLE_HEAD_ROW,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';

import { DlqMessageRow } from '@/features/dlq/components/DlqMessageRow';
import type { DlqListResponse } from '@/features/dlq/types';

interface Props {
  data: DlqListResponse;
  onSelect: (id: number) => void;
  onPageChange: (page: number) => void;
  /** The messages picked for a bulk action. */
  picked: ReadonlySet<number>;
  onTogglePicked: (id: number) => void;
  /** Pick every message of the page, or none when all are picked. */
  onTogglePage: () => void;
}

export function DlqMessageList({
  data,
  onSelect,
  onPageChange,
  picked,
  onTogglePicked,
  onTogglePage,
}: Props) {
  const { t } = useTranslation();
  const { data: messages, pagination } = data;

  if (messages.length === 0) {
    return (
      <p className="rounded-lg border px-3 py-6 text-center text-sm text-muted-foreground">
        {t('dlq.list.empty.title')}
      </p>
    );
  }

  return (
    <div className="space-y-3">
      <div className="overflow-x-auto rounded-lg border bg-card">
        <table className="w-full border-collapse text-sm">
          <thead>
            <tr className={TABLE_HEAD_ROW}>
              <th className={cn(TABLE_HEAD_CELL, 'w-10')}>
                <Checkbox
                  aria-label={t('dlq.bulk.selectPage')}
                  checked={
                    messages.every((m) => picked.has(m.id))
                      ? true
                      : messages.some((m) => picked.has(m.id))
                        ? 'indeterminate'
                        : false
                  }
                  onCheckedChange={onTogglePage}
                  className="align-middle"
                />
              </th>
              <th className={TABLE_HEAD_CELL}>{t('dlq.col.messageId')}</th>
              <th className={TABLE_HEAD_CELL}>{t('dlq.col.type')}</th>
              <th className={TABLE_HEAD_CELL}>{t('dlq.col.error')}</th>
              <th className={cn(TABLE_HEAD_CELL, 'text-center')}>
                {t('dlq.col.retries')}
              </th>
              <th className={TABLE_HEAD_CELL}>{t('dlq.col.failedAt')}</th>
              <th className={TABLE_HEAD_CELL}>{t('dlq.col.status')}</th>
            </tr>
          </thead>
          <tbody>
            {messages.map((m) => (
              <DlqMessageRow
                key={m.id}
                message={m}
                onClick={onSelect}
                selected={picked.has(m.id)}
                onToggle={onTogglePicked}
              />
            ))}
          </tbody>
        </table>
      </div>

      {pagination.total_pages > 1 && (
        <div className="flex items-center justify-between text-sm">
          <span className="text-muted-foreground tabular-nums">
            {t('dlq.list.pageOf', {
              page: pagination.page,
              total: pagination.total_pages,
              count: pagination.total,
            })}
          </span>
          <div className="flex gap-2">
            <Button
              variant="outline"
              size="sm"
              disabled={pagination.page <= 1}
              onClick={() => onPageChange(pagination.page - 1)}
            >
              {t('dlq.list.prev')}
            </Button>
            <Button
              variant="outline"
              size="sm"
              disabled={pagination.page >= pagination.total_pages}
              onClick={() => onPageChange(pagination.page + 1)}
            >
              {t('dlq.list.next')}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}
