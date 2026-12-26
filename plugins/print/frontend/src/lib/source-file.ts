/** What a contestant's source file may weigh: more than any printout takes. */
export const MAX_FILE_BYTES = 4_000_000;

const PDF = '%PDF-';

/**
 * The text of a source file's `bytes`, or null when they are no text: a PDF,
 * a program, a picture. Editors on Chinese Windows save GBK, which GB18030
 * covers, and its bytes are hardly ever valid UTF-8, so UTF-8 is tried first.
 */
export function decodeSource(bytes: Uint8Array): string | null {
  if (bytes.includes(0)) return null;
  for (const encoding of ['utf-8', 'gb18030']) {
    try {
      const text = new TextDecoder(encoding, { fatal: true }).decode(bytes);
      return text.startsWith(PDF) ? null : text;
    } catch {
      // Not in this encoding.
    }
  }
  return null;
}

const LANGUAGE_OF = new Map([
  ['c', 'c'],
  ['cc', 'cpp'],
  ['cpp', 'cpp'],
  ['cxx', 'cpp'],
  ['h', 'cpp'],
  ['hh', 'cpp'],
  ['hpp', 'cpp'],
  ['py', 'python3'],
  ['java', 'java'],
  ['kt', 'kotlin'],
  ['kts', 'kotlin'],
  ['rs', 'rust'],
  ['go', 'go'],
  ['js', 'javascript'],
  ['mjs', 'javascript'],
  ['cjs', 'javascript'],
]);

/** The language a file is highlighted as, by its extension. */
export function languageOfFile(filename: string): string {
  const extension = filename.split('.').slice(1).pop()?.toLowerCase() ?? '';
  return LANGUAGE_OF.get(extension) ?? 'text';
}
