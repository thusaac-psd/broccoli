import { useCallback, useState } from 'react';

/**
 * How many of `total` items a list shows when it allows `limit`: all of them
 * when no more than `slack` would stay hidden, since a "show 2 more" button
 * costs the reviewer more than the two rows.
 */
export function shownCount(
  total: number,
  limit: number,
  slack: number,
): number {
  return total - limit <= slack ? total : limit;
}

/**
 * A long list shown `step` items at a time. `reveal(index)` widens it to
 * include an item a jump points at, so a jump never lands on a hidden row.
 */
export function useShowMore<T>(items: readonly T[], step: number) {
  const [limit, setLimit] = useState(step);
  const count = shownCount(items.length, limit, Math.ceil(step / 5));
  const hidden = items.length - count;
  return {
    visible: count === items.length ? items : items.slice(0, count),
    hidden,
    next: Math.min(step, hidden),
    expanded: limit > step,
    more: useCallback(() => setLimit((l) => l + step), [step]),
    all: useCallback(() => setLimit(Number.POSITIVE_INFINITY), []),
    fewer: useCallback(() => setLimit(step), [step]),
    reveal: useCallback(
      (index: number) =>
        setLimit((l) => (index < l ? l : Math.ceil((index + 1) / step) * step)),
      [step],
    ),
  };
}

export type ShowMoreState = ReturnType<typeof useShowMore>;
