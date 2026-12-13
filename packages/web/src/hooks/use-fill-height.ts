import { useCallback, useEffect, useRef } from 'react';

/**
 * A ref callback that keeps `--fill-height` on its element at the height that
 * makes the page end exactly at the bottom of the window: from where the
 * element starts, less whatever the page lays out below it (its ancestors'
 * bottom padding and borders, and anything after it, such as a footer).
 *
 * Use it for any pane that should fill the rest of the screen, as
 * `md:h-[var(--fill-height,…)]`, never as `calc(100dvh - <a guess>)`: a guess
 * at the height of what sits above and below is off by a few pixels as soon
 * as a header wraps, a padding changes or a banner shows, and the page then
 * scrolls by that much.
 */
export function useFillHeight(): (element: HTMLElement | null) => void {
  const cleanup = useRef<(() => void) | null>(null);
  const attach = useCallback((element: HTMLElement | null) => {
    cleanup.current?.();
    cleanup.current = null;
    if (!element) return;
    let last = '';
    const update = () => {
      const top = element.getBoundingClientRect().top + window.scrollY;
      // `clientHeight`, not `innerHeight`: it leaves out a sideways
      // scrollbar, which takes height from the page too.
      const viewport = document.documentElement.clientHeight;
      const value = `${Math.max(0, Math.floor(viewport - top - spaceBelow(element)))}px`;
      if (value === last) return;
      last = value;
      element.style.setProperty('--fill-height', value);
    };
    update();
    // What sits above or below can change height too (a header that wraps,
    // a banner that shows): watch the element's ancestors and their
    // children, the boxes whose size moves it or follows it.
    const observer = new ResizeObserver(update);
    for (let box = element.parentElement; box; box = box.parentElement) {
      observer.observe(box);
      for (const child of Array.from(box.children)) observer.observe(child);
      if (box === document.body) break;
    }
    window.addEventListener('resize', update);
    cleanup.current = () => {
      observer.disconnect();
      window.removeEventListener('resize', update);
    };
  }, []);
  useEffect(() => () => cleanup.current?.(), []);
  return attach;
}

/**
 * How much the page lays out below `element`: at each ancestor up to the
 * body, the in-flow content after it plus the ancestor's bottom padding and
 * border. Measured from the content, not the ancestors' own bottoms, which a
 * `min-h-svh` or a flex stretch pushes down to fill the window.
 */
function spaceBelow(element: HTMLElement): number {
  let below = 0;
  let child: Element = element;
  for (
    let box = element.parentElement;
    box && box !== document.documentElement;
    child = box, box = box.parentElement
  ) {
    const childBottom = child.getBoundingClientRect().bottom;
    let contentBottom = childBottom;
    for (const sibling of Array.from(box.children)) {
      const style = getComputedStyle(sibling);
      if (
        style.display === 'none' ||
        style.position === 'absolute' ||
        style.position === 'fixed'
      ) {
        continue;
      }
      contentBottom = Math.max(
        contentBottom,
        sibling.getBoundingClientRect().bottom + parseFloat(style.marginBottom),
      );
    }
    const style = getComputedStyle(box);
    below +=
      contentBottom -
      childBottom +
      parseFloat(style.paddingBottom) +
      parseFloat(style.borderBottomWidth);
  }
  return below;
}
