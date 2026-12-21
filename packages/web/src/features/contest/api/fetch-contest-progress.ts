import type { ApiClient } from '@broccoli/web-sdk/api';
import type { ProblemProgress } from '@broccoli/web-sdk/submission';

/** The viewer's standing on each problem they have submitted to, by id. */
export async function fetchContestProgress(
  apiClient: ApiClient,
  contestId: number,
): Promise<ReadonlyMap<number, ProblemProgress>> {
  const { data, error } = await apiClient.GET(
    '/contests/{id}/submissions/progress',
    { params: { path: { id: contestId } } },
  );
  if (error) throw error;
  return new Map(data.map((entry) => [entry.problem_id, entry.progress]));
}
