import type { ApiClient, ApiSchemas } from '@broccoli/web-sdk/api';

export type StaffAlerts = ApiSchemas['StaffAlertsResponse'];

/** The read of the caller's own alerts and the judging holds they may release. */
export function staffAlertsQuery(apiClient: ApiClient) {
  return {
    queryKey: ['staff-alerts'] as const,
    queryFn: async (): Promise<StaffAlerts> => {
      const { data, error } = await apiClient.GET('/alerts');
      if (error) throw error;
      return data;
    },
  };
}
