import { useState } from 'react';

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
  /** True while more than `limit` items are shown and the list can collapse. */
  expanded: boolean;
  showMore: () => void;
  showFewer: () => void;
}

/**
 * What a list shows with `visible` items open. A list that would hide a
 * single item shows it: a button costs a row as well.
 */
export function showMoreView<T>(
  items: readonly T[],
  visible: number,
  limit: number,
  step: number | undefined,
): Omit<ShowMoreState<T>, 'showMore' | 'showFewer'> {
  if (step !== undefined && !(Number.isInteger(step) && step > 0)) {
    throw new Error(`show-more step must be a positive integer, got ${step}`);
  }
  const all = items.length <= visible + 1;
  const shown = all ? items : items.slice(0, visible);
  const hidden = items.length - shown.length;
  // A click that would leave one item hidden shows it as well.
  const next = step === undefined || hidden - step <= 1 ? hidden : step;
  return {
    shown,
    hidden,
    next,
    expanded: visible > limit && items.length > limit + 1,
  };
}

/** A list that shows its first `limit` items and reveals the rest on demand. */
export function useShowMore<T>(
  items: readonly T[],
  limit: number,
  { step, resetKey }: ShowMoreOptions = {},
): ShowMoreState<T> {
  const [state, setState] = useState({ key: resetKey, limit, visible: limit });
  let visible = state.visible;
  if (!Object.is(state.key, resetKey) || state.limit !== limit) {
    // Collapse now, and remember the new key so that going back to an earlier
    // one does not bring its old expansion back.
    visible = limit;
    setState({ key: resetKey, limit, visible });
  }
  const view = showMoreView(items, visible, limit, step);
  return {
    ...view,
    showMore: () =>
      setState({
        key: resetKey,
        limit,
        visible: view.shown.length + view.next,
      }),
    showFewer: () => setState({ key: resetKey, limit, visible: limit }),
  };
}
