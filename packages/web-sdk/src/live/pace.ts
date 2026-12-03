/**
 * How many times slower a view polls while it hears of changes live: the
 * poll only catches what an event missed.
 */
export const LIVE_POLL_FACTOR = 10;

/**
 * The pace of a view that polls at `pace`, given whether it hears of
 * changes live: much slower while it does, as usual while it does not.
 */
export function livePace<P extends number | false>(live: boolean, pace: P): P {
  if (pace === false || !live) return pace;
  return ((pace as number) * LIVE_POLL_FACTOR) as P;
}
