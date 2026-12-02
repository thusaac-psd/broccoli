import { useApiClient, usePluginApi } from '@broccoli/web-sdk/api';
import { useMemo } from 'react';

import type {
  Board,
  ColorEntry,
  Item,
  Line,
  LineView,
  Move,
  Outcome,
  Page,
  Problem,
  Summary,
  TeamCard,
  TeamView,
} from '../types';

const ROUTES = '/api/plugins/balloons/contests';

/** What narrows a list: a room ('' for all), typed text and a page. */
export interface ListParams {
  room: string;
  q: string;
  page: number;
}

/** The query keys of one contest's balloons; `all` covers every one. */
export const balloonKeys = {
  all: (contestId: number) => ['balloons', contestId] as const,
  board: (contestId: number, room = '') =>
    ['balloons', contestId, 'board', room] as const,
  lists: (contestId: number) => ['balloons', contestId, 'list'] as const,
  teams: (contestId: number, view: TeamView, params: ListParams) =>
    ['balloons', contestId, 'list', 'teams', view, params] as const,
  lines: (contestId: number, view: LineView, params: ListParams) =>
    ['balloons', contestId, 'list', 'lines', view, params] as const,
  summary: (contestId: number) => ['balloons', contestId, 'summary'] as const,
};

/** Rows a list page holds. */
export const PER_PAGE = 20;

function search(params: Record<string, string | number>): string {
  const query = new URLSearchParams();
  for (const [key, value] of Object.entries(params)) {
    if (value !== '') query.set(key, String(value));
  }
  return query.toString();
}

export function useBalloonsApi(contestId: number) {
  const api = usePluginApi('balloons');
  const apiClient = useApiClient();

  return useMemo(
    () => ({
      board: (room: string) =>
        api.get<Board>(`${ROUTES}/${contestId}/board?${search({ room })}`),
      teams: (view: TeamView, p: ListParams) =>
        api.get<Page<TeamCard>>(
          `${ROUTES}/${contestId}/teams?${search({ view, ...p, per_page: PER_PAGE })}`,
        ),
      lines: (view: LineView, p: ListParams) =>
        api.get<Page<Line>>(
          `${ROUTES}/${contestId}/balloons?${search({ view, ...p, per_page: PER_PAGE })}`,
        ),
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
