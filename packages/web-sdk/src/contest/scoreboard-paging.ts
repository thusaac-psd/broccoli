import { useState } from 'react';

import { useAuth } from '@/auth';
import { useDebouncedValue } from '@/hooks/use-debounced-value';

/** Rows a scoreboard page holds. */
export const SCOREBOARD_PAGE_SIZE = 50;

/**
 * A page of a scoreboard the server pages (a plugin route that declares
 * `list`): the rows of the page, where it sits in the board (or in the rows
 * a search matched), and the viewer's own row wherever it is.
 */
export interface ScoreboardPageBody<T> {
  pagination: {
    page: number;
    per_page: number;
    total: number;
    total_pages: number;
  };
  pinned: T | null;
  /** Names the board this page was cut from; it changes with the board. */
  list_version: string;
}

/** The query a route that declares `list` reads: which page of the board. */
export type ScoreboardPageQuery = {
  page: number;
  per_page: number;
  /** Only the rows this text matches. */
  search?: string;
  /** The account whose row comes as `pinned`. */
  pin?: number;
};

/** The page and search a viewer asks a scoreboard for. */
export interface ScoreboardPaging {
  page: number;
  setPage: (page: number) => void;
  /** What the viewer typed in the search box. */
  search: string;
  setSearch: (search: string) => void;
  /** The search the server is asked for: `search`, trimmed and settled. */
  query: string;
  /**
   * The query that asks for this page, this search and the viewer's own
   * row: put it in the board's query key and request.
   */
  params: ScoreboardPageQuery;
}

/**
 * The page and search of a server-paged scoreboard.
 */
export function useScoreboardPaging(
  pageSize = SCOREBOARD_PAGE_SIZE,
): ScoreboardPaging {
  const { user } = useAuth();
  const [search, setSearch] = useState('');
  const query = useDebouncedValue(search.trim(), 300);
  // The page belongs to the search it was chosen in: a new search starts on
  // the first page once it is sent.
  const [paging, setPaging] = useState({ query, page: 1 });
  const page = paging.query === query ? paging.page : 1;
  const params: ScoreboardPageQuery = { page, per_page: pageSize };
  if (query) params.search = query;
  if (user) params.pin = user.id;
  return {
    page,
    setPage: (next) => setPaging({ query, page: next }),
    search,
    setSearch,
    query,
    params,
  };
}
