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
