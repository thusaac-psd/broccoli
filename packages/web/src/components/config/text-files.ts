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
