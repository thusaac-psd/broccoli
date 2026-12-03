import { useCallback, useState } from 'react';

function read<T>(key: string, fallback: T, valid: (v: unknown) => v is T): T {
  try {
    const raw = window.localStorage.getItem(key);
    if (raw === null) return fallback;
    const parsed: unknown = JSON.parse(raw);
    return valid(parsed) ? parsed : fallback;
  } catch {
    // Storage may be blocked (a private window): the choice lasts the visit.
    return fallback;
  }
}

/**
 * A choice this browser remembers across visits, such as the room a runner
 * works, falling back to `fallback` when nothing valid is stored.
 */
export function usePersistentState<T>(
  key: string,
  fallback: T,
  valid: (v: unknown) => v is T,
): [T, (value: T) => void] {
  const [value, setValue] = useState<T>(() => read(key, fallback, valid));
  const set = useCallback(
    (next: T) => {
      setValue(next);
      try {
        window.localStorage.setItem(key, JSON.stringify(next));
      } catch {
        // Not remembered; the page still uses it.
      }
    },
    [key],
  );
  return [valid(value) ? value : fallback, set];
}
