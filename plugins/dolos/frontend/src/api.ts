import { usePluginApi } from '@broccoli/web-sdk/api';
import { useMemo } from 'react';

import type { ExportKind, ExportRow } from './lib/csv';
import {
  matchQueryString,
  type PageParams,
  pairQueryString,
} from './lib/query';
import type {
  AnalysisRows,
  Cluster,
  HabitFilters,
  HabitPage,
  Likeness,
  MatchFilters,
  NewReference,
  Overview,
  Paged,
  Pair,
  PairDetail,
  PairFilters,
  Reference,
  ReferenceBrief,
  ReferenceMatch,
  ReferenceMatchDetail,
  ReferenceSource,
  Review,
  SharedUser,
  SubmissionLinks,
} from './types';

export const PLUGIN_ID = 'dolos';

export function useSimilarityApi(contestId: number) {
  const api = usePluginApi(PLUGIN_ID);
  return useMemo(() => {
    const base = `/api/plugins/${PLUGIN_ID}/contests/${contestId}`;
    return {
      list: <K extends keyof AnalysisRows>(
        view: K,
        filters: PairFilters,
        page: PageParams,
      ) =>
        api.get<Paged<AnalysisRows[K]>>(
          `${base}/${view}?${pairQueryString(filters, page)}`,
        ),
      commonLines: (id: number) =>
        api.get<{ data: string[] }>(`${base}/common/${id}`).then((r) => r.data),
      sharedBy: (id: number, page: number) =>
        api.get<Paged<SharedUser>>(
          `${base}/common/${id}/users?page=${page}&per_page=12`,
        ),
      addArchive: (zip: string) =>
        api.post<{ data: { added: number; skipped: number } }>(
          `${base}/references`,
          { zip },
        ),
      editReference: (id: number, input: NewReference) =>
        api.post(`${base}/references/${id}/edit`, input),
      overview: () =>
        api.get<{ data: Overview }>(`${base}/overview`).then((r) => r.data),
      startRuns: (problemIds?: number[]) =>
        api.post<{ data: { queued: number } }>(
          `${base}/runs`,
          problemIds ? { problem_ids: problemIds } : {},
        ),
      createExport: (kind: ExportKind, query: string, ids?: number[]) =>
        api.post<{ data: { id: string; pages: number; threshold: number } }>(
          `${base}/exports${query ? '?' + query : ''}`,
          { kind, ids },
        ),
      exportPage: (id: string, page: number) =>
        api
          .get<{ data: ExportRow[] }>(`${base}/exports/${id}/${page}`)
          .then((r) => r.data),
      pairs: (filters: PairFilters, page: PageParams) =>
        api.get<Paged<Pair>>(`${base}/pairs?${pairQueryString(filters, page)}`),
      pair: (pairId: number) =>
        api
          .get<{ data: PairDetail }>(`${base}/pairs/${pairId}`)
          .then((r) => r.data),
      submissionLinks: (ids: readonly number[]) =>
        api
          .get<{
            data: SubmissionLinks;
          }>(`${base}/submission-links?ids=${ids.join(',')}`)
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
      matches: (filters: MatchFilters, page: PageParams) =>
        api.get<Paged<ReferenceMatch>>(
          `${base}/reference-matches?${matchQueryString(filters, page)}`,
        ),
      habits: (filters: HabitFilters, page: PageParams) =>
        api.get<HabitPage>(`${base}/habits?${matchQueryString(filters, page)}`),
      match: (matchId: number) =>
        api
          .get<{
            data: ReferenceMatchDetail;
          }>(`${base}/reference-matches/${matchId}`)
          .then((r) => r.data),
      reviewHabits: (rows: [number, number][], status: Review) =>
        api.post<{ data: { updated: number } }>(`${base}/habits/reviews`, {
          rows,
          status,
        }),
      likeness: (submissionId: number) =>
        api
          .get<{
            data: Likeness;
          }>(`${base}/habits/structure/${submissionId}`)
          .then((r) => r.data),
      reviewMatches: (matchIds: number[], status: Review, note?: string) =>
        api.post<{ data: { updated: number } }>(`${base}/reference-reviews`, {
          match_ids: matchIds,
          status,
          ...(note === undefined ? {} : { note }),
        }),
      references: (problemId: number) =>
        api
          .get<{
            data: Reference[];
          }>(`${base}/references?problem_id=${problemId}`)
          .then((r) => r.data),
      reference: (referenceId: number) =>
        api
          .get<{ data: ReferenceSource }>(`${base}/references/${referenceId}`)
          .then((r) => r.data),
      referenceBrief: () =>
        api
          .get<{ data: ReferenceBrief }>(`${base}/reference-brief`)
          .then((r) => r.data),
      addReferences: (references: NewReference[]) =>
        api.post<{ data: { added: number; skipped: number } }>(
          `${base}/references`,
          {
            references,
          },
        ),
      deleteReferences: (target: { ids?: number[]; problemId?: number }) =>
        api.post<{ data: { deleted: number } }>(`${base}/references/delete`, {
          ...(target.ids ? { ids: target.ids } : {}),
          ...(target.problemId == null ? {} : { problem_id: target.problemId }),
        }),
    };
  }, [api, contestId]);
}

export type SimilarityApi = ReturnType<typeof useSimilarityApi>;

export { keys } from './lib/keys';
