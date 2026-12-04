/** The page of a board the viewer reads, and whether it moved under them. */
export interface BoardView {
  page: number;
  version: string;
  /**
   * Whether the board changed between the page the viewer left and this
   * one: a row can then show on both pages, or on neither.
   */
  moved: boolean;
}

/**
 * The viewer's next view of a paged board. Turning to a page cut from
 * another version of the board than the page they left marks it moved, and
 * turning to one cut from the same version clears the mark. A refresh of the
 * same page keeps it: the page the viewer left is still the older cut.
 * Returns `last` itself when nothing changed.
 */
export function nextBoardView(
  last: BoardView,
  page: number,
  version: string,
): BoardView {
  if (last.page === page && last.version === version) return last;
  return {
    page,
    version,
    moved: last.page === page ? last.moved : last.version !== version,
  };
}
