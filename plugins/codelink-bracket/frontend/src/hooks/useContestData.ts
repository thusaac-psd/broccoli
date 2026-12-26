import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth, viewerCacheKey } from '@broccoli/web-sdk/auth';
import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';
import { SUBMISSION_VIEW_ALL } from '@broccoli/web-sdk/permissions';
import { useProblemPresentation } from '@broccoli/web-sdk/problem';
import { useQuery } from '@tanstack/react-query';

export interface ProblemInfo {
  label: string;
  title: string;
}

/**
 * The contest's problems keyed by id, from the host's visibility-filtered
 * list: a problem this viewer may not see is simply absent, so callers fall
 * back to a neutral placeholder rather than leaking anything.
 */
export function useContestProblems(contestId: number | undefined) {
  const apiClient = useApiClient();
  const { user } = useAuth();
  const { allowedProblemIds } = useProblemPresentation(contestId, user?.id);
  const { data, isSuccess } = useQuery({
    queryKey: ['codelink-bracket-problems', contestId, viewerCacheKey(user)],
    // A guest reading public results may not read the problems.
    enabled: !!contestId && !!user,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/contests/{id}/problems', {
        params: { path: { id: contestId as number } },
      });
      if (error || !data) return [];
      // A row whose problem the host withholds has no title to show.
      return data.flatMap((p) =>
        p.problem_title == null
          ? []
          : [{ ...p, problem_title: p.problem_title }],
      );
    },
  });
  const list = (isSuccess ? data : []).filter(
    (problem) =>
      allowedProblemIds === null ||
      allowedProblemIds.includes(problem.problem_id),
  );
  const byId = new Map<number, ProblemInfo>(
    list.map((p) => [p.problem_id, { label: p.label, title: p.problem_title }]),
  );
  return { list, byId };
}

/** Enrolled contestants, for seeding. Staff only (the host enforces it). */
export function useParticipants(contestId: number, enabled: boolean) {
  const apiClient = useApiClient();
  const { user } = useAuth();
  return useQuery({
    queryKey: [
      'codelink-bracket-participants',
      contestId,
      viewerCacheKey(user),
    ],
    enabled,
    queryFn: async () => {
      const { data, error } = await apiClient.GET(
        '/contests/{id}/participants',
        { params: { path: { id: contestId } } },
      );
      if (error || !data) throw new Error('participants');
      return data.filter((p) => !p.is_deleted);
    },
  });
}

/** One player's latest contest submissions, newest first. */
export function usePlayerSubmissions(
  contestId: number,
  userId: number,
  enabled: boolean,
) {
  const apiClient = useApiClient();
  const { user } = useAuth();
  // A viewer who reads every submission hears each new row and result;
  // another hears only their own, so their poll keeps its pace.
  const allHeard = !!user?.permissions.includes(SUBMISSION_VIEW_ALL);
  return useLiveQuery({
    queryKey: [
      'codelink-bracket-submissions',
      contestId,
      userId,
      viewerCacheKey(user),
    ],
    enabled,
    pace: 5_000,
    live: {
      channel: contestChannel(contestId),
      topics: allHeard ? ['submission', 'submissions'] : 'submission',
      spreadMs: 0,
      minIntervalMs: 5_000,
      livePace: allHeard ? undefined : null,
    },
    queryFn: async () => {
      const { data, error } = await apiClient.GET(
        '/contests/{id}/submissions',
        {
          params: {
            path: { id: contestId },
            query: {
              user_id: userId,
              per_page: 20,
              sort_by: 'created_at',
              sort_order: 'desc',
            },
          },
        },
      );
      if (error || !data) throw new Error('submissions');
      return data.data;
    },
  });
}
