import { usePluginRoutes } from '@broccoli/web-sdk/api';
import { useMemo } from 'react';

import type { Routes } from './contract.gen';
import {
  type ListQuery,
  matchQuery,
  type PageParams,
  pairQuery,
} from './lib/query';
import type {
  ExportKind,
  HabitFilters,
  MatchFilters,
  NewReference,
  PairFilters,
  Review,
} from './types';

export const PLUGIN_ID = 'dolos';

const CONTEST = '/api/plugins/dolos/contests/{contest_id}';

export function useSimilarityApi(contestId: number) {
  const routes = usePluginRoutes<Routes>(PLUGIN_ID);
  return useMemo(() => {
    const contest = { contest_id: contestId };
    const path = contest;
    const data = <T>(answer: Promise<{ data: T }>) =>
      answer.then((body) => body.data);
    return {
      history: (filters: PairFilters, page: PageParams) =>
        routes.get(`${CONTEST}/history`, {
          path,
          query: pairQuery(filters, page),
        }),
      common: (filters: PairFilters, page: PageParams) =>
        routes.get(`${CONTEST}/common`, {
          path,
          query: pairQuery(filters, page),
        }),
      commonLines: (id: number) =>
        data(
          routes.get(`${CONTEST}/common/{sample_id}`, {
            path: { ...contest, sample_id: id },
          }),
        ),
      sharedBy: (id: number, page: number) =>
        routes.get(`${CONTEST}/common/{sample_id}/users`, {
          path: { ...contest, sample_id: id },
          query: { page, per_page: 12 },
        }),
      addArchive: (zip: string) =>
        routes.post(`${CONTEST}/references`, { path, body: { zip } }),
      editReference: (id: number, input: NewReference) =>
        routes.post(`${CONTEST}/references/{reference_id}/edit`, {
          path: { ...contest, reference_id: id },
          body: input,
        }),
      overview: () => data(routes.get(`${CONTEST}/overview`, { path })),
      startRuns: (problemIds?: number[]) =>
        routes.post(`${CONTEST}/runs`, {
          path,
          body: { problem_ids: problemIds },
        }),
      createExport: (kind: ExportKind, query: ListQuery, ids?: number[]) =>
        routes.post(`${CONTEST}/exports`, { path, query, body: { kind, ids } }),
      exportPage: (id: string, page: number) =>
        data(
          routes.get(`${CONTEST}/exports/{export_id}/{page}`, {
            path: { ...contest, export_id: id, page },
          }),
        ),
      pairs: (filters: PairFilters, page: PageParams) =>
        routes.get(`${CONTEST}/pairs`, {
          path,
          query: pairQuery(filters, page),
        }),
      pair: (pairId: number) =>
        data(
          routes.get(`${CONTEST}/pairs/{pair_id}`, {
            path: { ...contest, pair_id: pairId },
          }),
        ),
      submissionLinks: (ids: readonly number[]) =>
        data(
          routes.get(`${CONTEST}/submission-links`, {
            path,
            query: { ids: ids.join(',') },
          }),
        ),
      clusters: (problemId?: number, minSimilarity?: number) =>
        data(
          routes.get(`${CONTEST}/clusters`, {
            path,
            query: { problem_id: problemId, min_similarity: minSimilarity },
          }),
        ),
      review: (pairIds: number[], status: Review, note?: string) =>
        routes.post(`${CONTEST}/reviews`, {
          path,
          body: { pair_ids: pairIds, status, note },
        }),
      matches: (filters: MatchFilters, page: PageParams) =>
        routes.get(`${CONTEST}/reference-matches`, {
          path,
          query: matchQuery(filters, page),
        }),
      habits: (filters: HabitFilters, page: PageParams) =>
        routes.get(`${CONTEST}/habits`, {
          path,
          query: matchQuery(filters, page),
        }),
      match: (matchId: number) =>
        data(
          routes.get(`${CONTEST}/reference-matches/{match_id}`, {
            path: { ...contest, match_id: matchId },
          }),
        ),
      reviewHabits: (rows: [number, number][], status: Review) =>
        routes.post(`${CONTEST}/habits/reviews`, {
          path,
          body: { rows, status },
        }),
      likeness: (submissionId: number) =>
        data(
          routes.get(`${CONTEST}/habits/structure/{submission_id}`, {
            path: { ...contest, submission_id: submissionId },
          }),
        ),
      reviewMatches: (matchIds: number[], status: Review, note?: string) =>
        routes.post(`${CONTEST}/reference-reviews`, {
          path,
          body: { match_ids: matchIds, status, note },
        }),
      references: (problemId: number) =>
        data(
          routes.get(`${CONTEST}/references`, {
            path,
            query: { problem_id: problemId },
          }),
        ),
      reference: (referenceId: number) =>
        data(
          routes.get(`${CONTEST}/references/{reference_id}`, {
            path: { ...contest, reference_id: referenceId },
          }),
        ),
      referenceBrief: () =>
        data(routes.get(`${CONTEST}/reference-brief`, { path })),
      addReferences: (references: NewReference[]) =>
        routes.post(`${CONTEST}/references`, { path, body: { references } }),
      deleteReferences: (target: { ids?: number[]; problemId?: number }) =>
        routes.post(`${CONTEST}/references/delete`, {
          path,
          body: { ids: target.ids, problem_id: target.problemId },
        }),
    };
  }, [routes, contestId]);
}

export type SimilarityApi = ReturnType<typeof useSimilarityApi>;

export { keys } from './lib/keys';
