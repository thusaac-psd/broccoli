import { type ApiSchemas, useApiClient } from '@broccoli/web-sdk/api';
import { useAuth, useAuthReady } from '@broccoli/web-sdk/auth';
import { CONTEST_REVIEW_ACTIVITY } from '@broccoli/web-sdk/permissions';
import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { useEffect, useState } from 'react';

export type ActivityScope = 'contest' | 'all';

/** Whether the viewer may review contestants' activity. */
export function useCanReviewActivity(): boolean {
  const { user } = useAuth();
  return !!user?.permissions.includes(CONTEST_REVIEW_ACTIVITY);
}

export const integrityKeys = {
  all: (contestId: number) => ['integrity', contestId] as const,
  summary: (contestId: number) => ['integrity', contestId, 'summary'] as const,
  flagged: (contestId: number, kind: FlagKind | null, page: number) =>
    ['integrity', contestId, 'flagged', kind, page] as const,
  addresses: (contestId: number, networks: boolean, page: number) =>
    ['integrity', contestId, 'addresses', networks, page] as const,
  contestant: (contestId: number, userId: number, scope: ActivityScope) =>
    ['integrity', contestId, 'contestant', userId, scope] as const,
  timeline: (contestId: number, query: TimelineQuery) =>
    ['integrity', contestId, 'timeline', query] as const,
  overlap: (
    contestId: number,
    first: number,
    second: number,
    scope: ActivityScope,
  ) => ['integrity', contestId, 'overlap', first, second, scope] as const,
  addressPeople: (contestId: number, address: string, page: number) =>
    ['integrity', contestId, 'address', address, page] as const,
  search: (contestId: number, q: string) =>
    ['integrity', contestId, 'search', q] as const,
};

export type FlagKind = ApiSchemas['Flag']['kind'];

/** What one timeline page asks for (`GET /contests/{id}/activity/timeline`). */
export interface TimelineQuery {
  user: number;
  with?: number;
  scope?: ActivityScope;
  access?: boolean;
  submissions?: boolean;
  questions?: boolean;
  address?: string;
  page?: number;
  per_page?: number;
  around?: string;
}

/** A query only a reviewer runs, once auth is known. */
function useReviewEnabled(contestId: number): boolean {
  const authReady = useAuthReady();
  const allowed = useCanReviewActivity();
  return authReady && allowed && Number.isFinite(contestId);
}

/** How many leads and shared addresses the contest's review has. */
export function useActivitySummary(contestId: number) {
  const apiClient = useApiClient();
  return useQuery({
    queryKey: integrityKeys.summary(contestId),
    enabled: useReviewEnabled(contestId),
    queryFn: async ({ signal }) => {
      const { data, error } = await apiClient.GET('/contests/{id}/activity', {
        params: { path: { id: contestId } },
        signal,
      });
      if (error) throw error;
      return data;
    },
  });
}

/** One page of the participants with leads, of one kind or all. */
export function useFlaggedPage(
  contestId: number,
  kind: FlagKind | null,
  page: number,
) {
  const apiClient = useApiClient();
  return useQuery({
    queryKey: integrityKeys.flagged(contestId, kind, page),
    enabled: useReviewEnabled(contestId),
    placeholderData: keepPreviousData,
    queryFn: async ({ signal }) => {
      const { data, error } = await apiClient.GET(
        '/contests/{id}/activity/flagged',
        {
          params: {
            path: { id: contestId },
            query: { kind: kind ?? undefined, page, per_page: PAGE_SIZE },
          },
          signal,
        },
      );
      if (error) throw error;
      return data;
    },
  });
}

/** One page of shared addresses: small groups, or shared networks. */
export function useSharedAddressPage(
  contestId: number,
  networks: boolean,
  page: number,
  enabled = true,
) {
  const apiClient = useApiClient();
  const allowed = useReviewEnabled(contestId);
  return useQuery({
    queryKey: integrityKeys.addresses(contestId, networks, page),
    enabled: allowed && enabled,
    placeholderData: keepPreviousData,
    queryFn: async ({ signal }) => {
      const { data, error } = await apiClient.GET(
        '/contests/{id}/activity/addresses',
        {
          params: {
            path: { id: contestId },
            query: { networks, page, per_page: PAGE_SIZE },
          },
          signal,
        },
      );
      if (error) throw error;
      return data;
    },
  });
}

/** One page of everyone seen at `address`; disabled until `enabled`. */
export function useAddressPeople(
  contestId: number,
  address: string,
  page: number,
  enabled: boolean,
) {
  const apiClient = useApiClient();
  const allowed = useReviewEnabled(contestId);
  return useQuery({
    queryKey: integrityKeys.addressPeople(contestId, address, page),
    enabled: allowed && enabled,
    placeholderData: keepPreviousData,
    queryFn: async ({ signal }) => {
      const { data, error } = await apiClient.GET(
        '/contests/{id}/activity/address',
        {
          params: {
            path: { id: contestId },
            query: { address, page, per_page: PAGE_SIZE },
          },
          signal,
        },
      );
      if (error) throw error;
      return data;
    },
  });
}

/** Rows on one page of the overview's lists. */
export const PAGE_SIZE = 25;

/** One contestant: their leads and devices; disabled while `userId` is null. */
export function useContestantActivity(
  contestId: number,
  userId: number | null,
  scope: ActivityScope,
) {
  const apiClient = useApiClient();
  const allowed = useReviewEnabled(contestId);
  return useQuery({
    queryKey: integrityKeys.contestant(contestId, userId ?? 0, scope),
    enabled: allowed && userId !== null,
    queryFn: async ({ signal }) => {
      const { data, error } = await apiClient.GET(
        '/contests/{id}/activity/{user_id}',
        {
          params: {
            path: { id: contestId, user_id: userId ?? 0 },
            query: { scope },
          },
          signal,
        },
      );
      if (error) throw error;
      return data;
    },
  });
}

/** One page of a timeline; disabled until the contestant is known. */
export function useTimelinePage(contestId: number, query: TimelineQuery) {
  const apiClient = useApiClient();
  const allowed = useReviewEnabled(contestId);
  return useQuery({
    queryKey: integrityKeys.timeline(contestId, query),
    enabled: allowed && query.user > 0,
    placeholderData: keepPreviousData,
    queryFn: async ({ signal }) => {
      const { data, error } = await apiClient.GET(
        '/contests/{id}/activity/timeline',
        { params: { path: { id: contestId }, query }, signal },
      );
      if (error) throw error;
      return data;
    },
  });
}

/** Every entry of a timeline, page by page, for the export. */
export function useTimelineExport(contestId: number) {
  const apiClient = useApiClient();
  return async (query: TimelineQuery) => {
    const entries = [];
    for (let page = 1; ; page += 1) {
      const { data, error } = await apiClient.GET(
        '/contests/{id}/activity/timeline',
        {
          params: {
            path: { id: contestId },
            query: { ...query, around: undefined, page, per_page: 500 },
          },
        },
      );
      if (error) throw error;
      entries.push(...data.data);
      if (page >= data.pagination.total_pages) return entries;
    }
  };
}

/** What two contestants have in common; disabled until both are known. */
export function useOverlap(
  contestId: number,
  first: number,
  second: number | null,
  scope: ActivityScope,
) {
  const apiClient = useApiClient();
  const allowed = useReviewEnabled(contestId);
  return useQuery({
    queryKey: integrityKeys.overlap(contestId, first, second ?? 0, scope),
    enabled: allowed && second !== null,
    queryFn: async ({ signal }) => {
      const { data, error } = await apiClient.GET(
        '/contests/{id}/activity/overlap',
        {
          params: {
            path: { id: contestId },
            query: { first, second: second ?? 0, scope },
          },
          signal,
        },
      );
      if (error) throw error;
      return data;
    },
  });
}

/** `value`, once it has stayed the same for `delayMs`. */
function useDebounced<T>(value: T, delayMs: number): T {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), delayMs);
    return () => clearTimeout(timer);
  }, [value, delayMs]);
  return settled;
}

/**
 * Participants whose name contains `text`, as the reviewer types, and
 * whether the answer is for `text` as it is now (`settled`), not for what
 * was typed before.
 */
export function useParticipantSearch(contestId: number, text: string) {
  const apiClient = useApiClient();
  const allowed = useReviewEnabled(contestId);
  const q = useDebounced(text.trim(), 150);
  const search = useQuery({
    queryKey: integrityKeys.search(contestId, q),
    enabled: allowed && q.length > 0,
    placeholderData: keepPreviousData,
    staleTime: 30_000,
    queryFn: async ({ signal }) => {
      const { data, error } = await apiClient.GET(
        '/contests/{id}/activity/search',
        { params: { path: { id: contestId }, query: { q } }, signal },
      );
      if (error) throw error;
      return data;
    },
  });
  return {
    search,
    settled: q === text.trim() && search.isSuccess && !search.isPlaceholderData,
  };
}
