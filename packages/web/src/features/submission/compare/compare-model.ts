/**
 * The rules of the submission compare view that do not need React: which
 * side a submission goes on, which files pair up, where the view's links
 * point and how a contestant's attempts are stepped through.
 */

/** A submission as the compare view orders it: by id, which is submit order. */
export interface Attempt {
  id: number;
}

/** The compare page's path for two submissions, older first unless asked. */
export function comparePath(
  a: number,
  b: number | null,
  contestId?: number | null,
): string {
  const base = contestId
    ? `/contests/${contestId}/submissions/compare`
    : '/submissions/compare';
  const params = new URLSearchParams({ a: String(a) });
  if (b !== null) params.set('b', String(b));
  return `${base}?${params.toString()}`;
}

/** Two submission ids in reading order: the older one on the left. */
export function orderPair(x: number, y: number): [number, number] {
  return x <= y ? [x, y] : [y, x];
}

/** A submission's own page, in the contest when the view is in one. */
export function submissionPath(id: number, contestId?: number | null): string {
  return contestId
    ? `/contests/${contestId}/submissions/${id}`
    : `/submissions/${id}`;
}

/** A positive whole id read from text a person typed (`#123` or `123`). */
export function parseSubmissionId(text: string | null): number | null {
  if (text == null) return null;
  const trimmed = text.trim().replace(/^#/, '');
  if (!/^[1-9]\d{0,15}$/.test(trimmed)) return null;
  const id = Number(trimmed);
  return Number.isSafeInteger(id) ? id : null;
}

/**
 * The attempt before `id` in `attempts` (any order): the latest one with a
 * smaller id, or `null` when `id` is the first.
 */
export function previousAttempt<T extends Attempt>(
  attempts: readonly T[],
  id: number,
): T | null {
  let best: T | null = null;
  for (const attempt of attempts) {
    if (attempt.id < id && (best === null || attempt.id > best.id)) {
      best = attempt;
    }
  }
  return best;
}

/**
 * Where stepping one attempt older or newer moves a pair of the same
 * contestant's attempts: both sides shift by one place in submit order, so
 * a pair of consecutive attempts stays consecutive. `null` when that side
 * runs out, or when either id is not among `attempts`.
 */
export function stepPair(
  attempts: readonly Attempt[],
  left: number,
  right: number,
  direction: -1 | 1,
): [number, number] | null {
  const ids = attempts.map((a) => a.id).sort((x, y) => x - y);
  const l = ids.indexOf(left);
  const r = ids.indexOf(right);
  if (l < 0 || r < 0) return null;
  const nl = ids[l + direction];
  const nr = ids[r + direction];
  if (nl === undefined || nr === undefined) return null;
  return [nl, nr];
}

/** A pair's places among the attempts, counted from 1, for "3 → 4 of 7". */
export function attemptNumbers(
  attempts: readonly Attempt[],
  left: number,
  right: number,
): { left: number; right: number; total: number } | null {
  const ids = attempts.map((a) => a.id).sort((x, y) => x - y);
  const l = ids.indexOf(left);
  const r = ids.indexOf(right);
  if (l < 0 || r < 0) return null;
  return { left: l + 1, right: r + 1, total: ids.length };
}

export interface SourceFile {
  filename: string;
  content: string;
}

/** One row of the file list: a file name and its text on each side. */
export interface FilePair {
  filename: string;
  /** `null` when this side has no file of that name. */
  left: string | null;
  right: string | null;
}

/**
 * The files of two submissions paired by name, in the left side's order
 * then the right's new names. A submission of one file each pairs those two
 * whatever their names, since a renamed single file is still the program.
 */
export function pairFiles(
  left: readonly SourceFile[],
  right: readonly SourceFile[],
): FilePair[] {
  if (left.length === 1 && right.length === 1) {
    const [l] = left;
    const [r] = right;
    return [
      {
        filename:
          l.filename === r.filename
            ? l.filename
            : `${l.filename} → ${r.filename}`,
        left: l.content,
        right: r.content,
      },
    ];
  }
  const pairs: FilePair[] = left.map((file) => ({
    filename: file.filename,
    left: file.content,
    right: right.find((r) => r.filename === file.filename)?.content ?? null,
  }));
  for (const file of right) {
    if (!left.some((l) => l.filename === file.filename)) {
      pairs.push({ filename: file.filename, left: null, right: file.content });
    }
  }
  return pairs;
}

/** Line counts of a file pair's change, as `+added −removed` shows them. */
export interface ChangeCount {
  added: number;
  removed: number;
  hunks: number;
}

/** Monaco's line changes summed: an end of 0 means no lines on that side. */
export function countChanges(
  changes: readonly {
    originalStartLineNumber: number;
    originalEndLineNumber: number;
    modifiedStartLineNumber: number;
    modifiedEndLineNumber: number;
  }[],
): ChangeCount {
  let added = 0;
  let removed = 0;
  for (const c of changes) {
    if (c.originalEndLineNumber > 0) {
      removed += c.originalEndLineNumber - c.originalStartLineNumber + 1;
    }
    if (c.modifiedEndLineNumber > 0) {
      added += c.modifiedEndLineNumber - c.modifiedStartLineNumber + 1;
    }
  }
  return { added, removed, hunks: changes.length };
}
