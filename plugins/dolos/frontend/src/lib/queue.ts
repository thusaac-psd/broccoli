/**
 * The results a reviewer steps through: those listed when they opened the
 * first one, then those the list has shown since. A decision takes a result
 * out of an "unreviewed" list and brings the next page's into it, so the
 * list alone would lose the reviewer's place.
 */
export function extendQueue(
  queue: readonly number[],
  listed: readonly number[],
): number[] {
  const known = new Set(queue);
  return [...queue, ...listed.filter((id) => !known.has(id))];
}

/** The results before and after `open` in the queue. */
export function neighbours(
  queue: readonly number[],
  open: number | null,
): { prev?: number; next?: number } {
  const at = open === null ? -1 : queue.indexOf(open);
  return at < 0 ? {} : { prev: queue[at - 1], next: queue[at + 1] };
}
