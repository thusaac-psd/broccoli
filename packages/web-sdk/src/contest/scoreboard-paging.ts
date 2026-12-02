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
}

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
   * The query string that asks for this page, this search and the
   * viewer's own row: put it in the board's query key and request.
   */
  params: string;
}

/**
 * The page and search of a server-paged scoreboard. A new search starts at
 * the first page.
 */
export function useScoreboardPaging(
  pageSize = SCOREBOARD_PAGE_SIZE,
): ScoreboardPaging {
  const { user } = useAuth();
  const [page, setPage] = useState(1);
  const [search, setSearchText] = useState('');
  const query = useDebouncedValue(search.trim(), 300);
  const params = new URLSearchParams({
    page: String(page),
    per_page: String(pageSize),
  });
  if (query) params.set('search', query);
  if (user) params.set('pin', String(user.id));
  return {
    page,
    setPage,
    search,
    setSearch: (next) => {
      setSearchText(next);
      setPage(1);
    },
    query,
    params: params.toString(),
  };
}

/**
 * Every row of a server-paged scoreboard, fetched a page at a time, in
 * board order, with the last page's body: for an export of the whole board.
 */
export async function allScoreboardRows<
  B extends Pick<ScoreboardPageBody<unknown>, 'pagination'>,
  T,
>(
  fetchPage: (params: string) => Promise<B>,
  rowsOf: (body: B) => readonly T[],
): Promise<{ body: B; rows: T[] }> {
  const rows: T[] = [];
  for (let page = 1; ; page++) {
    const body = await fetchPage(
      new URLSearchParams({ page: String(page), per_page: '200' }).toString(),
    );
    rows.push(...rowsOf(body));
    if (page >= body.pagination.total_pages) return { body, rows };
  }
}
