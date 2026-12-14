/** The page's route, as `[[web.routes]]` declares it in `plugin.toml`. */
export const SIMILARITY_ROUTE = '/contests/:contestId/similarity';

/** The similarity page, optionally opened on one problem or contestant. */
export function similarityPath(
  contestId: number,
  open: {
    problemId?: number;
    userId?: number;
    tab?: 'history' | 'matches' | 'habits' | 'common' | 'references';
  } = {},
): string {
  const q = new URLSearchParams();
  if (open.tab) q.set('tab', open.tab);
  if (open.problemId != null) q.set('problem', String(open.problemId));
  if (open.userId != null) q.set('user', String(open.userId));
  const base = `/contests/${contestId}/similarity`;
  return q.size === 0 ? base : `${base}?${q.toString()}`;
}

export function submissionPath(
  contestId: number,
  submissionId: number,
): string {
  return `/contests/${contestId}/submissions/${submissionId}`;
}

/** Two contestants' activity timelines merged, on the integrity page. */
export function integrityPairPath(
  contestId: number,
  userId: number,
  otherUserId: number,
): string {
  return `/contests/${contestId}/integrity/${userId}?with=${otherUserId}`;
}
