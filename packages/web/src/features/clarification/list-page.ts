/** Where a paged list pane stands, and the picked thread it last followed. */
export interface ListPageState {
  key: string;
  page: number;
  followed: number | null;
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
    state.key === resetKey ? state : { key: resetKey, page: 0, followed: null };
  // A thread not listed yet (a deep link that arrives before the list
  // catches up) is followed once it appears.
  if (pickedId === null || pickedPage < 0) {
    const followed = pickedId === null ? null : base.followed;
    return base === state && state.followed === followed
      ? state
      : { ...base, followed };
  }
  if (base.followed === pickedId) return base;
  return { key: resetKey, page: pickedPage, followed: pickedId };
}
