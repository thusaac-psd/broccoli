/** What each part already drawn writes out as, kept with it: a part kept
    from read to read is written out once. */
const texts = new WeakMap<object, string>();
/** Each part read, and the part drawn for it: the same read handed over
    again, in a board built afresh around it, is not written out again. */
const drawnFor = new WeakMap<object, unknown>();
function written(part: unknown): string {
  if (typeof part !== 'object' || part === null) return JSON.stringify(part);
  let text = texts.get(part);
  if (text === undefined) {
    text = JSON.stringify(part);
    texts.set(part, text);
  }
  return text;
}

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
  const same = (a: unknown, b: unknown) => {
    if (a === b) return true;
    if (typeof b !== 'object' || b === null) return written(a) === written(b);
    if (drawnFor.has(b)) return drawnFor.get(b) === a;
    const equal = written(a) === JSON.stringify(b);
    if (equal) drawnFor.set(b, a);
    return equal;
  };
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
