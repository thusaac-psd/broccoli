import { useTranslation } from '@broccoli/web-sdk/i18n';

import { type ClockView, formatClock } from '../clock.ts';

interface BarProps {
  title: string;
  clock: ClockView;
  /** The board holds results back now. */
  heldBack: boolean;
  notice: string | null;
}

/**
 * The bottom bar every contest scene carries: the contest's name, its clock
 * (time left, stopped while paused), the freeze block (counting down to the
 * hold, or naming it) and a notice.
 */
export function Bar({ title, clock, heldBack, notice }: BarProps) {
  const { t } = useTranslation();
  const clockLabel =
    clock.state === 'paused'
      ? t('studio.screen.bar.paused')
      : clock.state === 'before'
        ? t('studio.screen.bar.toStart')
        : clock.state === 'ended'
          ? t('studio.screen.bar.ended')
          : t('studio.screen.bar.left');
  return (
    <div className="panel bar">
      <div className="brand">{title}</div>
      <div className="clock">
        <span className="lbl">{clockLabel}</span>
        {clock.state === 'ended' ? null : formatClock(clock.leftMs)}
      </div>
      {heldBack ? (
        <div className="freeze on">{t('studio.screen.bar.held')}</div>
      ) : clock.toHoldMs !== null && clock.state !== 'before' ? (
        <div className="freeze">
          {t('studio.screen.bar.toHold')} <b>{formatClock(clock.toHoldMs)}</b>
        </div>
      ) : null}
      {notice ? (
        <div className="news">
          <span className="tag">{t('studio.screen.bar.notice')}</span>
          {notice}
        </div>
      ) : (
        <div className="news" />
      )}
    </div>
  );
}
