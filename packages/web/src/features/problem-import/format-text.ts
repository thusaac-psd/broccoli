import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useCallback } from 'react';

import type { PackageFormatRef } from '@/features/problem-import/api';

/** The key of a format's `title` or `hint` in its plugin's pack. */
export function formatKey(
  format: PackageFormatRef,
  part: 'title' | 'hint',
): string {
  return [format.plugin_id, 'packageFormat', format.id, part].join('.');
}

/** A format's name as its plugin words it, else its id. */
export function useFormatTitle(): (format: PackageFormatRef) => string {
  const { lookup } = useTranslation();
  return useCallback(
    (format) => lookup(formatKey(format, 'title')) ?? format.id,
    [lookup],
  );
}

/** A statement language's name in the UI language, else its tag. */
export function useLanguageName(): (tag: string) => string {
  const { locale } = useTranslation();
  return useCallback(
    (tag) => {
      try {
        return (
          new Intl.DisplayNames([locale], { type: 'language' }).of(tag) ?? tag
        );
      } catch {
        // A tag Intl does not know reads as written.
        return tag;
      }
    },
    [locale],
  );
}
