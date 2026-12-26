import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Faces } from '@broccoli/web-sdk/motion';
import { type CSSProperties, useLayoutEffect, useRef, useState } from 'react';

import { type ClockView, formatClock } from '../clock.ts';

interface BarProps {
  title: string;
  clock: ClockView;
  /** The board holds results back now. */
  heldBack: boolean;
  notice: string | null;
}

/** What the clock beside it counts, or says in its place once it is over: a
    key of the viewer's language. */
export function clockLabelKey(clock: ClockView): string {
  switch (clock.state) {
    case 'paused':
      return 'studio.screen.bar.paused';
    case 'before':
      return 'studio.screen.bar.toStart';
    case 'ended':
      return 'studio.screen.bar.ended';
    case 'running':
      return 'studio.screen.bar.left';
    default:
      return clock.state satisfies never;
  }
}

/**
 * The bottom bar every contest scene carries: the contest's name, its clock
 * (time left, stopped while paused), the freeze block (counting down to the
 * hold, or naming it) and a notice.
 */
export function Bar({ title, clock, heldBack, notice }: BarProps) {
  const { t } = useTranslation();
  const freezing =
    !heldBack && clock.toHoldMs !== null && clock.state !== 'before';
  // What the bar is made of: a change to it dissolves the bar into its new
  // make-up, while the clock ticks in place.
  const makeUp = [clock.state, freezing, heldBack, notice ?? ''].join('\n');
  return (
    <div className="panel bar">
      <Faces id={makeUp} className="fade">
        <div className="brand">{title}</div>
        <div className="times">
          <div className="clock">
            <span className="lbl">{t(clockLabelKey(clock))}</span>
            {clock.state === 'ended' ? null : formatClock(clock.leftMs)}
          </div>
          {freezing ? (
            <>
              <span className="sep" aria-hidden />
              <div className="freeze">
                <span className="lbl">{t('studio.screen.bar.toHold')}</span>
                <b>{formatClock(clock.toHoldMs ?? 0)}</b>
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
      </Faces>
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
                // One way of the scroll: three fifths of it moving.
                '--bc-scroll-s': `${Math.max(4, overflow / SCROLL_PX_PER_S / 0.6)}s`,
              } as CSSProperties)
            : undefined
        }
      >
        {text}
      </span>
    </span>
  );
}
