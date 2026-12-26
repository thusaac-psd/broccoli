import { useApiClient, useErrorMessage } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import { useState } from 'react';
import { toast } from 'sonner';

import type { DlqApiFilter } from '@/features/dlq/filter';

/** The messages a bulk action acts on: those picked, or every match. */
export type DlqSelection =
  | { kind: 'ids'; ids: number[] }
  | { kind: 'filter'; filter: DlqApiFilter };

function body(selection: DlqSelection) {
  return selection.kind === 'ids'
    ? { message_ids: selection.ids }
    : { filter: selection.filter };
}

/**
 * Retry or resolve many messages at once, reporting what happened to each
 * kind of outcome, then refetching the list and the counts.
 */
export function useDlqBulk() {
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const errorMessage = useErrorMessage();
  const { t } = useTranslation();
  const [pending, setPending] = useState(false);

  async function run(action: () => Promise<boolean>) {
    setPending(true);
    try {
      return await action();
    } finally {
      setPending(false);
      await announceChange('dlq');
    }
  }

  const retry = (selection: DlqSelection) =>
    run(async () => {
      const { data, error } = await apiClient.POST('/dlq/bulk-retry', {
        body: body(selection),
      });
      // Stuck submissions are judged again, so what shows them is read again.
      void announceChange('judgements');
      if (error) {
        toast.error(errorMessage(error, t('dlq.bulk.retryError')));
        return false;
      }
      if (data.errors.length > 0) {
        toast.warning(
          t('dlq.bulk.retriedWithFailures', {
            retried: data.retried,
            skipped: data.skipped,
            failed: data.errors.length,
          }),
        );
      } else {
        toast.success(
          t('dlq.bulk.retried', {
            retried: data.retried,
            skipped: data.skipped,
          }),
        );
      }
      return true;
    });

  const resolve = (selection: DlqSelection) =>
    run(async () => {
      const { data, error } = await apiClient.DELETE('/dlq/bulk', {
        body: body(selection),
      });
      if (error) {
        toast.error(errorMessage(error, t('dlq.bulk.resolveError')));
        return false;
      }
      toast.success(t('dlq.bulk.resolved', { count: data.deleted }));
      return true;
    });

  return { retry, resolve, pending };
}
