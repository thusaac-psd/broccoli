import { useSyncExternalStore } from 'react';

/**
 * A small value kept in this browser (and, with `key`, in localStorage, a
 * per-viewer convenience) that components read with `use()`.
 */
export function browserStore<T>(initial: T, key?: string) {
  let value = initial;
  if (key) {
    try {
      const stored = localStorage.getItem(key);
      if (stored !== null) value = { ...initial, ...JSON.parse(stored) };
    } catch {
      // A browser without storage keeps the default.
    }
  }
  const listeners = new Set<() => void>();
  return {
    get: () => value,
    set(next: T) {
      value = next;
      if (key) {
        try {
          localStorage.setItem(key, JSON.stringify(next));
        } catch {
          // Kept for this page only.
        }
      }
      for (const listener of listeners) listener();
    },
    use(): T {
      return useSyncExternalStore(
        (listener) => {
          listeners.add(listener);
          return () => listeners.delete(listener);
        },
        () => value,
        () => initial,
      );
    },
  };
}

export interface NotifyPrefs {
  sound: boolean;
  desktop: boolean;
}

/** How this browser tells its admin about a new alert. */
export const notifyPrefs = browserStore<NotifyPrefs>(
  { sound: false, desktop: false },
  'broccoli:ops-notify',
);

/** Alerts now, shown in the tab title (`DocumentTitle`). */
export const activeAlertCount = browserStore(0);
