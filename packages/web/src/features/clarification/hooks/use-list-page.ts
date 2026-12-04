import { useState } from 'react';

import {
  type ListPageState,
  nextListPage,
  pickedMoved,
  turnListPage,
} from '../list-page.ts';

/**
 * The page of a paged list pane: back to the first whenever `resetKey`
 * changes (a new view, filter or search), clamped when the list shrinks,
 * and moved to the page holding the thread the reader picked (`pickedId`,
 * at index `pickedAt`) when they pick another, so J and K can walk across
 * pages. A live update that moves the picked thread to another index
 * leaves the page where the reader put it.
 */
export function useListPage(
  total: number,
  pageSize: number,
  resetKey: string,
  pickedId: number | null,
  pickedAt: number,
) {
  const [state, setState] = useState<ListPageState>({
    key: resetKey,
    page: 0,
    followed: null,
    at: -1,
  });
  const pickedPage = pickedAt >= 0 ? Math.floor(pickedAt / pageSize) : -1;
  const next = nextListPage(state, {
    resetKey,
    pickedId,
    pickedPage,
  });
  if (next !== state) setState(next);
  const pages = Math.max(1, Math.ceil(total / pageSize));
  const page = Math.min(next.page, pages - 1);
  const setPage = (to: number) =>
    setState((s) => turnListPage(s, resetKey, to, pickedPage));
  return {
    page,
    setPage,
    start: page * pageSize,
    pickedPage,
    moved: pickedMoved(next, page, pickedPage),
  };
}
