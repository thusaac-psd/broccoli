import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { QueryView } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';

import { useStations } from '../hooks/useStations';
import { formatRelative } from '../lib/format';
import { UnservedRooms } from './PrinterBoard';

/** Each station on a row: whether it is online, its rooms and printers. */
export function StationsPanel({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const format = useFormat();
  const query = useStations(contestId);

  return (
    <QueryView
      query={query}
      failure={t('print.stations.loadFailed')}
      isEmpty={(resp) => resp.data.length === 0}
      empty={
        <p className="rounded-md border border-dashed px-3 py-10 text-center text-sm text-muted-foreground">
          {t('print.stations.empty')}
        </p>
      }
    >
      {(resp) => (
        <div className="flex flex-col gap-4">
          <UnservedRooms stations={resp} />
          <ul className="divide-y rounded-md border">
            {resp.data.map((s) => (
              <li
                key={s.name}
                className="flex flex-wrap items-center gap-x-4 gap-y-1 px-3 py-2 text-sm"
              >
                <div className="flex min-w-0 flex-1 basis-48 items-center gap-2">
                  <span
                    aria-hidden
                    className={cn(
                      'h-2 w-2 shrink-0 rounded-full',
                      s.online ? 'bg-emerald-500' : 'bg-muted-foreground/50',
                    )}
                  />
                  <span className="truncate font-medium">{s.name}</span>
                  <span className="text-xs text-muted-foreground">
                    {s.online
                      ? t('print.stations.online')
                      : t('print.stations.offline')}
                  </span>
                </div>
                <div className="flex min-w-0 basis-48 flex-col text-xs">
                  <span
                    className="truncate text-muted-foreground"
                    title={format.list(s.rooms)}
                  >
                    {s.rooms.length === 0
                      ? t('print.stations.allRooms')
                      : format.list(s.rooms)}
                  </span>
                  {s.empty_rooms.length > 0 && (
                    <span className="text-amber-700 dark:text-amber-400">
                      {t('print.stations.emptyRooms', {
                        rooms: format.list(s.empty_rooms),
                      })}
                    </span>
                  )}
                </div>
                <span className="min-w-0 basis-48 truncate font-mono text-xs">
                  {s.printers.length === 0
                    ? '—'
                    : format.list(s.printers.map((p) => p.name))}
                </span>
                <span className="text-xs sm:w-40 sm:text-right tabular-nums text-muted-foreground">
                  {formatRelative(format, s.last_seen)}
                  {s.version &&
                    ` · ${t('print.stations.version', { version: s.version })}`}
                </span>
              </li>
            ))}
          </ul>
        </div>
      )}
    </QueryView>
  );
}
