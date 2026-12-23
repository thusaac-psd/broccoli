// Where the rows of a scoreboard page stood before a refresh, kept apart
// from React so it unit-tests.

/**
 * The place each row of `order` moves from, by team, on a page that showed
 * `before`. A team the page did not show climbed onto it, so it starts below
 * the last place. One that stands above every team the page kept was pushed
 * down from the page before, so on a later page it has no place to move
 * from: the rows moving down uncover it. A page that kept no team moves
 * nothing.
 */
export function placesBefore(
  before: readonly number[],
  order: readonly number[],
  firstPage: boolean,
): Map<number, number> {
  const had = new Map(before.map((id, place) => [id, place]));
  const firstKept = order.findIndex((id) => had.has(id));
  const from = new Map<number, number>();
  if (firstKept < 0) return from;
  let below = order.length;
  order.forEach((id, place) => {
    const old = had.get(id);
    if (old !== undefined) from.set(id, old);
    else if (firstPage || place > firstKept) from.set(id, below++);
  });
  return from;
}
