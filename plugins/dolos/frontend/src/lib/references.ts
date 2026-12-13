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

/** Submission language ids by file extension, as the standard languages name them. */
const LANGUAGE_BY_EXTENSION: Record<string, string> = {
  c: 'c',
  cpp: 'cpp',
  cc: 'cpp',
  cxx: 'cpp',
  'c++': 'cpp',
  h: 'cpp',
  hpp: 'cpp',
  py: 'python3',
  java: 'java',
  kt: 'kotlin',
  rs: 'rust',
  go: 'go',
  pas: 'pascal',
  pp: 'pascal',
  js: 'javascript',
};

/** The submission language a code file is written in, from its name. */
export function languageForFile(name: string): string | undefined {
  const dot = name.lastIndexOf('.');
  if (dot < 0) return undefined;
  return LANGUAGE_BY_EXTENSION[name.slice(dot + 1).toLowerCase()];
}

/** The commands that run the generator for a contest, for a shell. */
export function generatorCommands(
  contestId: number,
  shell: 'posix' | 'powershell',
): string {
  const problems = `contest-${contestId}-problems.json`;
  const out = `contest-${contestId}-references.json`;
  if (shell === 'powershell') {
    return [
      'git clone https://github.com/thusaac-psd/broccoli.git',
      'cd broccoli; pnpm install',
      '',
      '$env:ANTHROPIC_API_KEY = "..."',
      '$env:DEEPSEEK_API_KEY = "..."',
      '',
      'pnpm --filter @broccoli/dolos-reference-generator generate -- `',
      `  --problems "$HOME\\Downloads\\${problems}" \``,
      '  --pdf "$HOME\\Downloads\\statements.pdf" --pdf-password "PASSWORD" `',
      `  --out "$HOME\\Downloads\\${out}"`,
    ].join('\n');
  }
  return [
    'git clone https://github.com/thusaac-psd/broccoli.git',
    'cd broccoli && pnpm install',
    '',
    'export ANTHROPIC_API_KEY=...',
    'export DEEPSEEK_API_KEY=...',
    '',
    'pnpm --filter @broccoli/dolos-reference-generator generate -- \\',
    `  --problems ~/Downloads/${problems} \\`,
    '  --pdf ~/Downloads/statements.pdf --pdf-password "PASSWORD" \\',
    `  --out ~/Downloads/${out}`,
  ].join('\n');
}
