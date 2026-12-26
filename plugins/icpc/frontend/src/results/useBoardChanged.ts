import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';
import { useMemo } from 'react';

import { useIcpcApi } from '../hooks/useIcpcApi';
import { boardFingerprint, type ResolverResponse } from './board';

/**
 * How a presenter's page reads the ceremony again: soon after a result, and
 * on a steady poll for what no event tells of (a disqualification). Only the
 * few organizers' pages read it.
 */
export const RESOLVER_PACE_MS = 15_000;

/** Where the ceremony's changes are heard, on `topics`. */
export function resolverLive(
  contestId: number,
  topics: `icpc.${string}` | readonly `icpc.${string}`[],
) {
  return {
    channel: contestChannel(contestId),
    topics,
    minIntervalMs: RESOLVER_PACE_MS,
    livePace: null,
  };
}

/**
 * Whether the results changed since the board under a running presentation
 * (`data`) was taken: a late verdict, a rejudge or a disqualification. The
 * presentation keeps its board, so its presenter is told instead.
 */
export function useBoardChanged(
  contestId: number,
  data: ResolverResponse,
): boolean {
  const api = useIcpcApi();
  const shown = useMemo(() => boardFingerprint(data), [data]);
  const check = useLiveQuery({
    queryKey: ['icpc-resolver-check', contestId, shown],
    queryFn: async () => {
      const now = await api.getResolver(contestId);
      // With a ceremony on the stream the answer is the board it pinned, and
      // the server says whether the results have moved on from it.
      return (
        (now.ceremony?.board_changed ?? false) ||
        boardFingerprint(now) !== shown
      );
    },
    initialData: data.ceremony?.board_changed ?? false,
    staleTime: Infinity,
    gcTime: 0,
    pace: RESOLVER_PACE_MS,
    live: resolverLive(contestId, 'icpc.board'),
  });
  return check.data === true;
}
