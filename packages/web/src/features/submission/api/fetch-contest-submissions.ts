import type { ApiClient } from '@broccoli/web-sdk/api';
import type { SubmissionStatus } from '@broccoli/web-sdk/submission';

import type {
  SubmissionListPage,
  SubmissionPageParams,
} from '@/features/submission/api/fetch-submissions';

export async function fetchContestSubmissions(
  apiClient: ApiClient,
  params: SubmissionPageParams & {
    contestId: number;
    problemId?: number | null;
    userId?: number | null;
    q?: string | null;
    language?: string | null;
    status?: SubmissionStatus | null;
    verdict?: string | null;
  },
): Promise<SubmissionListPage> {
  const { data, error } = await apiClient.GET('/contests/{id}/submissions', {
    params: {
      path: { id: params.contestId },
      query: {
        ...(params.cursor ? { cursor: params.cursor } : {}),
        per_page: params.per_page,
        sort_by: params.sort_by,
        sort_order: params.sort_order,
        ...(params.problemId ? { problem_id: params.problemId } : {}),
        ...(params.userId ? { user_id: params.userId } : {}),
        ...(params.q ? { q: params.q } : {}),
        ...(params.language ? { language: params.language } : {}),
        ...(params.status ? { status: params.status } : {}),
        ...(params.verdict ? { verdict: params.verdict } : {}),
      },
    },
  });

  if (error) throw error;

  return {
    data: data.data,
    pagination: data.pagination,
  };
}
