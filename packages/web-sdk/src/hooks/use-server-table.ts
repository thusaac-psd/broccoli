import { keepPreviousData } from '@tanstack/react-query';
import { useCallback, useEffect, useRef, useState } from 'react';

import { type ApiClient, useApiClient } from '@/api';
import { useQueryState } from '@/hooks/query-state';
import { type LiveSource, type PollOnly, useLiveQuery } from '@/live/use-live';

export interface ServerTableParams {
  page: number;
  per_page: number;
  search?: string;
  sort_by?: string;
  sort_order?: 'asc' | 'desc';
}

export interface PaginationMeta {
  page: number;
  per_page: number;
  total: number;
  total_pages: number;
}

export interface ServerTableResponse<T> {
  data: T[];
  pagination: PaginationMeta;
}

export interface ControlledServerTableState {
  page: number;
  search: string;
  sortBy?: string;
  sortOrder: 'asc' | 'desc';
}

/**
 * How a table keeps its page current: read again at `everyMs` (backing off
 * while it fails), and when `live` says it changed, which slows the reads
 * while its channel is live (see `useLiveQuery`).
 */
export interface ServerTablePoll {
  everyMs: number | false;
  live: LiveSource | PollOnly;
}

export interface UseServerTableOptions<T> {
  queryKey: readonly (string | number)[];
  fetchFn: (
    apiClient: ApiClient,
    params: ServerTableParams,
  ) => Promise<ServerTableResponse<T>>;
  defaultPerPage?: number;
  defaultSortBy?: string;
  defaultSortOrder?: 'asc' | 'desc';
  debounceMs?: number;
  /** Keep the page current; read once otherwise. */
  poll?: ServerTablePoll;
  state?: ControlledServerTableState;
  onPageChange?: (page: number) => void;
  /** Told every search change, whether or not `state` controls the table. */
  onSearchChange?: (search: string) => void;
  onSortChange?: (
    sortBy: string | undefined,
    sortOrder: 'asc' | 'desc',
  ) => void;
}

const STILL: PollOnly = { pollOnly: 'the table reads its page once' };

export function useServerTable<T>({
  queryKey,
  fetchFn,
  defaultPerPage = 20,
  defaultSortBy,
  defaultSortOrder = 'desc',
  debounceMs = 300,
  poll,
  state,
  onPageChange,
  onSearchChange,
  onSortChange,
}: UseServerTableOptions<T>) {
  const [internalPage, setInternalPage] = useState(1);
  const [perPage, setPerPage] = useState(defaultPerPage);
  const [internalSearch, setInternalSearch] = useState('');
  const [debouncedSearch, setDebouncedSearch] = useState(
    () => state?.search ?? '',
  );
  const [internalSortBy, setInternalSortBy] = useState(defaultSortBy);
  const [internalSortOrder, setInternalSortOrder] = useState<'asc' | 'desc'>(
    defaultSortOrder,
  );
  const debounceTimer = useRef<ReturnType<typeof setTimeout>>(null);
  const apiClient = useApiClient();
  const page = state?.page ?? internalPage;
  const search = state?.search ?? internalSearch;
  const sortBy = state ? state.sortBy : internalSortBy;
  const sortOrder = state?.sortOrder ?? internalSortOrder;

  useEffect(() => {
    debounceTimer.current = setTimeout(() => {
      setDebouncedSearch(search);
    }, debounceMs);
    return () => {
      if (debounceTimer.current) clearTimeout(debounceTimer.current);
    };
  }, [search, debounceMs]);

  // A list whose key changes (its filters did) starts over at its first
  // page: the page it was on may not exist under the new filters. A list
  // kept in the address is left alone: whatever changes its filters there
  // drops the page with them, and going back or forward restores the page
  // the address names.
  const keyText = JSON.stringify(queryKey);
  const shownKey = useRef(keyText);
  useEffect(() => {
    if (shownKey.current === keyText) return;
    shownKey.current = keyText;
    if (!state) setInternalPage(1);
  }, [keyText, state]);

  const params: ServerTableParams = {
    page,
    per_page: perPage,
    ...(debouncedSearch && { search: debouncedSearch }),
    ...(sortBy && { sort_by: sortBy }),
    ...(sortBy && { sort_order: sortOrder }),
  };

  const query = useLiveQuery({
    queryKey: [...queryKey, params],
    queryFn: () => fetchFn(apiClient, params),
    placeholderData: keepPreviousData,
    pace: poll?.everyMs ?? false,
    live: poll?.live ?? STILL,
  });
  const { data, isLoading, isFetching } = query;

  const setPage = useCallback(
    (nextPage: number) => {
      if (state) {
        onPageChange?.(nextPage);
        return;
      }
      setInternalPage(nextPage);
    },
    [onPageChange, state],
  );

  // A list that shrinks under the page shown (its last rows deleted or
  // resolved) moves back to its new last page, instead of showing an empty
  // page past the end with only Previous to leave it.
  const { isPlaceholderData } = query;
  const totalPages = data?.pagination.total_pages;
  useEffect(() => {
    if (totalPages === undefined || isPlaceholderData) return;
    const last = Math.max(1, totalPages);
    if (page > last) setPage(last);
  }, [totalPages, isPlaceholderData, page, setPage]);

  const setSearch = useCallback(
    (nextSearch: string) => {
      onSearchChange?.(nextSearch);
      if (state) return;
      setInternalSearch(nextSearch);
      setInternalPage(1);
    },
    [onSearchChange, state],
  );

  const toggleSort = useCallback(
    (column: string) => {
      const nextSortOrder =
        sortBy === column ? (sortOrder === 'asc' ? 'desc' : 'asc') : 'asc';

      if (state) {
        onSortChange?.(column, nextSortOrder);
        return;
      }

      if (sortBy === column) {
        setInternalSortOrder((prev) => (prev === 'asc' ? 'desc' : 'asc'));
      } else {
        setInternalSortBy(column);
        setInternalSortOrder('asc');
      }
      setInternalPage(1);
    },
    [onSortChange, sortBy, sortOrder, state],
  );

  const pagination = data?.pagination ?? {
    page: 1,
    per_page: perPage,
    total: 0,
    total_pages: 0,
  };

  const view = useQueryState(
    { ...query, data: data?.data },
    (rows) => rows.length === 0,
  );

  return {
    /**
     * The page's rows; empty until they arrive. Render through `view`, which
     * tells an empty page from one that failed or has not loaded.
     */
    data: data?.data ?? [],
    /** What the page was fetched with: its search, sort and page. */
    params,
    /** The page as a `QueryState`: loading, failed, empty or rows. */
    view,
    pagination,
    isLoading,
    isFetching,
    page,
    perPage,
    search,
    sortBy,
    sortOrder,
    setPage,
    setPerPage: (v: number) => {
      setPerPage(v);
      if (state) {
        onPageChange?.(1);
        return;
      }
      setInternalPage(1);
    },
    setSearch,
    toggleSort,
  };
}
