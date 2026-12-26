import { useTranslation } from '@broccoli/web-sdk/i18n';

import { useVenue, venueSource } from '../venue/api.ts';
import type { Source, Standing } from './model.ts';

const DOT: Record<Standing, string> = {
  live: 'bg-emerald-500',
  lagging: 'bg-amber-500',
  behind: 'bg-amber-500',
  degraded: 'bg-amber-500',
  silent: 'bg-red-600',
};

const ROW: Record<Standing, string> = {
  live: '',
  lagging: 'bg-amber-500/10',
  behind: 'bg-amber-500/10',
  degraded: 'bg-amber-500/10',
  silent: 'bg-red-600/10',
};

/** How often the list reads the venue screens' names: they rarely change. */
const NAMES_POLL_MS = 60_000;

interface Props {
  contestId: number;
  sources: { source: Source; standing: Standing }[];
}

/**
 * Every overlay and screen that reports, the troubled first: a silent one
 * shows its last frame, a behind one old data, a lagging one not what is
 * on air.
 */
export function Sources({ contestId, sources }: Props) {
  const { t } = useTranslation();
  const { data: venue } = useVenue(contestId, {
    pace: NAMES_POLL_MS,
    enabled: sources.some(({ source }) => source.kind === 'venue'),
  });
  // A venue screen reports under its id: shown by the name staff gave it.
  const names = new Map(
    venue?.screens.map((screen) => [venueSource(screen.id), screen.name]),
  );
  if (sources.length === 0) {
    return (
      <p className="rounded-md border px-3 py-2 text-sm text-muted-foreground">
        {t('studio.console.sources.none')}
      </p>
    );
  }
  return (
    <ul
      className="max-h-80 divide-y overflow-y-auto rounded-md border"
      aria-label={t('studio.console.sources.title')}
    >
      {sources.map(({ source, standing }) => (
        <li
          key={source.source}
          data-standing={standing}
          className={
            'flex items-center gap-2 px-3 py-1.5 text-sm ' + ROW[standing]
          }
        >
          <span
            className={'size-2 shrink-0 rounded-full ' + DOT[standing]}
            aria-hidden
          />
          <span
            className="min-w-0 flex-1 truncate font-medium"
            title={source.key_label}
          >
            {names.get(source.source) ?? source.source}
          </span>
          <span className="truncate text-xs text-muted-foreground">
            {source.showing}
          </span>
          <span className="shrink-0 text-xs font-semibold">
            {standing === 'behind' && source.data_age_ms !== null
              ? t('studio.console.sources.behindBy', {
                  seconds: Math.round(source.data_age_ms / 1000),
                })
              : t(`studio.console.sources.${standing}`)}
          </span>
        </li>
      ))}
    </ul>
  );
}
