import { useApiBasePath, useApiFetch } from '@broccoli/web-sdk/api';
import { useLiveQuery } from '@broccoli/web-sdk/live';

import type { Shot } from '../feed/types.ts';

/** What a venue screen shows: the director's Program, or one shot. */
export type VenueItem = { kind: 'program' } | { kind: 'shot'; shot: Shot };

/** The studio's answer to a screen: its name once paired, else its code. */
export interface Hello {
  token: string;
  id: number;
  name: string | null;
  code: string | null;
  showing: VenueItem | null;
  /** The screen's display key, given once: the first ask after pairing. */
  key: string | null;
  /** How long the screen shows its name large for, from now. */
  identify_ms: number;
  /** The contest's title, once the screen is paired. */
  contest_title: string | null;
}

/** What a screen says of itself each time it asks. */
export interface Report {
  width: number;
  height: number;
  /** It hears changes as they happen. */
  live: boolean;
  showing: string;
  /** Why it falls short, when it does: `no-key`, `offline`. */
  fault: string | null;
}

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
export function useVenueHello(contestId: number, report: () => Report) {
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
          }),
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
