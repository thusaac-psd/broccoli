/**
 * What the server answers for a page of a listed plugin route (a manifest
 * `list`): the handler's whole `body`, cut to the page, search and pinned
 * row that `url` asks for, as the host pages it.
 */
export function listedPage(
  body: Record<string, unknown>,
  url: URL,
  field = 'rows',
): Record<string, unknown> {
  const rows = body[field] as Record<string, unknown>[];
  const page = Math.max(1, Number(url.searchParams.get('page') ?? 1));
  const perPage = Math.min(
    200,
    Math.max(1, Number(url.searchParams.get('per_page') ?? 50)),
  );
  const search = (url.searchParams.get('search') ?? '').trim().toLowerCase();
  const pin = url.searchParams.get('pin');
  const matching = search
    ? rows.filter((row) =>
        [row.username, row.display_name].some((name) =>
          String(name ?? '')
            .toLowerCase()
            .includes(search),
        ),
      )
    : rows;
  return {
    ...body,
    [field]: matching.slice((page - 1) * perPage, page * perPage),
    pagination: {
      page,
      per_page: perPage,
      total: matching.length,
      total_pages: Math.ceil(matching.length / perPage),
    },
    pinned: rows.find((row) => String(row.user_id) === pin) ?? null,
    // The host names the board's content; a mock's board is its rows.
    list_version: String(rows.length),
  };
}
