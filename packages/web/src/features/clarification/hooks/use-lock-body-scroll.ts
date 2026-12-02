import { useEffect } from 'react';

/**
 * Stops the page under a full-screen pane from scrolling while `active`,
 * so a swipe in an open thread on a phone scrolls the thread, not the list
 * behind it.
 */
export function useLockBodyScroll(active: boolean) {
  useEffect(() => {
    if (!active) return;
    const { overflow } = document.body.style;
    document.body.style.overflow = 'hidden';
    return () => {
      document.body.style.overflow = overflow;
    };
  }, [active]);
}
