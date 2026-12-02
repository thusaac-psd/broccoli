import type { Fragment } from '../types.ts';

/** A 0..1 similarity as a whole percent. */
export function percent(similarity: number): number {
  return Math.round(similarity * 100);
}

/** How alarming a similarity is, against the flag threshold in percent. */
export function tone(
  similarity: number,
  flagThreshold: number,
): 'high' | 'flagged' | 'low' {
  const p = similarity * 100;
  if (p >= Math.max(flagThreshold, 90)) return 'high';
  if (p >= flagThreshold) return 'flagged';
  return 'low';
}

export function personName(
  username: string,
  displayName: string | null | undefined,
): string {
  return displayName?.trim() ? displayName : username;
}

/** Fragments in the order they are coloured and listed: longest first. */
export function orderedFragments(fragments: Fragment[]): Fragment[] {
  return [...fragments].sort(
    (a, b) => b.length - a.length || a.left[0] - b.left[0],
  );
}

/**
 * For one side of a pair, the fragment each line belongs to (an index into
 * `fragments`), the longest fragment winning where they overlap.
 */
export function lineFragments(
  fragments: Fragment[],
  side: 'left' | 'right',
  lineCount: number,
): (number | undefined)[] {
  const out: (number | undefined)[] = new Array(lineCount).fill(undefined);
  fragments.forEach((fragment, index) => {
    const [from, to] = fragment[side];
    for (
      let line = Math.max(1, from);
      line <= Math.min(to, lineCount);
      line++
    ) {
      if (out[line - 1] === undefined) out[line - 1] = index;
    }
  });
  return out;
}

/** Highlight colours for fragments, cycled; Tailwind sees them here. */
export const FRAGMENT_COLORS = [
  'bg-amber-200/60 dark:bg-amber-500/25',
  'bg-sky-200/60 dark:bg-sky-500/25',
  'bg-emerald-200/60 dark:bg-emerald-500/25',
  'bg-fuchsia-200/60 dark:bg-fuchsia-500/25',
  'bg-orange-200/60 dark:bg-orange-500/25',
  'bg-indigo-200/60 dark:bg-indigo-500/25',
] as const;

export const FRAGMENT_SWATCHES = [
  'bg-amber-400',
  'bg-sky-400',
  'bg-emerald-400',
  'bg-fuchsia-400',
  'bg-orange-400',
  'bg-indigo-400',
] as const;

export function fragmentColor(index: number): string {
  return FRAGMENT_COLORS[index % FRAGMENT_COLORS.length];
}

export function fragmentSwatch(index: number): string {
  return FRAGMENT_SWATCHES[index % FRAGMENT_SWATCHES.length];
}
