import type { Fragment, ProblemStatus } from '../types.ts';

export function comparingReferences(problem: ProblemStatus) {
  return (
    problem.reference_status === 'queued' ||
    problem.reference_status === 'running'
  );
}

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

/**
 * A source's lines as an editor shows them: a CRLF line keeps no `\r`, and
 * the newline that ends the file starts no empty last line.
 */
export function sourceLines(source: string): string[] {
  const lines = source.split('\n').map((line) => line.replace(/\r$/, ''));
  if (lines.length > 1 && lines[lines.length - 1] === '') lines.pop();
  return lines;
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

/** A run of shown lines, or a run of unmatched lines folded away. */
export type LineSegment = {
  kind: 'lines' | 'fold';
  /** Zero-based, inclusive. */
  from: number;
  /** Zero-based, inclusive. */
  to: number;
};

/**
 * Folds every unmatched run longer than `minFold` lines, keeping `context`
 * lines next to each match, so a long file shows its matches and not pages of
 * code nobody shares. Matched lines are never folded.
 */
export function foldLines(
  owners: (number | undefined)[],
  context = 3,
  minFold = 8,
): LineSegment[] {
  const total = owners.length;
  const keep: boolean[] = new Array(total).fill(false);
  owners.forEach((owner, i) => {
    if (owner === undefined) return;
    for (
      let j = Math.max(0, i - context);
      j <= Math.min(total - 1, i + context);
      j++
    ) {
      keep[j] = true;
    }
  });
  const out: LineSegment[] = [];
  let i = 0;
  while (i < total) {
    let j = i;
    while (j + 1 < total && keep[j + 1] === keep[i]) j++;
    const kind = !keep[i] && j - i + 1 >= minFold ? 'fold' : 'lines';
    const last = out[out.length - 1];
    if (kind === 'lines' && last?.kind === 'lines') last.to = j;
    else out.push({ kind, from: i, to: j });
    i = j + 1;
  }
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

/** Elapsed time on the contestant's own clock. Long contests can exceed one day. */
export function elapsedTime(ms: number): string {
  const seconds = Math.floor(Math.abs(ms) / 1000);
  return (
    (ms < 0 ? '−' : '+') +
    [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60]
      .map((n) => String(n).padStart(2, '0'))
      .join(':')
  );
}
