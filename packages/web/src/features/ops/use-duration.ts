import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useCallback } from 'react';

import { durationParts } from './alerts';

/** Formats a number of seconds as "42s", "3m 5s" or "2h 1m", translated. */
export function useDuration(): (seconds: number) => string {
  const { t } = useTranslation();
  return useCallback(
    (seconds: number) => {
      const { key, ...params } = durationParts(seconds);
      return t(key, params);
    },
    [t],
  );
}
