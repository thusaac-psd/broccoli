/** A language's name in that language ("English", "中文（中国）"). */
export function localeLabel(locale: string): string {
  try {
    return (
      new Intl.DisplayNames([locale], { type: 'language' }).of(locale) ?? locale
    );
  } catch {
    return locale;
  }
}
