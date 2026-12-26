import { useEffect, useSyncExternalStore } from 'react';

function subscribeVisibility(listener: () => void): () => void {
  document.addEventListener('visibilitychange', listener);
  return () => document.removeEventListener('visibilitychange', listener);
}

/** Whether the page is in the background: another tab is shown, or the browser is minimised or covered. */
export function usePageHidden(): boolean {
  return useSyncExternalStore(
    subscribeVisibility,
    () => document.visibilityState === 'hidden',
    () => false,
  );
}

const LAST_SHOWN_KEY = 'broccoli-last-shown-tab';
const TAB_ID = Math.random().toString(36).slice(2);

function subscribeStorage(listener: () => void): () => void {
  window.addEventListener('storage', listener);
  return () => window.removeEventListener('storage', listener);
}

function isLastShown(): boolean {
  try {
    return localStorage.getItem(LAST_SHOWN_KEY) === TAB_ID;
  } catch {
    // Storage blocked: this tab knows of no other.
    return true;
  }
}

/**
 * Whether this page is in the background and, of this browser's tabs that
 * call this, the one shown last: the one whose title the taskbar shows. At
 * most one tab of a browser is, so what it asks for in the background is
 * asked once, not once per open tab.
 */
export function useLastShownInBackground(): boolean {
  const hidden = usePageHidden();
  useEffect(() => {
    if (hidden) return;
    try {
      localStorage.setItem(LAST_SHOWN_KEY, TAB_ID);
    } catch {
      // See `isLastShown`.
    }
  }, [hidden]);
  const last = useSyncExternalStore(subscribeStorage, isLastShown, () => false);
  return hidden && last;
}
