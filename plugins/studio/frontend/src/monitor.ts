import { type RefObject, useLayoutEffect, useState } from 'react';

/** The width every scene is laid out at, before a monitor scales it. */
export const FRAME_WIDTH = 1920;

/** The scale that fits a 1920-wide frame to the width of `box`; 0 before it is measured. */
export function useFrameScale(box: RefObject<HTMLElement | null>): number {
  const [scale, setScale] = useState(0);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const fit = () => setScale(el.clientWidth / FRAME_WIDTH);
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(el);
    return () => observer.disconnect();
  }, [box]);
  return scale;
}
