// What the import page decides for each package, apart from React: which
// statement it imports, what it is called in a contest, where it stands,
// and what the batch can do.

import { nextProblemLabel } from '../contest/utils/problem-label.ts';

/** The language tag's primary subtag, lowercased: `zh` of `zh-CN`. */
function primary(tag: string): string {
  return tag.split('-')[0].toLowerCase();
}

/**
 * The statement a package imports: `wanted` when it has one, else the one
 * in the UI language (an exact tag, then the same primary language), else
 * English, else its first.
 */
export function statementLanguage(
  available: readonly string[],
  wanted: string | undefined,
  uiLocale: string,
): string | undefined {
  const exact = (tag: string) =>
    available.find((a) => a.toLowerCase() === tag.toLowerCase());
  const sameLanguage = (tag: string) =>
    available.find((a) => primary(a) === primary(tag));
  return (
    (wanted && exact(wanted)) ||
    exact(uiLocale) ||
    sameLanguage(uiLocale) ||
    sameLanguage('en') ||
    available[0]
  );
}

/** Where one package of the batch stands. */
export type PackageStage =
  | { kind: 'uploading' }
  | { kind: 'unreadable'; message: string }
  | { kind: 'reviewing' }
  | { kind: 'importing' }
  | { kind: 'imported'; problemId: number; warning?: string }
  | { kind: 'importFailed'; message: string };

/** How a reviewed package reads at a glance. */
export type Readiness = 'blocked' | 'attention' | 'clean';

export interface NoteLike {
  level: 'info' | 'warning' | 'error';
}

/**
 * `blocked` when the package cannot import, `attention` when it imports
 * with warnings a setter should read, `clean` otherwise.
 */
export function readiness(
  importable: boolean,
  notes: readonly NoteLike[],
): Readiness {
  if (!importable) return 'blocked';
  return notes.some((n) => n.level === 'warning') ? 'attention' : 'clean';
}

/** The labels a batch takes in a contest, in order, after `used`. */
export function batchLabels(
  used: ReadonlySet<string>,
  count: number,
): string[] {
  const taken = new Set(used);
  const labels: string[] = [];
  for (let i = 0; i < count; i += 1) {
    const label = nextProblemLabel(taken);
    labels.push(label);
    if (label) taken.add(label);
  }
  return labels;
}

/** The labels of a batch that clash: with the contest's or each other. */
export function clashingLabels(
  used: ReadonlySet<string>,
  labels: readonly string[],
): Set<string> {
  const seen = new Set<string>();
  const clashes = new Set<string>();
  for (const raw of labels) {
    const label = raw.trim();
    if (!label) continue;
    if (used.has(label) || seen.has(label)) clashes.add(label);
    seen.add(label);
  }
  return clashes;
}

/** `bytes` as a short size: `512 B`, `3.4 MB`. */
export function fileSize(bytes: number): string {
  const units = ['B', 'KB', 'MB', 'GB'];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const shown =
    unit === 0 || value >= 10 ? Math.round(value) : value.toFixed(1);
  return `${shown} ${units[unit]}`;
}

/**
 * Notes of the same kind, in the order their first one came: a package
 * missing three hundred files reads as one row, not three hundred.
 */
export function groupNotes<T extends NoteLike & { key: string }>(
  notes: readonly T[],
): T[][] {
  const groups = new Map<string, T[]>();
  for (const note of notes) {
    const id = `${note.level}:${note.key}`;
    const group = groups.get(id);
    if (group) group.push(note);
    else groups.set(id, [note]);
  }
  return [...groups.values()];
}

/** The shelves a long batch is sorted onto when the setter filters it. */
export type PackageShelf = 'needsLook' | 'ready' | 'imported' | 'other';

/**
 * Where a package belongs when the batch is filtered: `needsLook` for one
 * that cannot import, failed, or has warnings to read.
 */
export function packageShelf(
  stage: PackageStage,
  importable: boolean | undefined,
  notes: readonly NoteLike[],
  skipped: boolean,
): PackageShelf {
  switch (stage.kind) {
    case 'imported':
      return 'imported';
    case 'unreadable':
    case 'importFailed':
      return 'needsLook';
    case 'reviewing':
      if (skipped) return 'other';
      return readiness(importable ?? false, notes) === 'clean'
        ? 'ready'
        : 'needsLook';
    case 'uploading':
    case 'importing':
      return 'other';
  }
}

/** Whether `query` finds a package by its title or its file's name. */
export function packageMatches(
  query: string,
  ...names: readonly (string | undefined)[]
): boolean {
  const wanted = query.trim().toLowerCase();
  if (!wanted) return true;
  return names.some((name) => name?.toLowerCase().includes(wanted));
}

/** What a package is called: its statement's title, else its own, else its file. */
export function packageTitle(
  preview:
    | {
        title?: string | null;
        statements: readonly { language: string; title?: string | null }[];
      }
    | undefined,
  language: string | undefined,
  fileName: string,
): string {
  const statement = preview?.statements.find((s) => s.language === language);
  return statement?.title || preview?.title || fileName;
}
