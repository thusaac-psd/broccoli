import { usePluginRoutes } from '@broccoli/web-sdk/api';
import type { ScoreboardPageQuery } from '@broccoli/web-sdk/contest';
import { useMemo } from 'react';

import type { CeremonyWrite, Routes } from '../contract.gen';

const CONTEST = '/api/plugins/icpc/contests/{contest_id}';

export function useIcpcApi() {
  const routes = usePluginRoutes<Routes>('icpc');

  return useMemo(
    () => ({
      getContestInfo: (contestId: number) =>
        routes.get(`${CONTEST}/info`, { path: { contest_id: contestId } }),

      /** The page of the standings `query` asks for (`useScoreboardPaging`). */
      getStandings: (contestId: number, query: ScoreboardPageQuery) =>
        routes.get(`${CONTEST}/standings`, {
          path: { contest_id: contestId },
          query,
        }),

      /** Every try one team made on the problem labelled `label`. */
      getAttempts: (contestId: number, userId: number, label: string) =>
        routes.get(`${CONTEST}/attempts/{user_id}/{label}`, {
          path: { contest_id: contestId, user_id: userId, label },
        }),

      getResolver: (contestId: number) =>
        routes.get(`${CONTEST}/resolver`, { path: { contest_id: contestId } }),

      /** Starts, moves or stops the ceremony on air. */
      writeCeremony: (contestId: number, body: CeremonyWrite) =>
        routes.post(`${CONTEST}/ceremony`, {
          path: { contest_id: contestId },
          body,
        }),

      reveal: (contestId: number) =>
        routes.post(`${CONTEST}/reveal`, { path: { contest_id: contestId } }),
    }),
    [routes],
  );
}
