/** A contest's print queue. */
export function printQueuePath(contestId: number): string {
  return `/contests/${contestId}/print`;
}
