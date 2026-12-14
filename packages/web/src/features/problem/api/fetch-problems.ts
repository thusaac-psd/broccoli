import type { ApiClient } from '@broccoli/web-sdk/api';
import type { ServerTableParams } from '@broccoli/web-sdk/hooks';

export async function fetchProblems(
  apiClient: ApiClient,
  params: ServerTableParams & {
    isPublic?: boolean;
    problemType?: string;
    checkerFormat?: string;
  },
) {
  const { data, error } = await apiClient.GET('/problems', {
    params: {
      query: {
        page: params.page,
        per_page: params.per_page,
        search: params.search,
        sort_by: params.sort_by,
        sort_order: params.sort_order,
        is_public: params.isPublic,
        problem_type: params.problemType,
        checker_format: params.checkerFormat,
      },
    },
  });
  if (error) throw error;
  return { data: data.data, pagination: data.pagination };
}
