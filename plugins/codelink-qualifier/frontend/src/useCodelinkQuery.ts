import { usePluginRoutes } from '@broccoli/web-sdk/api';
import type { ScoreboardPageQuery } from '@broccoli/web-sdk/contest';
import { useLiveQuery } from '@broccoli/web-sdk/live';
import { keepPreviousData } from '@tanstack/react-query';
import { useMemo } from 'react';

import type { Ranking, Routes } from './contract.gen';
import type { ContestInfoResponse } from './types';

const CONTEST = '/api/plugins/codelink-qualifier/contests/{contest_id}';

export function useCodelinkApi() {
  const routes = usePluginRoutes<Routes>('codelink-qualifier');
  return useMemo(
    () => ({
      getContestInfo: (contestId: number) =>
        routes.get(`${CONTEST}/info`, { path: { contest_id: contestId } }),

      /** The page of the standings `query` asks for, ranked by `ranking`. */
      getStandings: (
        contestId: number,
        query: ScoreboardPageQuery & { ranking?: Ranking },
      ) =>
        routes.get(`${CONTEST}/standings`, {
          path: { contest_id: contestId },
          query,
        }),
    }),
    [routes],
  );
}

/** A Codelink answer kept current as often as the organizer set. */
export function useCodelinkQuery<T extends ContestInfoResponse>(
  contestId: number | undefined,
  queryKey: readonly unknown[],
  queryFn: (contestId: number) => Promise<T>,
  autoRefresh = true,
) {
  return useLiveQuery<T>({
    queryKey,
    enabled: !!contestId,
    queryFn: () => queryFn(contestId!),
    // Another page or ranking keeps the board on screen until it arrives.
    placeholderData: keepPreviousData,
    // Polling starts after the server supplies this contest's interval. Zero
    // disables it. Continuing across phase changes includes queued judgements.
    pace: (data) => {
      const seconds = data?.scoreboard_refresh_seconds;
      return autoRefresh && seconds ? seconds * 1000 : false;
    },
    live: {
      pollOnly:
        'the organizer sets how often the board refreshes (scoreboard_refresh_seconds)',
    },
  });
}
