import { usePluginApi } from '@broccoli/web-sdk/api';
import { useMemo } from 'react';

import type { Medals, ResolverResponse, WireSpot } from '../results/board';
import type {
  AttemptsResponse,
  IcpcContestInfoResponse,
  StandingsResponse,
} from '../types';

const ROUTES = '/api/plugins/icpc';

/** A presenter's write to the ceremony on air. */
export type CeremonyWrite =
  | {
      action: 'start';
      presenter: string;
      seq: number;
      spot: WireSpot;
      medals: Medals;
      take_over?: boolean;
      /** Pin the board afresh over a ceremony already running. */
      restart?: boolean;
    }
  | {
      action: 'move';
      presenter: string;
      seq: number;
      spot: WireSpot;
      take_over?: boolean;
    }
  | { action: 'stop'; presenter: string; take_over?: boolean };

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

      /** Every try one team made on the problem labelled `label`. */
      getAttempts: (contestId: number, userId: number, label: string) =>
        api.get<AttemptsResponse>(
          `${ROUTES}/contests/${contestId}/attempts/${userId}/${encodeURIComponent(label)}`,
        ),

      getResolver: (contestId: number) =>
        api.get<ResolverResponse>(`${ROUTES}/contests/${contestId}/resolver`),

      /** Starts, moves or stops the ceremony on air. */
      writeCeremony: (contestId: number, write: CeremonyWrite) =>
        api.post<{ ceremony: { presenter: string; seq: number } | null }>(
          `${ROUTES}/contests/${contestId}/ceremony`,
          write,
        ),

      reveal: (contestId: number) =>
        api.post<{ revealed: boolean }>(
          `${ROUTES}/contests/${contestId}/reveal`,
        ),
    }),
    [api],
  );
}
