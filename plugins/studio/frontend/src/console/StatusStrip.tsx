import { useTranslation } from '@broccoli/web-sdk/i18n';
import type { LiveState } from '@broccoli/web-sdk/live';
import type { ReactNode } from 'react';

import { type ClockView, formatClock } from '../clock.ts';
import type { Standing } from './model.ts';

interface Props {
  title: string;
  clock: ClockView | null;
  heldBack: boolean;
  live: LiveState;
  counts: Record<Standing, number>;
  held: boolean;
  /** Staff let team screens on air while results are hidden. */
  screensWhileHeld?: boolean;
  /** Controls at the line's end, such as the way to setup. */
  actions?: ReactNode;
}

/**
 * The console's top line: the contest clock, the freeze, how the console
 * hears changes, and the sources, each a dot and plain words. A source
 * silent turns its dot red and pulsing, behind or lagging amber, so it is
 * seen from across the desk without shouting in colour.
 */
export function StatusStrip({
  title,
  clock,
  heldBack,
  live,
  counts,
  held,
  screensWhileHeld = false,
  actions,
}: Props) {
  const { t } = useTranslation();
  const trouble =
    counts.silent + counts.degraded + counts.behind + counts.lagging;
  return (
    <div
      className="flex min-h-10 flex-wrap items-center gap-x-5 gap-y-1 border-b px-3 py-1.5 text-sm"
      role="status"
    >
      <span className="min-w-0 max-w-[24rem] truncate font-semibold">
        {title}
      </span>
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
            ? formatClock(clock.toHoldMs)
            : t('studio.console.status.noFreeze')}
      </Cell>
      {screensWhileHeld ? (
        <span
          className="font-semibold text-amber-700 dark:text-amber-400"
          data-testid="screens-while-held-on"
        >
          {t('studio.console.status.screensWhileHeld')}
        </span>
      ) : null}
      {live === 'live' ? null : (
        <span
          className="text-amber-700 dark:text-amber-400"
          data-testid="updates-delayed"
        >
          {t('studio.console.status.updatesDelayed')}
        </span>
      )}
      <Cell
        label={t('studio.console.status.sources')}
        tone={counts.silent > 0 ? 'alarm' : trouble > 0 ? 'warn' : 'ok'}
        testId="sources-cell"
      >
        {trouble === 0
          ? t('studio.console.status.allLive', { count: counts.live })
          : [
              counts.silent
                ? t('studio.console.status.silent', { count: counts.silent })
                : null,
              counts.degraded
                ? t('studio.console.status.degraded', {
                    count: counts.degraded,
                  })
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
      <div className="ml-auto flex items-center gap-3">{actions}</div>
    </div>
  );
}

const DOT = {
  ok: 'bg-emerald-500',
  info: 'bg-sky-500',
  warn: 'bg-amber-500',
  alarm: 'bg-red-600 animate-pulse',
} as const;

const TEXT = {
  ok: '',
  info: '',
  warn: 'text-amber-700 dark:text-amber-400',
  alarm: 'text-red-600 dark:text-red-400',
} as const;

function Cell({
  label,
  tone,
  children,
  testId,
}: {
  label: string;
  tone?: keyof typeof DOT;
  children: ReactNode;
  testId?: string;
}) {
  return (
    <div
      className="flex items-center gap-1.5 whitespace-nowrap"
      data-testid={testId}
      data-tone={tone ?? 'ok'}
    >
      {tone ? (
        <span className={'size-2 rounded-full ' + DOT[tone]} aria-hidden />
      ) : null}
      <span className="text-muted-foreground">{label}</span>
      <span className={'tabular-nums ' + (tone ? TEXT[tone] : '')}>
        {children}
      </span>
    </div>
  );
}
