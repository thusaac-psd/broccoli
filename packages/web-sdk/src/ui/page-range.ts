/** The page a server-paged list should move to, if its page is past the end. */
export function pageOutOfRange(pagination: {
  page: number;
  total_pages: number;
}): number | null {
  const last = Math.max(1, pagination.total_pages);
  return pagination.page > last ? last : null;
}
