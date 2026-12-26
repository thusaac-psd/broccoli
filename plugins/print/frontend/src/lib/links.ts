import type { PrintStatus } from '../types';

/** A contest's print queue, opened on the jobs of one status if given. */
export function printQueuePath(
  contestId: number,
  status?: PrintStatus,
): string {
  const path = `/contests/${contestId}/print`;
  return status ? `${path}?status=${status}` : path;
}
