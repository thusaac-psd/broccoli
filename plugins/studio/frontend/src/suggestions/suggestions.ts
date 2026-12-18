// The director's suggestions: the ranked list the engine posts and studio
// serves to staff (`GET …/suggestions`). The engine ranks; a reader shows the
// list in its order and names each reason in its own language. Kept apart
// from React so it unit-tests.
import type { Shot } from '../feed/types.ts';

/**
 * Why a suggestion is worth a cut, as the engine writes it: a message key
 * and its values, with teams by user id. Auto's note carries the same.
 */
export type Reason =
  | { key: 'first-solve'; team: number; problem: string }
  | { key: 'new-leader'; team: number }
  | {
      key: 'overtake';
      team: number;
      place: number;
      from: number;
      tied: boolean;
    }
  | {
      key: 'solve-after-misses';
      team: number;
      problem: string;
      misses: number;
    }
  | { key: 'top-ten'; team: number; place: number }
  | { key: 'solve'; team: number; problem: string; misses: number }
  | { key: 'freeze-soon'; minutes: number }
  | { key: 'about-to-pass'; team: number; problem: string; passes: number }
  | { key: 'waiting'; team: number; problem: string }
  | { key: 'many-tries'; team: number; problem: string; tries: number }
  | { key: 'working'; team: number; problem: string };

/** One suggestion, best first in its list. */
export interface Suggestion {
  /** Stable while the story lasts. */
  id: string;
  shot: Shot;
  reason: Reason;
  stakes: 'high' | 'normal' | 'filler';
  /** Contest seconds after which the story is no news. */
  expires_at_seconds: number;
}

/** The list as studio serves it. */
export interface Served {
  version: number;
  /** No post for `STALE_MS` by the server's clock: the list is empty. */
  stale: boolean;
  /** Milliseconds since the last post; none before the first. */
  heard_ms_ago?: number | null;
  engine?: string | null;
  list: Suggestion[];
}

/**
 * How long a list stands without a post: three of the engine's 2-second
 * heartbeats, as studio counts it (`STALE_MS` in the engine crate).
 */
export const STALE_MS = 6_000;

/** The most suggestions a list holds, each with its number key. */
export const MAX_SUGGESTIONS = 5;

/** The team a reason is about, if one. */
export function reasonTeam(reason: Reason): number | null {
  return reason.key === 'freeze-soon' ? null : reason.team;
}

/** The team a suggestion shows: its shot's, else its reason's. */
export function suggestionTeam(suggestion: Suggestion): number | null {
  const team = suggestion.shot.params.team;
  if (suggestion.shot.scene === 'team' && typeof team === 'number') {
    return team;
  }
  return reasonTeam(suggestion.reason);
}

/**
 * Where the suggestions stand for a reader: `live` with the list;
 * `stopped` once a list was posted but none for `STALE_MS`; `never` while
 * nothing has run. `sinceMs` says how long ago the last post was, counted
 * on the reader's own timer from the answer it read (`readAtMs`, on the
 * same timer as `nowMs`), so the state moves on even when reads stop.
 */
export type SuggestionsState =
  | { state: 'live'; list: Suggestion[] }
  | { state: 'stopped'; sinceMs: number }
  | { state: 'never' };

export function suggestionsState(
  served: Served | null,
  readAtMs: number,
  nowMs: number,
): SuggestionsState | null {
  if (!served) return null;
  const heard = served.heard_ms_ago;
  if (heard === null || heard === undefined) return { state: 'never' };
  const sinceMs = heard + Math.max(0, nowMs - readAtMs);
  if (served.stale || sinceMs > STALE_MS) return { state: 'stopped', sinceMs };
  return { state: 'live', list: served.list.slice(0, MAX_SUGGESTIONS) };
}
