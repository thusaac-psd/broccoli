import { useApiClient, usePluginApi } from '@broccoli/web-sdk/api';
import { contestChannel } from '@broccoli/web-sdk/live';
import { useMemo } from 'react';

import type {
  Board,
  ColorEntry,
  Item,
  Line,
  LineView,
  Mine,
  Move,
  Outcome,
  Page,
  Problem,
  SharedBoard,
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

/**
 * The query keys of one contest's balloons; `all` covers every one. Every
 * part is a string, as the SDK's `useServerTable` takes them.
 */
export const balloonKeys = {
  all: (contestId: number) => ['balloons', String(contestId)],
  board: (contestId: number, room = '') => [
    ...balloonKeys.all(contestId),
    'board',
    room,
  ],
  lists: (contestId: number) => [...balloonKeys.all(contestId), 'list'],
  teams: (contestId: number, view: TeamView, room = '') => [
    ...balloonKeys.lists(contestId),
    'teams',
    view,
    room,
  ],
  lines: (contestId: number, view: LineView, room = '') => [
    ...balloonKeys.lists(contestId),
    'lines',
    view,
    room,
  ],
  summary: (contestId: number) => [...balloonKeys.all(contestId), 'summary'],
};

/** How often the board polls while it hears nothing. */
export const BOARD_POLL_MS = 4_000;

/**
 * Where the balloons' views hear that they moved (`balloons.board`, told to
 * runners after each result and each move): every view of the contest reads
 * again, no more often than the board polls, through one subscription.
 */
export const balloonsLive = (contestId: number | undefined) => ({
  channel: contestId === undefined ? null : contestChannel(contestId),
  topics: 'balloons.board',
  invalidates: balloonKeys.all(contestId ?? 0),
  minIntervalMs: BOARD_POLL_MS,
});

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
        api.get<SharedBoard>(
          `${ROUTES}/${contestId}/board?${search({ room })}`,
        ),
      mine: () => api.get<Mine>(`${ROUTES}/${contestId}/mine`),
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
