/** `text` percent-decoded, or as it is when it is not percent-encoded. */
function decoded(text: string): string {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

/**
 * The name a `Content-Disposition` header gives its file, or null without
 * one. `filename*` holds the whole name, percent-encoded; the plain
 * `filename` beside it is only its ASCII part, never encoded, so a `%` in it
 * is a `%`.
 */
export function dispositionFilename(header: string | null): string | null {
  if (!header) return null;
  const encoded = /;\s*filename\*\s*=\s*UTF-8'[^']*'([^;\s]+)/i.exec(header);
  if (encoded) return decoded(encoded[1]);
  const plain = /;\s*filename\s*=\s*(?:"([^"]*)"|([^;\s]+))/i.exec(header);
  return plain?.[1] || plain?.[2] || null;
}
