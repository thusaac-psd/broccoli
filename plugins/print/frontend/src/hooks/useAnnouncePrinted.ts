import type { IdempotentResult } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useQueryClient } from '@tanstack/react-query';
import { useCallback } from 'react';

import { announcePrinted } from '../lib/send';
import type { SubmitResult } from '../types';

/** The query key of the signed-in user's own jobs, for every contest. */
export const MY_JOBS_KEY = ['print', 'my-jobs'] as const;

/**
 * Announce a print (see `announcePrinted`) and refresh the user's own job
 * list, so the job just sent shows there at once.
 */
export function useAnnouncePrinted() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  return useCallback(
    (result: IdempotentResult<SubmitResult>) => {
      try {
        announcePrinted(result, t);
      } finally {
        void queryClient.invalidateQueries({ queryKey: MY_JOBS_KEY });
      }
    },
    [queryClient, t],
  );
}
