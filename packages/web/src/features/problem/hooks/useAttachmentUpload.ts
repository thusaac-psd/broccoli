import {
  API_LIMITS,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import { useCallback } from 'react';
import { toast } from 'sonner';

import {
  type Attachment,
  uploadAttachment,
} from '@/features/problem/api/attachments';

export function useAttachmentUpload(problemId: number) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();

  const upload = useCallback(
    async (file: File, path?: string): Promise<Attachment | null> => {
      if (file.size > API_LIMITS.uploadMaxBytes) {
        toast.error(t('admin.attachments.fileTooLarge'));
        return null;
      }

      try {
        const attachment = await uploadAttachment(
          apiClient,
          problemId,
          file,
          path,
        );
        void announceChange('attachments', { problem: problemId });
        return attachment;
      } catch (err) {
        toast.error(errorMessage(err, t('admin.attachments.uploadError')));
        return null;
      }
    },
    [errorMessage, apiClient, problemId, announceChange, t],
  );

  return { upload };
}
