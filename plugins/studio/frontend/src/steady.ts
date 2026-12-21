/**
 * A board read again, with every part that did not change since `before`
 * kept as the object already drawn: a feed is read every few seconds, and
 * a part that is the same object is not drawn again. A board that did not
 * change at all is `before` itself.
 */
export function steady<
  T extends { rows: { user_id: number }[]; problems: unknown },
>(before: T | null, after: T): T {
  if (!before) return after;
  const same = (a: unknown, b: unknown) =>
    a === b || JSON.stringify(a) === JSON.stringify(b);
  const had = new Map(before.rows.map((row) => [row.user_id, row]));
  let changed = before.rows.length !== after.rows.length;
  const rows = after.rows.map((row, i) => {
    const old = had.get(row.user_id);
    const kept = old && same(old, row) ? old : row;
    if (kept !== before.rows[i]) changed = true;
    return kept;
  });
  const problems = same(before.problems, after.problems)
    ? before.problems
    : after.problems;
  if (problems !== before.problems) changed = true;
  const rest = (board: T) => ({ ...board, rows: null, problems: null });
  if (!changed && same(rest(before), rest(after))) return before;
  return { ...after, rows, problems };
}
