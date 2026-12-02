import { usePluginApi } from '@broccoli/web-sdk/api';
import { useMemo } from 'react';

import type { IcpcContestInfoResponse, StandingsResponse } from '../types';

const ROUTES = '/api/plugins/icpc';

export function useIcpcApi() {
  const api = usePluginApi('icpc');

  return useMemo(
    () => ({
      getContestInfo: (contestId: number) =>
        api.get<IcpcContestInfoResponse>(
          `${ROUTES}/contests/${contestId}/info`,
        ),

      /** A page of the standings; `params` asks for it (`useScoreboardPaging`). */
      getStandings: (contestId: number, params: string) =>
        api.get<StandingsResponse>(
          `${ROUTES}/contests/${contestId}/standings?${params}`,
        ),

      reveal: (contestId: number) =>
        api.post<{ revealed: boolean }>(
          `${ROUTES}/contests/${contestId}/reveal`,
        ),
    }),
    [api],
  );
}
