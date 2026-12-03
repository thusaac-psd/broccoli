import { useCallback, useEffect, useRef } from 'react';

/**
 * A ref callback that keeps `--fill-height` on its element at the height
 * from where the element starts to the bottom of the window, less
 * `bottomGap` (the page's own padding), so a two-pane layout fills the
 * screen whatever sits above it.
 */
export function useFillHeight(
  bottomGap = 24,
): (element: HTMLElement | null) => void {
  const cleanup = useRef<(() => void) | null>(null);
  const attach = useCallback(
    (element: HTMLElement | null) => {
      cleanup.current?.();
      cleanup.current = null;
      if (!element) return;
      const update = () => {
        const top = element.getBoundingClientRect().top + window.scrollY;
        element.style.setProperty(
          '--fill-height',
          `${Math.max(0, window.innerHeight - top - bottomGap)}px`,
        );
      };
      update();
      // What sits above can change height too (a header that wraps).
      const observer = new ResizeObserver(update);
      observer.observe(document.body);
      window.addEventListener('resize', update);
      cleanup.current = () => {
        observer.disconnect();
        window.removeEventListener('resize', update);
      };
    },
    [bottomGap],
  );
  useEffect(() => () => cleanup.current?.(), []);
  return attach;
}
