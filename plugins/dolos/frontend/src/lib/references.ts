import type { NewReference } from '../types.ts';

/** At most this many references go in one request, as the server takes. */
export const ADD_BATCH = 500;

/** Why a references file can't be read. */
export type ParseFailure =
  | { kind: 'json' }
  | { kind: 'shape' }
  | { kind: 'entry'; index: number };

/**
 * The references in a file the generator wrote: `{ "references": [...] }`,
 * or the bare array. Every entry needs a problem id, a language and source;
 * a label is optional.
 */
export function parseReferences(
  text: string,
):
  | { ok: true; references: NewReference[] }
  | { ok: false; error: ParseFailure } {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return { ok: false, error: { kind: 'json' } };
  }
  const list = Array.isArray(value)
    ? value
    : value !== null &&
        typeof value === 'object' &&
        Array.isArray((value as { references?: unknown }).references)
      ? (value as { references: unknown[] }).references
      : null;
  if (list === null) return { ok: false, error: { kind: 'shape' } };
  const references: NewReference[] = [];
  for (const [index, entry] of list.entries()) {
    if (entry === null || typeof entry !== 'object') {
      return { ok: false, error: { kind: 'entry', index } };
    }
    const e = entry as Record<string, unknown>;
    if (
      !Number.isInteger(e.problem_id) ||
      typeof e.language !== 'string' ||
      !e.language.trim() ||
      typeof e.source !== 'string' ||
      !e.source.trim() ||
      (e.label !== undefined && typeof e.label !== 'string')
    ) {
      return { ok: false, error: { kind: 'entry', index } };
    }
    references.push({
      problem_id: e.problem_id as number,
      language: e.language.trim(),
      label: typeof e.label === 'string' ? e.label : '',
      source: e.source,
    });
  }
  return { ok: true, references };
}

/** `items` in runs of at most `size`. */
export function batches<T>(items: readonly T[], size: number): T[][] {
  const out: T[][] = [];
  for (let i = 0; i < items.length; i += size) {
    out.push(items.slice(i, i + size));
  }
  return out;
}
