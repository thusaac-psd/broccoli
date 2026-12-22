import { usePluginRoutes } from '@broccoli/web-sdk/api';
import { useMemo } from 'react';

import type { Routes } from '../contract.gen';
import type { OrderRequest, SetupRequest } from '../types.ts';

export const PLUGIN_ID = 'codelink-bracket';

const CONTEST = '/api/plugins/codelink-bracket/contests/{contest_id}';
const MATCH = `${CONTEST}/matches/{match_id}` as const;

export function useBracketApi() {
  const routes = usePluginRoutes<Routes>(PLUGIN_ID);

  return useMemo(
    () => ({
      getBracket: (contestId: number) =>
        routes.get(`${CONTEST}/bracket`, { path: { contest_id: contestId } }),

      getMatch: (contestId: number, matchId: number) =>
        routes.get(MATCH, {
          path: { contest_id: contestId, match_id: matchId },
        }),

      submitOrder: (
        contestId: number,
        matchId: number,
        order: OrderRequest['order'],
      ) =>
        routes.post(`${MATCH}/order`, {
          path: { contest_id: contestId, match_id: matchId },
          body: { order },
        }),

      startMatch: (contestId: number, matchId: number) =>
        routes.post(`${MATCH}/start`, {
          path: { contest_id: contestId, match_id: matchId },
        }),

      /** Awards the match to `winner`, or re-evaluates it now for `null`. */
      forceDecide: (
        contestId: number,
        matchId: number,
        winner: number | null,
      ) =>
        routes.post(`${MATCH}/force-decide`, {
          path: { contest_id: contestId, match_id: matchId },
          body: { winner },
        }),

      getSetup: (contestId: number) =>
        routes.get(`${CONTEST}/setup`, { path: { contest_id: contestId } }),

      setup: (contestId: number, body: SetupRequest) =>
        routes.post(`${CONTEST}/setup`, {
          path: { contest_id: contestId },
          body,
        }),
    }),
    [routes],
  );
}
