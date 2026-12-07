import { useApiClient } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  FileDropZone,
  QueryView,
  Skeleton,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { formatBytes } from '@broccoli/web-sdk/utils';
import { useQueryClient } from '@tanstack/react-query';
import { Download, FileText, Loader2, Trash2 } from 'lucide-react';
import { useCallback, useState } from 'react';
import { toast } from 'sonner';

import {
  contestAttachmentsQueryKey,
  deleteContestAttachment,
  downloadContestAttachment,
  uploadContestAttachment,
} from '@/features/contest/api/contest-attachments';
import { useContestAttachments } from '@/features/contest/hooks/use-contest-attachments';
import type { Attachment } from '@/features/problem/api/attachments';
import { saveBlob } from '@/lib/save-blob';

/**
 * Files attached to the contest as a whole, such as one PDF with every
 * statement. Contestants see the list once the contest has started, and
 * only when it has files; organizers always see it, with upload and delete.
 */
export function ContestAttachmentsCard({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const [confirm, confirmDialog] = useConfirmDialog();
  const [uploading, setUploading] = useState<string | null>(null);
  const attachmentsQuery = useContestAttachments(contestId);
  const { canManage, awaitingStart } = attachmentsQuery;
  const queryKey = contestAttachmentsQueryKey(contestId);

  const handleFiles = useCallback(
    async (files: File[]) => {
      for (const file of files) {
        setUploading(file.name);
        try {
          await uploadContestAttachment(apiClient, contestId, file);
        } catch {
          toast.error(t('contests.attachments.uploadError'));
        }
      }
      setUploading(null);
      await queryClient.invalidateQueries({
        queryKey: contestAttachmentsQueryKey(contestId),
      });
    },
    [apiClient, contestId, queryClient, t],
  );

  const handleDownload = useCallback(
    async (file: Attachment) => {
      try {
        const blob = await downloadContestAttachment(
          apiClient,
          contestId,
          file.id,
        );
        saveBlob(blob, file.filename);
      } catch {
        toast.error(t('contests.attachments.downloadError'));
      }
    },
    [apiClient, contestId, t],
  );

  const handleDelete = (file: Attachment) =>
    confirm({
      title: t('contests.attachments.deleteConfirm'),
      description: file.path,
      confirmLabel: t('admin.delete'),
      destructive: true,
      failureMessage: t('contests.attachments.deleteError'),
      onConfirm: async () => {
        await deleteContestAttachment(apiClient, contestId, file.id);
        await queryClient.invalidateQueries({ queryKey });
      },
    });

  // Nothing to show a contestant before the start or when there are no
  // files: the card appears only when it has something to download.
  if (!canManage) {
    if (awaitingStart || !attachmentsQuery.data?.length) return null;
  }

  return (
    <div>
      <h2 className="mb-2 text-sm font-semibold">
        {t('contests.attachments.title')}
      </h2>
      {canManage && (
        <FileDropZone
          className="mb-2"
          multiple
          disabled={uploading !== null}
          onFilesSelected={(files) => void handleFiles(files)}
          aria-label={t('contests.attachments.upload')}
        >
          <span className="flex items-center gap-2 text-sm text-muted-foreground">
            {uploading !== null ? (
              <>
                <Loader2 className="h-4 w-4 animate-spin" />
                {t('contests.attachments.uploading', { filename: uploading })}
              </>
            ) : (
              t('contests.attachments.dropzone')
            )}
          </span>
        </FileDropZone>
      )}
      <QueryView
        query={attachmentsQuery}
        loading={<Skeleton className="h-9 w-full" />}
        failure={t('contests.attachments.loadFailed')}
        isEmpty={(files) => files.length === 0}
        empty={
          <div className="text-sm text-muted-foreground">
            {t('contests.attachments.empty')}
          </div>
        }
      >
        {(files) => (
          <ul className="divide-y overflow-hidden rounded-lg border">
            {files.map((file) => (
              <li
                key={file.id}
                className="flex items-center gap-2 px-3 py-2 text-sm"
              >
                <FileText className="h-4 w-4 shrink-0 text-muted-foreground" />
                <button
                  type="button"
                  className="min-w-0 flex-1 truncate text-left font-medium hover:text-primary"
                  onClick={() => void handleDownload(file)}
                >
                  {file.path}
                </button>
                <span className="shrink-0 text-xs text-muted-foreground">
                  {formatBytes(file.size)}
                </span>
                <Button
                  aria-label={t('common.download')}
                  type="button"
                  variant="ghost"
                  size="icon"
                  className="h-7 w-7 shrink-0"
                  onClick={() => void handleDownload(file)}
                >
                  <Download className="h-3.5 w-3.5" />
                </Button>
                {canManage && (
                  <Button
                    aria-label={t('contests.attachments.delete', {
                      filename: file.path,
                    })}
                    type="button"
                    variant="ghost"
                    size="icon"
                    className="h-7 w-7 shrink-0 text-destructive hover:text-destructive"
                    onClick={() => handleDelete(file)}
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                  </Button>
                )}
              </li>
            ))}
          </ul>
        )}
      </QueryView>
      {canManage && (
        <p className="mt-1 text-xs text-muted-foreground">
          {t('contests.attachments.organizerHint')}
        </p>
      )}
      {confirmDialog}
    </div>
  );
}
