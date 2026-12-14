import { useTranslation } from '@broccoli/web-sdk/i18n';
import { type CSSProperties, useLayoutEffect, useRef, useState } from 'react';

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
      <div className="times">
        <div className="clock">
          <span className="lbl">{clockLabel}</span>
          {clock.state === 'ended' ? null : formatClock(clock.leftMs)}
        </div>
        {!heldBack && clock.toHoldMs !== null && clock.state !== 'before' ? (
          <>
            <span className="sep" aria-hidden />
            <div className="freeze">
              <span className="lbl">{t('studio.screen.bar.toHold')}</span>
              <b>{formatClock(clock.toHoldMs)}</b>
            </div>
          </>
        ) : null}
      </div>
      {heldBack ? (
        <div className="freeze on">{t('studio.screen.bar.held')}</div>
      ) : null}
      {notice ? (
        <div className="news">
          <span className="tag">{t('studio.screen.bar.notice')}</span>
          <Scroller text={notice} />
        </div>
      ) : (
        <div className="news" />
      )}
    </div>
  );
}

/** Pixels a notice too long for the bar moves per second as it scrolls. */
const SCROLL_PX_PER_S = 60;

/**
 * A notice on one line: one that fits stands still, a longer one scrolls to
 * its end and back, so the audience reads all of it and none is cut off.
 */
function Scroller({ text }: { text: string }) {
  const box = useRef<HTMLSpanElement>(null);
  const line = useRef<HTMLSpanElement>(null);
  const [overflow, setOverflow] = useState(0);
  useLayoutEffect(() => {
    const measure = () => {
      const width = box.current?.clientWidth ?? 0;
      const full = line.current?.scrollWidth ?? 0;
      setOverflow(Math.max(0, Math.ceil(full - width)));
    };
    measure();
    // The broadcast face can land after the first layout and widen the line.
    let live = true;
    void document.fonts?.ready.then(() => {
      if (live) measure();
    });
    return () => {
      live = false;
    };
  }, [text]);
  return (
    <span ref={box} className="scroller">
      <span
        ref={line}
        className={overflow > 0 ? 'line moving' : 'line'}
        style={
          overflow > 0
            ? ({
                '--bc-scroll-by': `-${overflow}px`,
                '--bc-scroll-s': `${Math.max(8, (2 * overflow) / SCROLL_PX_PER_S + 6)}s`,
              } as CSSProperties)
            : undefined
        }
      >
        {text}
      </span>
    </span>
  );
}
