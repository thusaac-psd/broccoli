import { useApiBasePath, useApiFetch } from '@broccoli/web-sdk/api';
import { useLiveQuery } from '@broccoli/web-sdk/live';

import type {
  Hello,
  HelloRequest,
  ScreenReport,
  VenueItem,
} from '../contract.gen.ts';

export type { ScreenReport as Report, VenueItem };

/** How often a screen asks while it waits to be paired, and once it is:
    once paired the stream tells it of a change sooner. */
const WAITING_MS = 4_000;
const PAIRED_MS = 15_000;

const tokenKey = (contestId: number) => `broccoli-venue-screen-${contestId}`;
const keyKey = (contestId: number) => `broccoli-venue-key-${contestId}`;

function stored(name: string): string | null {
  try {
    return localStorage.getItem(name);
  } catch {
    return null;
  }
}

function store(name: string, value: string | null) {
  try {
    if (value === null) localStorage.removeItem(name);
    else localStorage.setItem(name, value);
  } catch {
    // A browser that keeps nothing pairs again after a reload.
  }
}

/** The display key this browser was given, kept across reloads and
    server restarts. */
export function storedKey(contestId: number): string | null {
  return stored(keyKey(contestId));
}

/**
 * Asks the studio what this screen shows: once on open, then at its pace,
 * and again when `refetch` is called (the stream says the venue changed).
 * The secret and the key the studio gives are kept in the browser, so a
 * screen that reloads stays paired; a screen the studio no longer knows
 * as paired drops its key. A failed ask keeps the last answer: a screen
 * whose server is away keeps showing what it showed.
 */
export function useVenueHello(contestId: number, report: () => ScreenReport) {
  const base = useApiBasePath();
  const apiFetch = useApiFetch();
  return useLiveQuery<Hello>({
    queryKey: ['studio', 'venue-hello', contestId],
    queryFn: async ({ signal }) => {
      const response = await apiFetch(
        `${base}/p/studio/api/plugins/studio/venue/hello`,
        {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({
            contest_id: contestId,
            token: stored(tokenKey(contestId)),
            report: report(),
          } satisfies HelloRequest),
          cache: 'no-store',
          signal,
        },
      );
      if (!response.ok) throw new Error(`hello ${response.status}`);
      const answer = (await response.json()) as Hello;
      store(tokenKey(contestId), answer.token);
      if (answer.key) store(keyKey(contestId), answer.key);
      else if (!answer.name) store(keyKey(contestId), null);
      return answer;
    },
    pace: (hello) => (hello?.name ? PAIRED_MS : WAITING_MS),
    live: {
      pollOnly:
        'a screen has no sign-in and no key until it is paired; once it is, its own stream asks again on a change',
    },
    retry: false,
    enabled: Number.isFinite(contestId),
  });
}
