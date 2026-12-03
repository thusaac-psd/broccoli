/**
 * The locale the UI speaks: the one the user picked (`chosen`), else the
 * first of the browser's languages (`preferred`, as `navigator.languages`
 * orders them) that the UI has, else `fallback`.
 *
 * A browser language matches a locale of `available` with the same tag,
 * case aside, or failing that one in the same language (`zh` and `zh-TW`
 * match `zh-CN`), so a reader gets their own language before the default.
 *
 * The page's first script runs this function's source before the app loads,
 * to set the document's language, so it refers to nothing outside itself.
 */
export function pickLocale(
  chosen: string | null | undefined,
  preferred: readonly string[],
  available: readonly string[],
  fallback: string,
): string {
  if (chosen && chosen !== 'undefined') return chosen;
  const language = (tag: string) => tag.split('-')[0].toLowerCase();
  for (const tag of preferred) {
    const lower = tag.toLowerCase();
    const exact = available.find((locale) => locale.toLowerCase() === lower);
    if (exact) return exact;
    const near = available.find((locale) => language(locale) === language(tag));
    if (near) return near;
  }
  return fallback;
}
