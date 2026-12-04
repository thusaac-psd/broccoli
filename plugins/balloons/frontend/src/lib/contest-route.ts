/** The contest id of a `/contests/:contestId/...` path, or null. */
export function contestIdOf(pathname: string): number | null {
  const match = /^\/contests\/(\d+)(?:\/|$)/.exec(pathname);
  if (!match) return null;
  const id = Number(match[1]);
  return Number.isSafeInteger(id) && id > 0 ? id : null;
}

/** The Balloons page of contest `contestId`. */
export function balloonsPath(contestId: number): string {
  return `/contests/${contestId}/balloons`;
}

/** The runners' list of contests that use balloons. */
export const VENUES_PATH = '/balloons';
