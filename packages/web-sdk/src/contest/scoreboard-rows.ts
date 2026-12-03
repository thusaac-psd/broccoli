/** Rows an export asks for in one request: the most a page holds. */
const EXPORT_PAGE_SIZE = 200;
/** Times an export reads a board again that changed while it was read. */
const EXPORT_ATTEMPTS = 3;

/**
 * Every row of a server-paged scoreboard, fetched a page at a time, in
 * board order, with the last page's body: for an export of the whole board.
 * Every page must come from one version of the board (`list_version`), so a
 * contestant who moves between two pages is neither listed twice nor left
 * out: a board that changes while it is read is read again, and one that
 * keeps changing is refused.
 */
export async function allScoreboardRows<
  B extends { pagination: { total_pages: number }; list_version: string },
  T,
>(
  fetchPage: (params: string) => Promise<B>,
  rowsOf: (body: B) => readonly T[],
): Promise<{ body: B; rows: T[] }> {
  for (let attempt = 0; attempt < EXPORT_ATTEMPTS; attempt++) {
    const read = await readOnce(fetchPage, rowsOf);
    if (read) return read;
  }
  throw new Error('The scoreboard kept changing while it was exported');
}

async function readOnce<
  B extends { pagination: { total_pages: number }; list_version: string },
  T,
>(
  fetchPage: (params: string) => Promise<B>,
  rowsOf: (body: B) => readonly T[],
): Promise<{ body: B; rows: T[] } | null> {
  const rows: T[] = [];
  let version: string | undefined;
  for (let page = 1; ; page++) {
    const body = await fetchPage(
      new URLSearchParams({
        page: String(page),
        per_page: String(EXPORT_PAGE_SIZE),
      }).toString(),
    );
    version ??= body.list_version;
    if (body.list_version !== version) return null;
    rows.push(...rowsOf(body));
    if (page >= body.pagination.total_pages) return { body, rows };
  }
}
