import { useErrorMessage } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  Input,
  toast,
} from '@broccoli/web-sdk/ui';
import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';

import { keys, useSimilarityApi } from '../api';
import { settled } from '../lib/settle';
import type { Overview } from '../types';

async function encodedArchive(file: File) {
  const bytes = new Uint8Array(await file.arrayBuffer());
  let binary = '';
  for (let i = 0; i < bytes.length; i += 8192)
    binary += String.fromCharCode(...bytes.subarray(i, i + 8192));
  return btoa(binary);
}

export function ArchiveDialog({
  contestId,
  overview,
  onClose,
}: {
  contestId: number;
  overview: Overview;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const client = useQueryClient();
  const errorMessage = useErrorMessage();
  const [file, setFile] = useState<File>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const { zip_bytes, source_bytes, expanded_bytes, max_files } =
    overview.import_options;
  const save = async () => {
    if (!file || file.size > zip_bytes || busy) return;
    setBusy(true);
    setError('');
    try {
      const data = await settled(api.addArchive(await encodedArchive(file)), t);
      toast.success(
        data
          ? t('dolos.references.addedSkipped', data.data)
          : t('dolos.library.saved'),
      );
      onClose();
    } catch (e) {
      setError(errorMessage(e, t('dolos.library.failed')));
    } finally {
      setBusy(false);
      void client.invalidateQueries({ queryKey: keys.all(contestId) });
    }
  };
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) onClose();
      }}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{t('dolos.library.zip')}</DialogTitle>
          <DialogDescription>
            {t('dolos.library.layout', {
              zip: zip_bytes / 1024,
              source: source_bytes / 1024,
              total: expanded_bytes / 1024 / 1024,
              count: max_files,
            })}
          </DialogDescription>
        </DialogHeader>
        <Input
          type="file"
          aria-label={t('dolos.library.zip')}
          accept=".zip"
          disabled={busy}
          onChange={(e) => {
            const next = e.target.files?.[0];
            setFile(next);
            setError(
              next && next.size > zip_bytes
                ? t('dolos.library.tooLarge', { kib: zip_bytes / 1024 })
                : '',
            );
          }}
        />
        {error && (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        )}
        <div className="flex justify-end gap-2">
          <Button variant="outline" disabled={busy} onClick={onClose}>
            {t('dolos.references.cancel')}
          </Button>
          <Button
            disabled={busy || !file || file.size > zip_bytes}
            onClick={() => void save()}
          >
            {t('dolos.library.import')}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
