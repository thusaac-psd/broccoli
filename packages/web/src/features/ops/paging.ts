import { useEffect } from 'react';

/** Rows a drill-down page shows. */
export const PAGE_SIZE = 50;

/** Moves back to the last page when the list shrinks under the one shown
 * (issues resolved, a window that slid past them). */
export function usePageInRange(
  page: number,
  totalPages: number | undefined,
  setPage: (page: number) => void,
) {
  useEffect(() => {
    if (totalPages !== undefined && page > Math.max(1, totalPages)) {
      setPage(Math.max(1, totalPages));
    }
  }, [page, totalPages, setPage]);
}
