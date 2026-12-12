/** Where anyone, signed in or not, reads a contest's public results. */
export function publicRankingPath(contestId: number): string {
  return `/public/contests/${contestId}/ranking`;
}
