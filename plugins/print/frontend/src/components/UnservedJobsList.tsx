import { useTranslation } from '@broccoli/web-sdk/i18n';
import { AlertTriangle } from 'lucide-react';

import type { PrinterChoice } from '../lib/printers';
import type { UnservedJobs } from '../types';
import { PrinterSelect } from './PrinterSelect';

/**
 * The jobs waiting for a station that is not there, a line for each room,
 * with a way to send them to a printer that works.
 */
export function UnservedJobsList({
  rooms,
  choices,
  busy,
  onSend,
}: {
  rooms: UnservedJobs[];
  choices: PrinterChoice[];
  busy: boolean;
  onSend: (jobs: UnservedJobs, choice: PrinterChoice) => void;
}) {
  const { t } = useTranslation();
  const working = choices.filter((c) => c.working);
  if (rooms.length === 0) return null;
  return (
    <ul
      aria-label={t('print.unserved.title')}
      className="divide-y divide-amber-500/30 rounded-md border border-amber-500/40 bg-amber-500/10 text-sm"
    >
      {rooms.map((r) => (
        <li
          key={r.room ?? ''}
          className="flex flex-wrap items-center gap-x-3 gap-y-1.5 px-3 py-2"
        >
          <AlertTriangle
            aria-hidden
            className="h-4 w-4 shrink-0 text-amber-600 dark:text-amber-400"
          />
          <span className="min-w-0 flex-1 basis-52">
            <span className="font-medium">
              {r.room ?? t('print.unserved.noRoom')}
            </span>
            {' \u00b7 '}
            {t('print.unserved.jobs', { count: r.jobs })}
          </span>
          {working.length > 0 && !busy && (
            <PrinterSelect
              choices={working}
              label={t('print.unserved.sendTo')}
              className="h-8 w-auto gap-1.5 bg-background"
              onPick={(choice) => choice && onSend(r, choice)}
            >
              {t('print.unserved.sendTo')}
            </PrinterSelect>
          )}
        </li>
      ))}
    </ul>
  );
}
