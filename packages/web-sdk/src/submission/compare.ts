/** The compare page's path for two submissions, older first unless asked. */
export function comparePath(
  a: number,
  b: number | null,
  contestId?: number | null,
): string {
  const base = contestId
    ? `/contests/${contestId}/submissions/compare`
    : '/submissions/compare';
  const params = new URLSearchParams({ a: String(a) });
  if (b !== null) params.set('b', String(b));
  return `${base}?${params.toString()}`;
}
