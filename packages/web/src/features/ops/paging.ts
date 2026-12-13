import { keepPreviousData } from '@tanstack/react-query';
import { useEffect, useState } from 'react';

/** Rows a drill-down page shows. */
export const PAGE_SIZE = 50;

/**
 * The page of a server-paged list under `filter` (the filters it is asked
 * with, as one key): a new filter starts from its first page in the same
 * render that asks for it, so no request goes out for the old page.
 */
export function useFilteredPage(filter: string) {
  const [at, setAt] = useState({ filter, page: 1 });
  const page = at.filter === filter ? at.page : 1;
  const setPage = (next: number) => setAt({ filter, page: next });
  return [page, setPage] as const;
}

/** Moves back to the last page when the list shrinks under the one shown
 * (issues resolved, a window that slid past them). */
export function usePageInRange(
  page: number,
  totalPages: number | undefined,
  setPage: (page: number) => void,
) {
  const last = totalPages === undefined ? undefined : Math.max(1, totalPages);
  const outOfRange = last !== undefined && page > last;
  useEffect(() => {
    if (outOfRange) setPage(last);
  });
}

/**
 * Query options for a polled drill-down list whose answer also carries the
 * counts its filters show. Each filter's answer is cached apart, and the
 * counts come from the answer on screen, so a cached answer read when it
 * was taken shows counts from another moment than the filter just left
 * (a submission counted as judging on one tab, gone on the next). A change
 * of filter therefore always asks the server (`staleTime: 0`) and drops an
 * answer once its filter is left (`gcTime: 0`); while the new answer loads,
 * the one on screen stays (`keepPreviousData`), so every figure shown is
 * the latest the page read.
 */
export const LIVE_LIST = {
  staleTime: 0,
  gcTime: 0,
  placeholderData: keepPreviousData,
} as const;
