import { sourceLines } from './format.ts';

type Row = [number | null, number | null];

/** Align equal lines, padding each changed hunk so the next match lines up.
 * Trim common ends before LCS. Large rewrites use a bounded lookahead
 * instead of allocating a quadratic table for a submitted file. */
export function lineChanges(before: string, after: string): Row[] {
  const a = sourceLines(before),
    b = sourceLines(after);
  const rows: Row[] = [];
  let i = 0,
    j = 0;
  let n = a.length,
    m = b.length;
  while (i < n && j < m && a[i] === b[j]) rows.push([++i, ++j]);
  while (n > i && m > j && a[n - 1] === b[m - 1]) {
    n--;
    m--;
  }
  const width = m - j + 1;
  const size = (n - i + 1) * width;
  const lengths = size <= 2_000_000 ? new Uint32Array(size) : null;
  const base = i * width + j;
  if (lengths) {
    for (let x = n - 1; x >= i; x--)
      for (let y = m - 1; y >= j; y--) {
        const k = x * width + y - base;
        lengths[k] =
          a[x] === b[y]
            ? 1 + lengths[k + width + 1]
            : Math.max(lengths[k + width], lengths[k + 1]);
      }
  }
  let left = i,
    right = j;
  function flush() {
    while (left < i || right < j)
      rows.push([left < i ? ++left : null, right < j ? ++right : null]);
  }
  while (i < n && j < m) {
    if (a[i] === b[j]) {
      flush();
      rows.push([++i, ++j]);
      left = i;
      right = j;
    } else if (lengths) {
      const k = i * width + j - base;
      if (lengths[k + width] >= lengths[k + 1]) i++;
      else j++;
    } else if (a[i + 1] === b[j]) i++;
    else if (a[i] === b[j + 1]) j++;
    else {
      i++;
      j++;
    }
  }
  i = n;
  j = m;
  flush();
  while (i < a.length) rows.push([++i, ++j]);
  return rows;
}
