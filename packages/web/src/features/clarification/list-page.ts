/** Where a paged list pane stands, and the picked thread it last followed. */
export interface ListPageState {
  key: string;
  page: number;
  followed: number | null;
  /**
   * The page the followed thread was on when the reader last placed it (by
   * picking it or turning the page), or -1 before it is listed. A live
   * update that moves it elsewhere leaves this behind, which is how the
   * pane knows it moved (`pickedMoved`).
   */
  at: number;
}

/**
 * The pane's next state: the first page for a new `resetKey`, and the page
 * of the picked thread when the reader picks another one (or the key
 * changes with one picked). The same thread moving to another index, as a
 * live update reorders the list, keeps the page. Returns `state` itself
 * when nothing changes.
 */
export function nextListPage(
  state: ListPageState,
  {
    resetKey,
    pickedId,
    pickedPage,
  }: { resetKey: string; pickedId: number | null; pickedPage: number },
): ListPageState {
  const base =
    state.key === resetKey
      ? state
      : { key: resetKey, page: 0, followed: null, at: -1 };
  // A thread not listed yet (a deep link that arrives before the list
  // catches up) is followed once it appears.
  if (pickedId === null || pickedPage < 0) {
    const followed = pickedId === null ? null : base.followed;
    return base === state && state.followed === followed
      ? state
      : { ...base, followed };
  }
  if (base.followed === pickedId) return base;
  return {
    key: resetKey,
    page: pickedPage,
    followed: pickedId,
    at: pickedPage,
  };
}

/**
 * Whether the followed thread moved off the shown page by a live update,
 * not by the reader turning away from it.
 */
export function pickedMoved(
  state: ListPageState,
  page: number,
  pickedPage: number,
): boolean {
  return (
    pickedPage >= 0 &&
    state.at >= 0 &&
    pickedPage !== state.at &&
    pickedPage !== page
  );
}

/**
 * The pane's state after the reader turns to page `to`: where the followed
 * thread now sits becomes its placed page, so paging away is not a move.
 */
export function turnListPage(
  state: ListPageState,
  resetKey: string,
  to: number,
  pickedPage: number,
): ListPageState {
  return {
    key: resetKey,
    page: to,
    followed: state.followed,
    at: pickedPage >= 0 ? pickedPage : state.at,
  };
}
