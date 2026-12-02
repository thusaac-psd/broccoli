import type { JsonSchemaProperty } from './types';

/** One text file of a `text-file` item: its name and its whole content. */
export interface TextFile {
  filename: string;
  content: string;
}

/** The `format` of an object that holds one text file. */
export const TEXT_FILE_FORMAT = 'text-file';

/** Whether `prop` is an array the settings form edits as text files. */
export function isTextFiles(prop: JsonSchemaProperty): boolean {
  return prop.type === 'array' && prop.items?.format === TEXT_FILE_FORMAT;
}

/** The files a stored value holds; anything else in it reads as none. */
export function textFiles(value: unknown): TextFile[] {
  if (!Array.isArray(value)) return [];
  return value.filter(
    (item): item is TextFile =>
      typeof item === 'object' &&
      item !== null &&
      typeof (item as TextFile).filename === 'string' &&
      typeof (item as TextFile).content === 'string',
  );
}

/**
 * `files` with `picked` added: a picked file whose name is already listed
 * replaces that file in place, so each name stays once, as the schema keys
 * the list by name.
 */
export function withTextFiles(
  files: readonly TextFile[],
  picked: readonly TextFile[],
): TextFile[] {
  const result = [...files];
  for (const file of picked) {
    const at = result.findIndex((f) => f.filename === file.filename);
    if (at >= 0) result[at] = file;
    else result.push(file);
  }
  return result;
}

/**
 * `files` with the file at `index` named `name`; `null` when another file
 * already has that name, as the schema keys the list by name.
 */
export function renamedTextFiles(
  files: readonly TextFile[],
  index: number,
  name: string,
): TextFile[] | null {
  if (files.some((f, i) => i !== index && f.filename === name)) return null;
  return files.map((f, i) => (i === index ? { ...f, filename: name } : f));
}

/** A name for a new file that no listed file has: `untitled.txt`, then `untitled-2.txt`. */
export function newTextFileName(files: readonly TextFile[]): string {
  const taken = new Set(files.map((f) => f.filename));
  for (let n = 1; ; n++) {
    const name = n === 1 ? 'untitled.txt' : `untitled-${n}.txt`;
    if (!taken.has(name)) return name;
  }
}

/**
 * `bytes` as text, or `null` when they are not text: not valid UTF-8, or
 * holding a NUL byte, as a compiled binary does.
 */
export function textOf(bytes: Uint8Array): string | null {
  if (bytes.includes(0)) return null;
  try {
    return new TextDecoder('utf-8', { fatal: true }).decode(bytes);
  } catch {
    return null;
  }
}
