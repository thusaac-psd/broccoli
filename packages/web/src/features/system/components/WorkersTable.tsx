import { serverNow } from '@broccoli/web-sdk/api';
import {
  type I18nContextValue,
  useFormat,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
import { Badge, DataTable, type DataTableColumn } from '@broccoli/web-sdk/ui';
import { AlertTriangle, CircleDot } from 'lucide-react';
import { useMemo } from 'react';

import { fetchWorkers } from '@/features/system/api/fetch-system-lists';
import type { WorkerInfo } from '@/features/system/types';

const POLL_MS = 5000;

function uptime(startedAt: string, t: I18nContextValue['t']) {
  const seconds = Math.max(
    0,
    Math.floor((serverNow() - Date.parse(startedAt)) / 1000),
  );
  if (seconds < 60) return t('system.worker.secondsUptime', { count: seconds });
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return t('system.worker.minutesUptime', { count: minutes });
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return t('system.worker.hoursUptime', { count: hours });
  return t('system.worker.daysUptime', { count: Math.floor(hours / 24) });
}

function WorkerStatus({
  worker,
  stale,
}: {
  worker: WorkerInfo;
  stale: boolean;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const badge = stale ? (
    <Badge
      variant="outline"
      className="gap-1 border-amber-500/40 text-amber-600"
    >
      <CircleDot className="h-3 w-3" />
      {t('system.worker.stale')}
    </Badge>
  ) : worker.accepting_work ? (
    <Badge variant="outline" className="gap-1 border-emerald-500/40">
      <CircleDot className="h-3 w-3 text-emerald-500" />
      {t('system.worker.online')}
    </Badge>
  ) : (
    <Badge
      variant="outline"
      className="gap-1 border-destructive/40 text-destructive"
    >
      <CircleDot className="h-3 w-3" />
      {t('system.worker.notAccepting')}
    </Badge>
  );
  return (
    <div className="space-y-1">
      {badge}
      {worker.missing_platform_tools.length > 0 && (
        <p className="flex items-start gap-1 text-xs text-destructive">
          <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" />
          {t('system.worker.missingTools', {
            tools: format.list(worker.missing_platform_tools),
          })}
        </p>
      )}
    </div>
  );
}

function useWorkerColumns(stale: boolean): DataTableColumn<WorkerInfo>[] {
  const { t } = useTranslation();
  const format = useFormat();
  return useMemo(
    () => [
      {
        id: 'worker',
        header: t('system.workers.worker'),
        cell: ({ row: { original: w } }) => (
          <div className="min-w-0">
            <div className="truncate font-mono text-sm font-medium">{w.id}</div>
            <div
              className="truncate text-xs text-muted-foreground"
              title={format.list(w.ip_addresses ?? [])}
            >
              {[w.hostname, ...(w.ip_addresses ?? []).slice(0, 1)]
                .filter(Boolean)
                .join(' · ')}
            </div>
          </div>
        ),
      },
      {
        id: 'status',
        header: t('system.workers.status'),
        cell: ({ row }) => <WorkerStatus worker={row.original} stale={stale} />,
      },
      {
        id: 'in_flight',
        header: t('system.worker.inFlight'),
        cell: ({ row: { original: w } }) => (
          <span className="tabular-nums">
            {w.in_flight}
            {w.max_concurrency ? ` / ${w.max_concurrency}` : ''}
          </span>
        ),
      },
      {
        id: 'runtime',
        header: t('system.workers.runtime'),
        cell: ({ row: { original: w } }) => (
          <div className="text-xs">
            <div>
              {w.sandbox_backend} · {w.version}
            </div>
            <div className="text-muted-foreground">
              {[
                [w.os, w.arch].filter(Boolean).join('/'),
                w.cpu_count
                  ? t('system.worker.cpus', { count: w.cpu_count })
                  : null,
              ]
                .filter(Boolean)
                .join(' · ')}
            </div>
          </div>
        ),
      },
      {
        id: 'seen',
        header: t('system.workers.lastSeen'),
        cell: ({ row: { original: w } }) => (
          <div className="text-xs tabular-nums">
            <div>{format.relativeSeconds(-w.seconds_since_last_seen)}</div>
            <div className="text-muted-foreground">
              {t('system.worker.uptime', { time: uptime(w.started_at, t) })}
            </div>
          </div>
        ),
      },
    ],
    [format, stale, t],
  );
}

/** The live workers, a page at a time, found by id, host, IP or version. */
export function WorkersTable({ stale }: { stale: boolean }) {
  const { t } = useTranslation();
  const columns = useWorkerColumns(stale);
  return (
    <DataTable
      columns={columns}
      queryKey={['system', 'workers']}
      fetchFn={fetchWorkers}
      searchable
      searchPlaceholder={t('system.workers.search')}
      defaultPerPage={20}
      pollEveryMs={POLL_MS}
      emptyMessage={t('system.workers.empty.title')}
    />
  );
}
