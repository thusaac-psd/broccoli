import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';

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

type Row = { source: Source; standing: Standing };

/**
 * Every page that reports, the troubled first: a silent one shows its last
 * frame, a behind one old data, a lagging overlay not what is on air. The
 * overlays the stream draws come first, the desk's and the hall's pages
 * apart below. One gone for good is forgotten.
 */
export function Sources({
  contestId,
  overlays,
  others,
  onForget,
}: {
  contestId: number;
  overlays: Row[];
  others: Row[];
  onForget: (source: string) => void;
}) {
  const { t } = useTranslation();
  const { data: venue } = useVenue(contestId, {
    pace: NAMES_POLL_MS,
    enabled: others.some(({ source }) => source.kind === 'venue'),
  });
  // A venue screen reports under its id: shown by the name staff gave it.
  const names = new Map(
    venue?.screens.map((screen) => [venueSource(screen.id), screen.name]),
  );
  return (
    <div className="flex flex-col gap-3">
      {overlays.length === 0 ? (
        <p className="rounded-md border px-3 py-2 text-sm text-muted-foreground">
          {t('studio.console.sources.none')}
        </p>
      ) : (
        <List
          label={t('studio.console.sources.title')}
          rows={overlays}
          names={names}
          onForget={onForget}
        />
      )}
      {others.length > 0 ? (
        <section className="flex flex-col gap-1">
          <h3 className="text-xs font-medium text-muted-foreground">
            {t('studio.console.sources.others')}
          </h3>
          <List
            label={t('studio.console.sources.others')}
            rows={others}
            names={names}
            onForget={onForget}
          />
        </section>
      ) : null}
    </div>
  );
}

function List({
  label,
  rows,
  names,
  onForget,
}: {
  label: string;
  rows: Row[];
  /** What a source is called, where it reports under an id. */
  names: Map<string, string | null>;
  onForget: (source: string) => void;
}) {
  const { t } = useTranslation();
  return (
    <ul className="divide-y rounded-md border" aria-label={label}>
      {rows.map(({ source, standing }) => (
        <li
          key={source.source}
          data-standing={standing}
          className={
            'flex min-h-8 items-center gap-2 px-3 py-1 text-sm ' + ROW[standing]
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
            {source.kind === 'overlay'
              ? source.showing
              : t(`studio.console.sources.kind.${source.kind}`, {
                  defaultValue: source.kind,
                })}
          </span>
          <span className="shrink-0 text-xs font-semibold">
            {standing === 'behind' && source.data_age_ms !== null
              ? t('studio.console.sources.behindBy', {
                  seconds: Math.round(source.data_age_ms / 1000),
                })
              : t(`studio.console.sources.${standing}`)}
          </span>
          {standing === 'silent' ? (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              className="-mr-1 h-6 shrink-0 px-2 text-xs"
              aria-label={t('studio.console.sources.forgetOne', {
                source: source.source,
              })}
              onClick={() => onForget(source.source)}
            >
              {t('studio.console.sources.forget')}
            </Button>
          ) : null}
        </li>
      ))}
    </ul>
  );
}
