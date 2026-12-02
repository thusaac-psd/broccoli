import { useState } from 'react';

/**
 * The first `visible` items, and how many stay hidden. A list that would
 * hide a single item shows it: a button costs a row as well.
 */
export function capItems<T>(
  items: readonly T[],
  visible: number,
): { shown: readonly T[]; hidden: number } {
  if (items.length <= visible + 1) return { shown: items, hidden: 0 };
  return { shown: items.slice(0, visible), hidden: items.length - visible };
}

/** How many items are visible after one more "show more" click. */
export function nextVisible(
  visible: number,
  total: number,
  step: number | undefined,
): number {
  if (step === undefined) return Infinity;
  return Math.min(total, visible + Math.max(1, Math.floor(step)));
}

export interface ShowMoreOptions {
  /** Items each "show more" reveals; without it one click reveals all. */
  step?: number;
  /** The list collapses back to `limit` whenever this changes, e.g. a filter. */
  resetKey?: unknown;
}

export interface ShowMoreState<T> {
  shown: readonly T[];
  /** Items not yet shown. */
  hidden: number;
  /** Items the next "show more" reveals. */
  next: number;
  /** True once more than `limit` items are shown. */
  expanded: boolean;
  showMore: () => void;
  showFewer: () => void;
}

/** A list that shows its first `limit` items and reveals the rest on demand. */
export function useShowMore<T>(
  items: readonly T[],
  limit: number,
  { step, resetKey }: ShowMoreOptions = {},
): ShowMoreState<T> {
  const [state, setState] = useState({ key: resetKey, visible: limit });
  const visible = Object.is(state.key, resetKey) ? state.visible : limit;
  const { shown, hidden } = capItems(items, visible);
  return {
    shown,
    hidden,
    next: Math.min(hidden, step ?? hidden),
    expanded: shown.length > limit,
    showMore: () =>
      setState({
        key: resetKey,
        visible: nextVisible(visible, items.length, step),
      }),
    showFewer: () => setState({ key: resetKey, visible: limit }),
  };
}
