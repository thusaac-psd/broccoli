import { useApiClient } from '@broccoli/web-sdk/api';
import {
  PLUGIN_OUTAGE_POLL_MS,
  type Registries,
  registriesQuery,
} from '@broccoli/web-sdk/hooks';
import { SITE_CHANNEL, useLiveQuery } from '@broccoli/web-sdk/live';
import { useQuery } from '@tanstack/react-query';
import { useCallback } from 'react';

import {
  languagesClosed,
  problemLanguages,
  type ProblemSubmitInputs,
} from '../utils/submit-closure.ts';
import { supportedLanguages } from '../utils/supported-languages.ts';

/**
 * The languages the server can take work in now, read from the one
 * registries query (`registriesQuery`), so every reader on a page shares one
 * request and one invalidation.
 */
export function useSupportedLanguages() {
  return useQuery({
    ...registriesQuery(useApiClient()),
    select: supportedLanguages,
  });
}

/**
 * The languages `problem` takes work in (`problemLanguages`), from the same
 * registries query. A server that loads or drops a language tells
 * `registries`, so a language plugin enabled again opens the editor without
 * a reload; while one is closed or none is open, the registries are also
 * asked for again at the outage pace (slowly while live). The problem's own
 * answer is read by its view (`problemClosed`).
 */
export function useProblemLanguages(problem: ProblemSubmitInputs | undefined) {
  const select = useCallback(
    (registries: Registries) =>
      problemLanguages(supportedLanguages(registries), problem),
    [problem],
  );
  const registries = registriesQuery(useApiClient());
  return useLiveQuery({
    ...registries,
    select,
    pace: (data: Registries | undefined) =>
      data && languagesClosed(select(data)) ? PLUGIN_OUTAGE_POLL_MS : false,
    live: {
      channel: SITE_CHANNEL,
      topics: 'registries',
      invalidates: registries.queryKey,
    },
  });
}
