import { useTranslation } from '@broccoli/web-sdk/i18n';

import type { PackageFormatRef } from '@/features/problem-import/api';
import {
  formatKey,
  useFormatTitle,
} from '@/features/problem-import/format-text';

/**
 * Where each package the server reads comes from: what to export from the
 * other system, as its plugin explains it.
 */
export function FormatGuide({
  formats,
}: {
  formats: readonly PackageFormatRef[];
}) {
  const { t, lookup } = useTranslation();
  const title = useFormatTitle();
  return (
    <section aria-labelledby="format-guide" className="space-y-3">
      <h2 id="format-guide" className="text-sm font-medium">
        {t('packageImport.guideTitle')}
      </h2>
      <ul className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
        {formats.map((format) => {
          const hint = lookup(formatKey(format, 'hint'));
          return (
            <li
              key={`${format.plugin_id}/${format.id}`}
              className="rounded-lg border p-3 text-sm"
            >
              <p className="font-medium">{title(format)}</p>
              {hint && <p className="mt-1 text-muted-foreground">{hint}</p>}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
