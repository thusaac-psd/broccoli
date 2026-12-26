import type { Fragment, ProblemStatus, Span } from '../types.ts';

export function comparingReferences(problem: ProblemStatus) {
  return (
    problem.reference_status === 'queued' ||
    problem.reference_status === 'running'
  );
}

/** What stopped a check: a code the plugin names has words of its own. */
export function runError(t: (key: string) => string, error: string | null) {
  return error === 'timed_out' ? t('dolos.run.timedOut') : error;
}

/** A 0..1 similarity as a whole percent. */
export function percent(similarity: number): number {
  return Math.round(similarity * 100);
}

/**
 * The percent a problem's pairs are flagged from: its own threshold once
 * checked, else the contest's fixed one.
 */
export function flagThreshold(
  overview: {
    flag_threshold: number;
    problems: { problem_id: number; flag_at: number | null }[];
  },
  problemId: number | null | undefined,
): number {
  const own = overview.problems.find((p) => p.problem_id === problemId);
  return own?.flag_at != null ? own.flag_at * 100 : overview.flag_threshold;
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

/**
 * The UTF-16 offsets, inclusive, of a span (byte columns, as the engine
 * reports them) in `source`; with no span, the whole of `lines`, through
 * the last one's newline.
 */
export function spanOffsets(
  source: string,
  lines: [number, number],
  span: Span | undefined,
): [number, number] {
  const starts = [0];
  for (let i = 0; i < source.length; i++) {
    if (source.charCodeAt(i) === 10) starts.push(i + 1);
  }
  const lineEnd = (row: number) =>
    row + 1 < starts.length ? starts[row + 1] - 1 : source.length;
  const at = (row: number, byte: number) => {
    const start = starts[Math.min(Math.max(row, 0), starts.length - 1)];
    const end = lineEnd(row);
    let bytes = 0;
    let i = start;
    while (i < end && bytes < byte) {
      const code = source.codePointAt(i)!;
      bytes += code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4;
      i += code >= 0x10000 ? 2 : 1;
    }
    return i;
  };
  if (span) return [at(span[0], span[1]), at(span[2], span[3])];
  const last = Math.min(lines[1], starts.length) - 1;
  return [starts[Math.max(0, Math.min(lines[0] - 1, last))], lineEnd(last)];
}

/** A source and where a view of it shows each part. */
export interface ShownSource {
  source: string;
  /** The view's lines that show the source's offsets `from..=to`. */
  lines: (from: number, to: number) => [number, number] | null;
}

/**
 * Fragments with their lines as each side's view shows them, so a formatted
 * or expanded view highlights the same code the engine matched.
 */
export function fragmentsInView(
  fragments: Fragment[],
  left: ShownSource,
  right: ShownSource,
): Fragment[] {
  const place = (
    side: ShownSource,
    lines: [number, number],
    span: Span | undefined,
  ): [number, number] => {
    const [from, to] = spanOffsets(side.source, lines, span);
    return side.lines(from, to) ?? lines;
  };
  return fragments.map((fragment) => ({
    ...fragment,
    left: place(left, fragment.left, fragment.left_span),
    right: place(right, fragment.right, fragment.right_span),
  }));
}
