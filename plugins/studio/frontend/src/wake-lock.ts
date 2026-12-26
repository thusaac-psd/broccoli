import { useEffect } from 'react';

/** Keeps the display awake while the page is shown: asked at once (which
    a kiosk browser allows), again each time the page comes back, and on a
    touch where a browser asks for one. A browser has no wake lock on a page
    served over plain http, so a device there relies on its own power
    settings. */
export function useWakeLock() {
  useEffect(() => {
    const lock = (
      navigator as Navigator & {
        wakeLock?: { request: (type: 'screen') => Promise<unknown> };
      }
    ).wakeLock;
    if (!lock) return;
    const request = () => {
      if (document.visibilityState === 'visible') {
        lock.request('screen').catch(() => {});
      }
    };
    request();
    document.addEventListener('visibilitychange', request);
    addEventListener('pointerdown', request);
    return () => {
      document.removeEventListener('visibilitychange', request);
      removeEventListener('pointerdown', request);
    };
  }, []);
}
