import { useEffect, useState } from 'react';

/**
 * The page of a paged list pane: back to the first whenever `resetKey`
 * changes (a new view, filter or search), clamped when the list shrinks,
 * and moved to the page holding `selectedAt` whenever the selection moves
 * there, so J and K can walk across pages.
 */
export function useListPage(
  total: number,
  pageSize: number,
  resetKey: string,
  selectedAt: number,
) {
  const [state, setState] = useState({ key: resetKey, page: 0 });
  const pages = Math.max(1, Math.ceil(total / pageSize));
  const page = Math.min(state.key === resetKey ? state.page : 0, pages - 1);
  const setPage = (next: number) => setState({ key: resetKey, page: next });
  const selectedPage = selectedAt >= 0 ? Math.floor(selectedAt / pageSize) : -1;
  useEffect(() => {
    if (selectedPage >= 0) {
      setState((s) =>
        s.key === resetKey && s.page === selectedPage
          ? s
          : { key: resetKey, page: selectedPage },
      );
    }
  }, [selectedPage, resetKey]);
  return { page, setPage, start: page * pageSize };
}
