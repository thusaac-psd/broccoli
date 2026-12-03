import type { ApiClient } from '@broccoli/web-sdk/api';
import type {
  ServerTableParams,
  ServerTableResponse,
} from '@broccoli/web-sdk/hooks';

import type { QueueInfo, WorkerInfo } from '@/features/system/types';

/** A page of the live workers, in id order, matching `params.search`. */
export async function fetchWorkers(
  apiClient: ApiClient,
  params: ServerTableParams,
): Promise<ServerTableResponse<WorkerInfo>> {
  const { data, error } = await apiClient.GET('/admin/system/workers', {
    params: {
      query: {
        page: params.page,
        per_page: params.per_page,
        search: params.search,
      },
    },
  });
  if (error) throw error;
  return { data: data.workers, pagination: data.pagination };
}

/** A page of the message queue streams, matching `params.search`. */
export async function fetchQueues(
  apiClient: ApiClient,
  params: ServerTableParams,
): Promise<ServerTableResponse<QueueInfo>> {
  const { data, error } = await apiClient.GET('/admin/system/queues', {
    params: {
      query: {
        page: params.page,
        per_page: params.per_page,
        search: params.search,
      },
    },
  });
  if (error) throw error;
  return { data: data.queues, pagination: data.pagination };
}
