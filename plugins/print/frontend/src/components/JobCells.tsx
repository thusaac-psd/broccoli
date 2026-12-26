import { useTranslation } from '@broccoli/web-sdk/i18n';
import { cn } from '@broccoli/web-sdk/utils';
import { Crosshair } from 'lucide-react';

import type { PrintJob } from '../types';
import { StatusPill } from './StatusPill';

/** The contestant's name, with the login where it says something else. */
export function JobAuthor({ job }: { job: PrintJob }) {
  const name = job.display_name || job.username;
  return (
    <span className="flex min-w-0 items-baseline gap-1.5">
      <span className="truncate font-medium text-foreground" title={name}>
        {name}
      </span>
      {name !== job.username && (
        <span className="shrink-0 text-xs text-muted-foreground">
          {job.username}
        </span>
      )}
    </span>
  );
}

/** Where the contestant sits, the seat first: it is what a runner reads. */
export function JobSeat({ job: { seat, room } }: { job: PrintJob }) {
  if (!seat && !room) return null;
  return (
    <span className="text-xs text-muted-foreground">
      {seat && (
        <span className="font-semibold tabular-nums text-foreground">
          {seat}
        </span>
      )}
      {seat && room && ' \u00b7 '}
      {room}
    </span>
  );
}

export function ProblemLabel({ label }: { label: string }) {
  return (
    <span className="inline-flex h-6 min-w-6 shrink-0 items-center justify-center rounded-md border border-border bg-muted px-1.5 font-mono text-xs font-semibold text-foreground">
      {label}
    </span>
  );
}

/**
 * The job's status, with what its station said when it failed or came back to
 * the queue.
 */
export function JobStatus({
  job,
  className,
}: {
  job: PrintJob;
  className?: string;
}) {
  const { t } = useTranslation();
  const failed = job.status === 'failed';
  return (
    <div className={cn('flex flex-col items-start gap-0.5', className)}>
      <StatusPill status={job.status} />
      {failed && job.may_be_printed && (
        <span className="text-xs font-medium text-amber-700 dark:text-amber-400">
          {t('print.queue.mayBePrinted')}
        </span>
      )}
      {job.error && (
        <span
          className={cn(
            'text-xs [overflow-wrap:anywhere]',
            failed ? 'text-red-600 dark:text-red-400' : 'text-muted-foreground',
          )}
        >
          {job.error}
        </span>
      )}
    </div>
  );
}

/** The printer that took the job, or else the one staff pinned it to. */
export function JobPrinter({
  job,
  className,
}: {
  job: PrintJob;
  className?: string;
}) {
  const { t } = useTranslation();
  const taken = job.claimed_by !== null;
  const station = taken ? job.claimed_by : job.target_station;
  const printer = taken ? job.claimed_printer : job.target_printer;
  if (!station) return <span className="text-muted-foreground">—</span>;
  return (
    <span className={cn('flex min-w-0 max-w-40 flex-col text-xs', className)}>
      {printer && (
        <span
          className="flex min-w-0 items-center gap-1 text-foreground"
          title={taken ? printer : t('print.queue.pinnedTo', { printer })}
        >
          {!taken && (
            <Crosshair
              aria-label={t('print.queue.pinned')}
              className="h-3 w-3 shrink-0 text-muted-foreground"
            />
          )}
          <span className="truncate">{printer}</span>
        </span>
      )}
      <span className="truncate text-muted-foreground" title={station}>
        {station}
      </span>
    </span>
  );
}
