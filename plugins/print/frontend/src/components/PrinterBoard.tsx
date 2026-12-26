import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { AlertTriangle, RotateCcw } from 'lucide-react';

import { formatRelative } from '../lib/format';
import {
  type BoardPrinter,
  boardPrinters,
  pageShares,
  printerKey,
  type PrinterTone,
  printerTone,
} from '../lib/printers';
import type { StationsResponse } from '../types';

const DOT: Record<PrinterTone, string> = {
  stalled: 'bg-red-500',
  printing: 'bg-violet-500',
  ready: 'bg-emerald-500',
  offline: 'bg-muted-foreground/50',
};

/**
 * The rooms no station prints for, as one warning line. A room whose jobs
 * already wait is named by those (`UnservedJobsList`).
 */
export function UnservedRooms({ stations }: { stations: StationsResponse }) {
  const { t } = useTranslation();
  const format = useFormat();
  const waiting = stations.unserved_jobs.map((r) => r.room);
  const rooms = (stations.unserved_rooms ?? []).filter(
    (room) => !waiting.includes(room),
  );
  if (rooms.length === 0) return null;
  return (
    <p
      role="alert"
      className="flex items-start gap-2 rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-sm"
    >
      <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-amber-600 dark:text-amber-400" />
      {t('print.board.unserved', {
        count: rooms.length,
        rooms: format.list(rooms),
      })}
    </p>
  );
}

/**
 * Every printer on one line each: whether it prints, how much it has
 * printed, and for a stalled one how long and why, with one button that
 * sends its jobs back to the queue for the other printers.
 */
export function PrinterBoard({
  stations,
  activePrinter,
  onPickPrinter,
  onRequeue,
  requeueing,
}: {
  stations: StationsResponse;
  /** The printer the job list is narrowed to, if any, by its key. */
  activePrinter: string;
  onPickPrinter: (key: string) => void;
  onRequeue: (printer: BoardPrinter) => void;
  /** The printer whose jobs are being sent back, by its key. */
  requeueing: string | null;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const printers = boardPrinters(stations.data);
  const shares = pageShares(printers);
  const manyStations = stations.data.length > 1;
  if (printers.length === 0) return null;

  return (
    <section
      aria-label={t('print.board.title')}
      className="flex flex-col gap-2"
    >
      <div className="flex items-baseline justify-between gap-3">
        <h2 className="text-sm font-semibold">{t('print.board.title')}</h2>
        <p className="text-xs text-muted-foreground tabular-nums">
          {t('print.board.waiting', { count: stations.pending_jobs })}
        </p>
      </div>
      <ul className="divide-y rounded-md border">
        {printers.map((p, index) => {
          const tone = printerTone(p);
          const key = printerKey({ station: p.station, printer: p.name });
          const active = activePrinter === key;
          return (
            <li
              key={key}
              className={cn(
                'flex flex-wrap items-center gap-x-4 gap-y-1 px-3 py-2',
                tone === 'stalled' && 'bg-destructive/5',
              )}
            >
              <div className="flex min-w-0 flex-1 basis-full items-center gap-2 sm:basis-56">
                <span
                  aria-hidden
                  className={cn('h-2 w-2 shrink-0 rounded-full', DOT[tone])}
                />
                <button
                  type="button"
                  aria-pressed={active}
                  title={t('print.board.showJobs', { printer: p.name })}
                  onClick={() => onPickPrinter(active ? '' : key)}
                  className={cn(
                    'max-w-[50%] shrink-0 truncate rounded-sm font-mono text-sm font-medium hover:underline focus-visible:outline-hidden focus-visible:ring-2 focus-visible:ring-ring',
                    active && 'underline',
                  )}
                >
                  {p.name}
                </button>
                {manyStations && (
                  <span className="truncate text-xs text-muted-foreground">
                    {p.station}
                  </span>
                )}
                <span
                  className={cn(
                    'min-w-0 truncate text-xs',
                    tone === 'stalled'
                      ? 'font-medium text-destructive'
                      : 'text-muted-foreground',
                  )}
                >
                  {tone === 'stalled'
                    ? [
                        p.stalled_since
                          ? t('print.board.stalledSince', {
                              when: formatRelative(format, p.stalled_since),
                            })
                          : t('print.board.tone.stalled'),
                        p.reason ??
                          (p.online ? null : t('print.board.stationOffline')),
                      ]
                        .filter(Boolean)
                        .join(' · ')
                    : t(`print.board.tone.${tone}`)}
                </span>
              </div>
              <div className="flex items-center gap-4 text-xs tabular-nums text-muted-foreground">
                <div className="flex w-36 flex-col gap-1">
                  <span>
                    <span className="text-sm font-semibold text-foreground">
                      {t('print.board.pages', { count: p.pages_printed })}
                    </span>
                    {' · '}
                    {t('print.board.jobs', { count: p.jobs_done })}
                  </span>
                  <span
                    aria-hidden
                    className="h-1 overflow-hidden rounded-full bg-muted"
                  >
                    <span
                      className="block h-full rounded-full bg-foreground/40"
                      style={{ width: `${shares[index] * 100}%` }}
                    />
                  </span>
                </div>
                <span className="w-24">
                  {p.jobs_in_printer > 0
                    ? t('print.board.inPrinter', { count: p.jobs_in_printer })
                    : p.last_printed_at
                      ? formatRelative(format, p.last_printed_at)
                      : '—'}
                </span>
              </div>
              {tone === 'stalled' && p.jobs_in_printer > 0 && (
                <Button
                  size="sm"
                  variant="outline"
                  disabled={requeueing !== null}
                  onClick={() => onRequeue(p)}
                >
                  <RotateCcw
                    className={cn(
                      'h-3.5 w-3.5',
                      requeueing === key && 'animate-spin',
                    )}
                  />
                  {t('print.board.requeue', { count: p.jobs_in_printer })}
                </Button>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
