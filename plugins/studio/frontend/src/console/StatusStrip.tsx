import { useTranslation } from '@broccoli/web-sdk/i18n';
import type { LiveReason, LiveState } from '@broccoli/web-sdk/live';
import type { ReactNode } from 'react';

import { type ClockView, contestTime, formatClock } from '../clock.ts';
import type { Standing } from './model.ts';

interface Props {
  title: string;
  clock: ClockView | null;
  heldBack: boolean;
  /** How far into the contest the board holds results back; undefined
      without a freeze, null while the board does not say. */
  holdsFromSeconds: number | null | undefined;
  live: LiveState;
  /** Why the console reads on its own pace while not live. */
  liveReason?: LiveReason;
  /** How often the console reads what is on air while not live. */
  pollMs: number;
  /** How the overlays stand; other pages have the Overlays tab. */
  counts: Record<Standing, number>;
  held: boolean;
  /** How long this console's own reads (the show, the board, the runs)
      have gone without news they should have had, past the limit. */
  notUpdatingMs?: number | null;
  /** Staff let team screens on air while results are hidden. */
  screensWhileHeld?: boolean;
  /** Controls at the line's end, such as the way to setup. */
  actions?: ReactNode;
}

/**
 * The console's top line: the contest clock, the freeze, how the console
 * hears changes, and the overlays, each a dot and plain words. An overlay
 * silent turns its dot red and pulsing, behind or lagging amber, so it is
 * seen from across the desk without shouting in colour.
 */
export function StatusStrip({
  title,
  clock,
  heldBack,
  holdsFromSeconds,
  live,
  liveReason,
  pollMs,
  counts,
  held,
  notUpdatingMs = null,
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
          : clock?.toHoldMs != null
            ? formatClock(clock.toHoldMs)
            : clock?.state !== 'before' || holdsFromSeconds === undefined
              ? t('studio.console.status.noFreeze')
              : holdsFromSeconds === null
                ? '–'
                : t('studio.console.status.freezeAt', {
                    time: contestTime(holdsFromSeconds),
                  })}
      </Cell>
      {notUpdatingMs !== null ? (
        <Cell
          label={t('studio.console.status.console')}
          tone="alarm"
          testId="console-stale"
        >
          {t('studio.console.status.notUpdating', {
            seconds: Math.floor(notUpdatingMs / 1000),
          })}
        </Cell>
      ) : null}
      {screensWhileHeld ? (
        <span
          className="font-semibold text-amber-700 dark:text-amber-400"
          data-testid="screens-while-held-on"
        >
          {t('studio.console.status.screensWhileHeld')}
        </span>
      ) : null}
      {live === 'live' ? null : (
        <LiveLine reason={liveReason} pollMs={pollMs} />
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
      <div className="ml-auto flex flex-wrap items-center justify-end gap-x-3">
        {actions}
      </div>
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

/**
 * How the console hears changes while the live stream is not up, in the
 * words of the shared live indicator: connecting or reconnecting while it
 * comes back, otherwise how often it reads, with why on hover. Amber only
 * while something is wrong; live updates turned off is a setting, not a
 * fault.
 */
function LiveLine({
  reason,
  pollMs,
}: {
  reason: LiveReason | undefined;
  pollMs: number;
}) {
  const { t } = useTranslation();
  const seconds = Math.round(pollMs / 1000);
  const label =
    reason === 'reconnecting'
      ? t('live.status.reconnecting')
      : reason === 'connecting' || reason === undefined
        ? t('live.status.connecting')
        : reason === 'off'
          ? t('studio.console.status.liveOff', { seconds })
          : reason === 'down' || reason === 'buffered'
            ? t('studio.console.status.liveDown', { seconds })
            : t('live.status.polling', { seconds });
  const detail = t(`live.reason.${reason ?? 'connecting'}`);
  const fault =
    reason === 'reconnecting' || reason === 'down' || reason === 'buffered';
  return (
    <span
      className={
        fault ? 'text-amber-700 dark:text-amber-400' : 'text-muted-foreground'
      }
      data-testid="live-line"
      data-live-reason={reason ?? 'connecting'}
      title={detail}
    >
      {label}
    </span>
  );
}
