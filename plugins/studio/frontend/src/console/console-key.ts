import { useCallback, useEffect, useRef, useState } from 'react';

/** Where this browser keeps the console's key for a contest. */
const storageKey = (contestId: number) => `studio.console.key.${contestId}`;

export type ConsoleKey =
  | { state: 'loading' }
  | { state: 'ready'; key: string }
  | { state: 'failed'; error: unknown };

function stored(contestId: number): string | null {
  try {
    const value = window.localStorage.getItem(storageKey(contestId));
    return value?.startsWith('bk_') ? value : null;
  } catch {
    return null;
  }
}

/**
 * The broadcast key this console reads the contest with, so its preview and
 * program panes, its team search and its problem list show exactly what a
 * broadcast key reads (a frozen board stays frozen here too), never the live
 * results the director's own account may see. The first console a browser
 * opens for a contest makes a key labelled `label`, and keeps it; a key
 * revoked since is replaced once, by `renew`. A key that could not be made
 * is tried again by `retry`.
 */
export function useConsoleKey(
  contestId: number,
  label: string,
  makeKey: (label: string) => Promise<string>,
): { key: ConsoleKey; renew: () => void; retry: () => void } {
  const [key, setKey] = useState<ConsoleKey>(() => {
    const value = stored(contestId);
    return value ? { state: 'ready', key: value } : { state: 'loading' };
  });
  const renewed = useRef(false);
  const making = useRef(false);

  const make = useCallback(() => {
    if (making.current) return;
    making.current = true;
    setKey({ state: 'loading' });
    makeKey(label)
      .then((value) => {
        try {
          window.localStorage.setItem(storageKey(contestId), value);
        } catch {
          // A browser that keeps nothing makes a key per visit.
        }
        setKey({ state: 'ready', key: value });
      })
      .catch((error: unknown) => setKey({ state: 'failed', error }))
      .finally(() => {
        making.current = false;
      });
  }, [contestId, label, makeKey]);

  useEffect(() => {
    if (key.state === 'loading') make();
  }, [key.state, make]);

  const renew = useCallback(() => {
    if (renewed.current) return;
    renewed.current = true;
    try {
      window.localStorage.removeItem(storageKey(contestId));
    } catch {
      // Nothing kept, nothing to drop.
    }
    make();
  }, [contestId, make]);

  return { key, renew, retry: make };
}
