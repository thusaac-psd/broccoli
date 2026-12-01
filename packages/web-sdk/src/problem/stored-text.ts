import type { components } from '@/api/schema';

/**
 * A body the server keeps in storage (test case input and expected output):
 * its text, or why there is none to show (binary, or missing from storage).
 */
export type StoredText = components['schemas']['StoredText'];

/** The text of a stored body, or `undefined` when it has none. */
export function storedTextOf(
  body: StoredText | null | undefined,
): string | undefined {
  return body?.state === 'text' ? body.text : undefined;
}

/** The message key that says why a stored body shows no text. */
export function storedTextStateKey(
  body: StoredText,
): 'storage.binary' | 'storage.missingFromStorage' | null {
  switch (body.state) {
    case 'text':
      return null;
    case 'binary':
      return 'storage.binary';
    case 'missing_from_storage':
      return 'storage.missingFromStorage';
  }
}
