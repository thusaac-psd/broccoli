/** The page's route, as `[[web.routes]]` declares it in `plugin.toml`. */
export const SIMILARITY_ROUTE = '/contests/:contestId/similarity';

export function similarityPath(contestId: number, problemId?: number): string {
  const base = `/contests/${contestId}/similarity`;
  return problemId == null ? base : `${base}?problem=${problemId}`;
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
