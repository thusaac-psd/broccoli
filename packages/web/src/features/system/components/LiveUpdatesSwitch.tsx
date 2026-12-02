import { useApiClient, useErrorMessage } from '@broccoli/web-sdk/api';
import { loadedData, useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { QueryErrorState } from '@broccoli/web-sdk/ui';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { toast } from 'sonner';

import { SwitchField } from '@/features/admin/components/SwitchField';

const LIVE_UPDATES_QUERY_KEY = ['admin-live-updates'] as const;

/** Whether live updates are on, as the server has the switch. */
function useLiveUpdatesStatus() {
  const apiClient = useApiClient();
  return useQuery({
    queryKey: LIVE_UPDATES_QUERY_KEY,
    queryFn: async () => {
      const { data, error } = await apiClient.GET(
        '/admin/settings/live-updates',
      );
      if (error) throw error;
      return data;
    },
  });
}

/**
 * Turns live updates on or off for every server: while on, contest pages
 * hear of changes over one open connection each and poll only slowly;
 * while off, they poll as usual. Until the setting loads the switch shows
 * nothing and cannot be flipped. Rendered only for a system admin.
 */
export function LiveUpdatesSwitch() {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const status = useQueryState(useLiveUpdatesStatus());
  const on = loadedData(status)?.on;
  const [saving, setSaving] = useState(false);

  const setOn = async (on: boolean) => {
    setSaving(true);
    const { error } = await apiClient
      .PUT('/admin/settings/live-updates', { body: { on } })
      .finally(() => setSaving(false));
    if (error) {
      toast.error(errorMessage(error, t('system.liveUpdates.saveFailed')));
      return;
    }
    queryClient.setQueryData(LIVE_UPDATES_QUERY_KEY, { on });
  };

  if (status.status === 'error') {
    return <QueryErrorState state={status} className="py-4" />;
  }
  return (
    <SwitchField
      id="live-updates-on"
      label={t('system.liveUpdates.label')}
      description={t('system.liveUpdates.description')}
      checked={on === true}
      disabled={on === undefined || saving}
      onCheckedChange={(next) => void setOn(next)}
    />
  );
}
