import { useApiClient, usePluginApi } from '@broccoli/web-sdk/api';
import { useMemo } from 'react';

import type {
  Board,
  ColorEntry,
  Item,
  Move,
  Outcome,
  Problem,
  Summary,
} from '../types';

const ROUTES = '/api/plugins/balloons/contests';

/** The query keys of one contest's balloons. */
export const balloonKeys = {
  board: (contestId: number) => ['balloons', 'board', contestId] as const,
  summary: (contestId: number) => ['balloons', 'summary', contestId] as const,
};

export function useBalloonsApi(contestId: number) {
  const api = usePluginApi('balloons');
  const apiClient = useApiClient();

  return useMemo(
    () => ({
      board: () => api.get<Board>(`${ROUTES}/${contestId}/board`),
      summary: () => api.get<Summary>(`${ROUTES}/${contestId}/summary`),
      move: (move: Move, items: Item[], force = false) =>
        api.post<{ items: Outcome[] }>(`${ROUTES}/${contestId}/${move}`, {
          items,
          force,
        }),
      setColors: (colors: ColorEntry[]) =>
        api.post<{ problems: Problem[] }>(`${ROUTES}/${contestId}/colors`, {
          colors,
        }),
      /** Stores the contest's `balloons` settings through the host. */
      saveSettings: async (settings: Board['settings']) => {
        const { error } = await apiClient.PUT(
          '/contests/{id}/config/{plugin_id}/{namespace}',
          {
            params: {
              path: {
                id: contestId,
                plugin_id: 'balloons',
                namespace: 'balloons',
              },
            },
            body: { config: settings },
          },
        );
        if (error) throw error;
      },
    }),
    [api, apiClient, contestId],
  );
}
