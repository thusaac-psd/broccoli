import { useIdentifierLabel, useTranslation } from '@broccoli/web-sdk/i18n';
import { DataTable, type DataTableColumn } from '@broccoli/web-sdk/ui';
import { useMemo } from 'react';

import { fetchQueues } from '@/features/system/api/fetch-system-lists';
import type { QueueInfo } from '@/features/system/types';

const POLL_MS = 5000;
/** Replies waiting here mean the servers fall behind the workers. */
const RESULT_QUEUE_HINT = 'result';

/** The message queue streams and their depths, a page at a time. */
export function QueuesTable() {
  const { t } = useTranslation();
  const label = useIdentifierLabel();
  const columns = useMemo<DataTableColumn<QueueInfo>[]>(
    () => [
      {
        id: 'name',
        header: t('system.queues.name'),
        cell: ({ row: { original: q } }) => (
          <span className="break-all font-mono text-xs">{q.name}</span>
        ),
      },
      {
        id: 'breakdown',
        header: t('system.queues.breakdown'),
        cell: ({ row: { original: q } }) => (
          <div className="flex flex-wrap gap-x-3 gap-y-0.5 text-xs text-muted-foreground">
            {Object.entries(q.breakdown).map(([state, count]) => (
              <span key={state} className="tabular-nums">
                {label('queueState', state)}: {count}
              </span>
            ))}
          </div>
        ),
      },
      {
        id: 'depth',
        header: t('system.queues.depth'),
        cell: ({ row: { original: q } }) => (
          <span
            className={`font-semibold tabular-nums ${
              q.depth === 0
                ? 'text-muted-foreground'
                : q.name.toLowerCase().includes(RESULT_QUEUE_HINT)
                  ? 'text-destructive'
                  : ''
            }`}
          >
            {q.depth}
          </span>
        ),
      },
    ],
    [label, t],
  );
  return (
    <DataTable
      columns={columns}
      queryKey={['system', 'queues']}
      fetchFn={fetchQueues}
      searchable
      searchPlaceholder={t('system.queues.search')}
      defaultPerPage={20}
      poll={{
        everyMs: POLL_MS,
        live: {
          pollOnly:
            'queue depths move as workers take and finish work, which no event names',
        },
      }}
      emptyMessage={t('system.queues.empty')}
    />
  );
}
