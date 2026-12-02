import { usePluginApi } from '@broccoli/web-sdk/api';
import { useMemo } from 'react';

import { type PageParams, pairQueryString } from './lib/query';
import type {
  Cluster,
  Overview,
  Paged,
  Pair,
  PairDetail,
  PairFilters,
  Review,
} from './types';

export const PLUGIN_ID = 'dolos';

export function useSimilarityApi(contestId: number) {
  const api = usePluginApi(PLUGIN_ID);
  return useMemo(() => {
    const base = `/api/plugins/${PLUGIN_ID}/contests/${contestId}`;
    return {
      overview: () =>
        api.get<{ data: Overview }>(`${base}/overview`).then((r) => r.data),
      startRuns: (problemIds?: number[]) =>
        api.post<{ data: { queued: number } }>(
          `${base}/runs`,
          problemIds ? { problem_ids: problemIds } : {},
        ),
      pairs: (filters: PairFilters, page: PageParams) =>
        api.get<Paged<Pair>>(`${base}/pairs?${pairQueryString(filters, page)}`),
      pair: (pairId: number) =>
        api
          .get<{ data: PairDetail }>(`${base}/pairs/${pairId}`)
          .then((r) => r.data),
      clusters: (problemId?: number, minSimilarity?: number) => {
        const q = new URLSearchParams();
        if (problemId != null) q.set('problem_id', String(problemId));
        if (minSimilarity != null)
          q.set('min_similarity', String(minSimilarity));
        return api
          .get<{ data: Cluster[] }>(`${base}/clusters?${q.toString()}`)
          .then((r) => r.data);
      },
      review: (pairIds: number[], status: Review, note?: string) =>
        api.post<{ data: { updated: number } }>(`${base}/reviews`, {
          pair_ids: pairIds,
          status,
          ...(note === undefined ? {} : { note }),
        }),
    };
  }, [api, contestId]);
}

export type SimilarityApi = ReturnType<typeof useSimilarityApi>;

/** Query keys, so a review or a new run refreshes every view of a contest. */
export const keys = {
  all: (contestId: number) => ['dolos', contestId] as const,
  overview: (contestId: number) => ['dolos', contestId, 'overview'] as const,
  pair: (contestId: number, pairId: number) =>
    ['dolos', contestId, 'pair', pairId] as const,
  clusters: (contestId: number, problemId?: number, min?: number) =>
    [
      'dolos',
      contestId,
      'clusters',
      problemId ?? 'all',
      min ?? 'flag',
    ] as const,
};
