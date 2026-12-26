import type { EditorFile } from './code-editor-draft.ts';

/** Why the server would refuse what a submit or a test run sends. */
export type PayloadRefusal =
  | { kind: 'emptyFile'; filename: string }
  | { kind: 'codeTooLong'; maxBytes: number }
  | { kind: 'caseTooLong'; index: number; maxBytes: number };

const encoder = new TextEncoder();
const bytesOf = (text: string) => encoder.encode(text).length;

/**
 * What the server would refuse of `files`, by its own rule
 * (`validate_code_payload`): an empty file, or more code in all than
 * `maxBytes`.
 */
export function checkCode(
  files: readonly EditorFile[],
  maxBytes: number,
): PayloadRefusal | null {
  const empty = files.find((file) => file.content.length === 0);
  if (empty) return { kind: 'emptyFile', filename: empty.filename };
  const bytes = files.reduce((sum, file) => sum + bytesOf(file.content), 0);
  return bytes > maxBytes ? { kind: 'codeTooLong', maxBytes } : null;
}

/** The first test case whose input or expected output is over `maxBytes`. */
export function checkCases(
  cases: readonly { input: string; expected_output?: string | null }[],
  maxBytes: number,
): PayloadRefusal | null {
  const index = cases.findIndex(
    (tc) =>
      bytesOf(tc.input) > maxBytes ||
      bytesOf(tc.expected_output ?? '') > maxBytes,
  );
  return index < 0 ? null : { kind: 'caseTooLong', index, maxBytes };
}
