import { useApiClient, usePluginRoutes } from '@broccoli/web-sdk/api';
import { contestChannel, type LiveSource } from '@broccoli/web-sdk/live';
import { useMemo } from 'react';

import { LIMITS, type Routes } from '../contract.gen';
import type {
  ColorEntry,
  Item,
  LineView,
  Move,
  QueueSort,
  TeamView,
} from '../types';

const CONTEST = '/api/plugins/balloons/contests/{contest_id}';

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
  teams: (
    contestId: number,
    view: TeamView,
    room = '',
    sort: QueueSort = 'wait',
  ) => [...balloonKeys.lists(contestId), 'teams', view, room, sort],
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
export const balloonsLive = (contestId: number | undefined): LiveSource => ({
  channel: contestId === undefined ? null : contestChannel(contestId),
  topics: 'balloons.board',
  invalidates: balloonKeys.all(contestId ?? 0),
  minIntervalMs: BOARD_POLL_MS,
});

/** Rows a list page holds. */
export const PER_PAGE = LIMITS.PER_PAGE;

export function useBalloonsApi(contestId: number) {
  const routes = usePluginRoutes<Routes>('balloons');
  const apiClient = useApiClient();

  return useMemo(() => {
    const path = { contest_id: contestId };
    return {
      board: (room: string) =>
        routes.get(`${CONTEST}/board`, { path, query: { room } }),
      mine: () => routes.get(`${CONTEST}/mine`, { path }),
      teams: (view: TeamView, p: ListParams, sort: QueueSort = 'wait') =>
        routes.get(`${CONTEST}/teams`, {
          path,
          query: { view, sort, ...p, per_page: PER_PAGE },
        }),
      lines: (view: LineView, p: ListParams) =>
        routes.get(`${CONTEST}/balloons`, {
          path,
          query: { view, ...p, per_page: PER_PAGE },
        }),
      summary: () => routes.get(`${CONTEST}/summary`, { path }),
      move: (move: Move, items: Item[], force = false) =>
        routes.post(`${CONTEST}/${move}`, { path, body: { items, force } }),
      setColors: (colors: ColorEntry[]) =>
        routes.post(`${CONTEST}/colors`, { path, body: { colors } }),
      /**
       * Stores the contest's `balloons` settings through the host. Without a
       * hold the contest keeps reading the default. Answers when it stored
       * them, epoch seconds of the database's clock.
       */
      saveSettings: async (settings: {
        enabled: boolean;
        hold_last_minutes?: number;
      }): Promise<number> => {
        const { data, error } = await apiClient.PUT(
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
        return Date.parse(data.updated_at ?? '') / 1000;
      },
    };
  }, [routes, apiClient, contestId]);
}
