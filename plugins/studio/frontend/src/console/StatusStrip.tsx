import { useTranslation } from '@broccoli/web-sdk/i18n';
import type { LiveState } from '@broccoli/web-sdk/live';
import type { ReactNode } from 'react';

import { type ClockView, formatClock } from '../clock.ts';
import type { Standing } from './model.ts';

interface Props {
  clock: ClockView | null;
  heldBack: boolean;
  live: LiveState;
  counts: Record<Standing, number>;
  held: boolean;
}

/**
 * The console's top line: the contest clock, the freeze, how the console
 * hears changes, and the sources. A source silent, behind or lagging turns
 * its cell red or amber, so it is seen from across the desk.
 */
export function StatusStrip({ clock, heldBack, live, counts, held }: Props) {
  const { t } = useTranslation();
  const trouble = counts.silent + counts.behind + counts.lagging;
  return (
    <div
      className="flex flex-wrap items-stretch gap-px overflow-hidden rounded-md border bg-border"
      role="status"
    >
      <Cell
        label={
          clock?.state === 'paused'
            ? t('studio.screen.bar.paused')
            : clock?.state === 'before'
              ? t('studio.screen.bar.toStart')
              : t('studio.screen.bar.left')
        }
        tone={clock?.state === 'paused' ? 'warn' : undefined}
      >
        {clock === null
          ? '–'
          : clock.state === 'ended'
            ? t('studio.screen.bar.ended')
            : formatClock(clock.leftMs)}
      </Cell>
      <Cell
        label={t('studio.console.status.freeze')}
        tone={heldBack ? 'info' : undefined}
      >
        {heldBack
          ? t('studio.screen.bar.held')
          : clock?.toHoldMs != null && clock.state !== 'before'
            ? `${t('studio.screen.bar.toHold')} ${formatClock(clock.toHoldMs)}`
            : t('studio.console.status.noFreeze')}
      </Cell>
      <Cell
        label={t('studio.console.status.updates')}
        tone={live === 'live' ? undefined : 'warn'}
      >
        {live === 'live'
          ? t('studio.screen.check.live')
          : t('studio.screen.check.polling')}
      </Cell>
      <Cell
        label={t('studio.console.status.sources')}
        tone={counts.silent > 0 ? 'alarm' : trouble > 0 ? 'warn' : undefined}
        testId="sources-cell"
      >
        {trouble === 0
          ? t('studio.console.status.allLive', { count: counts.live })
          : [
              counts.silent
                ? t('studio.console.status.silent', { count: counts.silent })
                : null,
              counts.behind
                ? t('studio.console.status.behind', { count: counts.behind })
                : null,
              counts.lagging
                ? t('studio.console.status.lagging', { count: counts.lagging })
                : null,
            ]
              .filter(Boolean)
              .join(' · ')}
      </Cell>
      {held ? (
        <Cell label={t('studio.console.status.frame')} tone="warn">
          {t('studio.console.held')}
        </Cell>
      ) : null}
    </div>
  );
}

const TONE = {
  info: 'bg-sky-600 text-white',
  warn: 'bg-amber-500 text-black',
  alarm: 'bg-red-600 text-white animate-pulse',
} as const;

function Cell({
  label,
  tone,
  children,
  testId,
}: {
  label: string;
  tone?: keyof typeof TONE;
  children: ReactNode;
  testId?: string;
}) {
  return (
    <div
      className={
        'flex min-w-28 flex-1 flex-col px-3 py-1.5 ' +
        (tone ? TONE[tone] : 'bg-background')
      }
      data-testid={testId}
      data-tone={tone ?? 'ok'}
    >
      <span
        className={'text-xs ' + (tone ? 'opacity-80' : 'text-muted-foreground')}
      >
        {label}
      </span>
      <span className="text-lg font-semibold tabular-nums">{children}</span>
    </div>
  );
}
