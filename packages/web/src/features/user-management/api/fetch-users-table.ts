import type { ApiClient } from '@broccoli/web-sdk/api';
import type {
  ServerTableParams,
  ServerTableResponse,
} from '@broccoli/web-sdk/hooks';

import type { ManagedUserRow } from '@/features/user-management/types';

/** One page of the user list, searched, filtered and sorted by the server. */
export async function fetchUsersTable(
  apiClient: ApiClient,
  params: ServerTableParams & { role?: string },
): Promise<ServerTableResponse<ManagedUserRow>> {
  const { data, error } = await apiClient.GET('/users', {
    params: {
      query: {
        page: params.page,
        per_page: params.per_page,
        search: params.search || undefined,
        role: params.role || undefined,
        sort_by: params.sort_by,
        sort_order: params.sort_order,
      },
    },
  });
  if (error) throw error;
  return data;
}
