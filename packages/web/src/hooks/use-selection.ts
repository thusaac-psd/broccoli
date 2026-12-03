import { useCallback, useState } from 'react';

type Update<T> = ReadonlySet<T> | ((prev: ReadonlySet<T>) => ReadonlySet<T>);

/**
 * The records picked in a list, kept across its pages and dropped when what
 * the list shows changes (`scope`: its filters, its search, the contest it
 * belongs to), so an action never reaches a record the list no longer shows.
 */
export function useSelection<T extends string | number>(
  scope: readonly unknown[],
): readonly [ReadonlySet<T>, (next: Update<T>) => void] {
  const key = JSON.stringify(scope);
  const [state, setState] = useState<{ key: string; selected: ReadonlySet<T> }>(
    () => ({ key, selected: new Set() }),
  );
  if (state.key !== key) setState({ key, selected: new Set() });
  const setSelected = useCallback(
    (next: Update<T>) =>
      setState((prev) => ({
        key: prev.key,
        selected: typeof next === 'function' ? next(prev.selected) : next,
      })),
    [],
  );
  return [state.key === key ? state.selected : EMPTY, setSelected] as const;
}

const EMPTY: ReadonlySet<never> = new Set();
