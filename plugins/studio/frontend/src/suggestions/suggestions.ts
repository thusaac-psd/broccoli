// The director's suggestions: the ranked list the engine posts and studio
// serves to staff (`GET …/suggestions`). The engine ranks; a reader shows the
// list in its order and names each reason in its own language. Kept apart
// from React so it unit-tests.
import {
  LIMITS,
  type Reason,
  type Served,
  type Suggestion,
} from '../contract.gen.ts';

export type { Reason, Served, Suggestion };

/**
 * How long a list stands without a post: three of the engine's 2-second
 * heartbeats.
 */
export const STALE_MS = LIMITS.SUGGESTIONS_STALE_MS;

/** The most suggestions a list holds, each with its number key. */
export const MAX_SUGGESTIONS = LIMITS.SUGGESTIONS_SERVED;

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
