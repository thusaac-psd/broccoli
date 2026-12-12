import { serverNow } from '@broccoli/web-sdk/api';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, TABLE_HEAD_CELL, TABLE_HEAD_ROW } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { Link } from 'react-router';

import type { FleetEntry } from '@/features/system/types';

import { STATE_DOT, STATE_LABEL } from '../fleet-state';

function uptimeSeconds(startedAt: string): number {
  return Math.max(0, Math.floor((serverNow() - Date.parse(startedAt)) / 1000));
}

/**
 * The fleet as one dense table, a row per machine, so an admin scans a lab
 * of sixty machines on one screen: state first, then load, release and
 * address, and what a machine that takes no work lacks right under its name.
 */
export function WorkersTable({
  entries,
  onForget,
  logsHref,
}: {
  entries: readonly FleetEntry[];
  onForget?: (entry: FleetEntry) => void;
  /** Where a live worker's recent log is read; no link without it. */
  logsHref?: (entry: FleetEntry) => string;
}) {
  const { t } = useTranslation();
  const format = useFormat();

  const uptime = (startedAt: string) => {
    const s = uptimeSeconds(startedAt);
    if (s < 60) return t('system.worker.secondsUptime', { count: s });
    const m = Math.floor(s / 60);
    if (m < 60) return t('system.worker.minutesUptime', { count: m });
    const h = Math.floor(m / 60);
    if (h < 24) return t('system.worker.hoursUptime', { count: h });
    return t('system.worker.daysUptime', { count: Math.floor(h / 24) });
  };

  return (
    <div className="overflow-x-auto rounded-lg border bg-card">
      <table className="w-full text-sm">
        <thead>
          <tr className={TABLE_HEAD_ROW}>
            <th className={TABLE_HEAD_CELL}>{t('ops.workers.col.machine')}</th>
            <th className={TABLE_HEAD_CELL}>{t('ops.workers.col.state')}</th>
            <th
              className={cn(TABLE_HEAD_CELL, 'hidden text-right sm:table-cell')}
            >
              {t('ops.workers.col.judging')}
            </th>
            <th className={cn(TABLE_HEAD_CELL, 'hidden md:table-cell')}>
              {t('ops.workers.col.version')}
            </th>
            <th className={cn(TABLE_HEAD_CELL, 'hidden lg:table-cell')}>
              {t('ops.workers.col.uptime')}
            </th>
            <th className={cn(TABLE_HEAD_CELL, 'text-right')}>
              {t('ops.workers.col.heartbeat')}
            </th>
            {(onForget ?? logsHref) && (
              <th className={cn(TABLE_HEAD_CELL, 'w-0')}>
                <span className="sr-only">{t('ops.workers.actions')}</span>
              </th>
            )}
          </tr>
        </thead>
        <tbody className="divide-y">
          {entries.map((entry) => {
            const { live, state } = entry;
            const name = entry.hostname ?? entry.id;
            const sub = [
              entry.hostname ? entry.id : null,
              entry.ip_addresses.join(' · ') || null,
            ]
              .filter(Boolean)
              .join(' · ');
            const missing = live?.missing_platform_tools ?? [];
            return (
              <tr
                key={entry.id}
                className={
                  state === 'offline' || state === 'refusing'
                    ? 'bg-destructive/5'
                    : ''
                }
              >
                <td className="px-3 py-2 align-top">
                  <p
                    className="max-w-36 truncate font-medium sm:max-w-64"
                    title={name}
                  >
                    {name}
                  </p>
                  {sub && (
                    <p
                      className="max-w-36 truncate font-mono text-xs text-muted-foreground sm:max-w-64"
                      title={sub}
                    >
                      {sub}
                    </p>
                  )}
                  {missing.length > 0 && (
                    <p className="mt-0.5 max-w-36 text-xs text-destructive sm:max-w-64">
                      {t('system.worker.missingTools', {
                        tools: format.list(missing),
                      })}
                    </p>
                  )}
                </td>
                <td className="px-3 py-2 align-top sm:whitespace-nowrap">
                  <span className="inline-flex items-center gap-1.5">
                    <span
                      className={`h-2 w-2 shrink-0 rounded-full ${STATE_DOT[state]}`}
                      aria-hidden
                    />
                    {t(STATE_LABEL[state])}
                  </span>
                </td>
                <td className="hidden whitespace-nowrap px-3 py-2 text-right align-top tabular-nums sm:table-cell">
                  {live
                    ? `${live.in_flight}${
                        live.max_concurrency ? ` / ${live.max_concurrency}` : ''
                      }`
                    : '–'}
                </td>
                <td className="hidden whitespace-nowrap px-3 py-2 align-top text-xs text-muted-foreground md:table-cell">
                  {live ? `${live.version} · ${live.sandbox_backend}` : '–'}
                </td>
                <td className="hidden whitespace-nowrap px-3 py-2 align-top text-xs text-muted-foreground lg:table-cell">
                  {live ? uptime(live.started_at) : '–'}
                </td>
                <td className="whitespace-nowrap px-3 py-2 text-right align-top text-xs text-muted-foreground tabular-nums">
                  {format.relativeSeconds(-entry.seconds_since_last_seen)}
                </td>
                {(onForget ?? logsHref) && (
                  <td className="whitespace-nowrap px-3 py-1 text-right align-top">
                    {logsHref && live && (
                      <Button variant="ghost" size="sm" asChild>
                        <Link
                          to={logsHref(entry)}
                          aria-label={t('ops.workers.logsFor', {
                            worker: name,
                          })}
                        >
                          {t('ops.workers.logs')}
                        </Link>
                      </Button>
                    )}
                    {onForget && state === 'offline' && (
                      <Button
                        variant="ghost"
                        size="sm"
                        aria-label={t('ops.workers.forgetTitle', {
                          worker: name,
                        })}
                        onClick={() => onForget(entry)}
                      >
                        {t('ops.workers.forget')}
                      </Button>
                    )}
                  </td>
                )}
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
