/**
 * `bytes` as UTF-8 text, or `null` when they are not valid UTF-8. A file
 * saved in a legacy encoding (Excel's plain "CSV" is GBK on a Chinese
 * Windows and Windows-1252 on a Western one) is refused rather than read with
 * U+FFFD in place of every non-ASCII letter, which would store a team name
 * such as `ØUUU` or `第一队` as `�UUU` or `���`.
 */
export function decodeUtf8(bytes: Uint8Array): string | null {
  try {
    return new TextDecoder('utf-8', { fatal: true }).decode(bytes);
  } catch {
    return null;
  }
}

/** The text of an uploaded file, or `null` when it is not UTF-8. */
export async function readUtf8File(file: Blob): Promise<string | null> {
  return decodeUtf8(new Uint8Array(await file.arrayBuffer()));
}
