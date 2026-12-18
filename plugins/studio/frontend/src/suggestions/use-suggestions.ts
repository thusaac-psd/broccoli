import { useQueryState } from '@broccoli/web-sdk/hooks';
import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';
import { useRef } from 'react';

import { useStudioApi } from '../console/api.ts';
import { type SuggestionsState, suggestionsState } from './suggestions.ts';

/** How often the list is read besides the announcement of each change. */
const POLL_MS = 2_000;

/**
 * The director's suggestions for staff: read on each announced change and
 * every `POLL_MS`, live or not, and counted stopped on this page's own timer
 * (`performance.now()`), so a list that stops arriving shows as stopped
 * even while reads fail. The caller renders at least once a second. Null
 * until the first answer.
 */
export function useSuggestions(contestId: number): SuggestionsState | null {
  const studio = useStudioApi(contestId);
  const query = useLiveQuery({
    queryKey: ['studio', String(contestId), 'suggestions'],
    queryFn: studio.suggestions,
    pace: POLL_MS,
    live: {
      channel: contestChannel(contestId),
      topics: 'studio.suggestions',
      spreadMs: 0,
      // How long ago the director posted moves with time, and a heartbeat
      // that changes nothing is announced to no one: the pace holds while
      // the stream is live, or the list reads as stopped between changes.
      livePace: null,
    },
    placeholderData: (previous) => previous,
    structuralSharing: false,
  });
  const state = useQueryState(query);
  const served = state.status === 'data' ? state.data : null;
  // When this page last read an answer, on its own timer. Every successful
  // read is a new answer (no structural sharing), even one equal to the last.
  const readAt = useRef<{ at: number; served: unknown }>({
    at: 0,
    served: null,
  });
  if (readAt.current.served !== served) {
    readAt.current = { at: performance.now(), served };
  }
  return suggestionsState(served, readAt.current.at, performance.now());
}
