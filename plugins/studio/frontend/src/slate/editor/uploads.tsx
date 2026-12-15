import { useErrorMessage } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, WithTooltip } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { CircleAlert, ImageUp, LoaderCircle, X } from 'lucide-react';
import {
  type DragEvent,
  type ReactNode,
  useCallback,
  useRef,
  useState,
} from 'react';

import type { Asset } from './api.ts';

/** Uploads one picture; rejects with what went wrong. */
export type Upload = (file: File) => Promise<Asset>;

/** The picture types the server keeps. */
export const PICTURE_TYPES = ['image/png', 'image/jpeg', 'image/webp'] as const;
const ACCEPT = PICTURE_TYPES.join(',');

interface Pending {
  id: number;
  name: string;
  /** Why it failed; absent while it uploads. */
  failed?: string;
}

/**
 * Uploads started here, each listed while it runs and kept with its reason
 * if it fails. `onDone` hears each picture that arrives.
 */
export function useUploads(upload: Upload, onDone?: (asset: Asset) => void) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const [pending, setPending] = useState<Pending[]>([]);
  const next = useRef(0);
  const latest = useRef({ upload, onDone });
  latest.current = { upload, onDone };

  const start = useCallback(
    (files: File[]) => {
      for (const file of files) {
        const id = ++next.current;
        const fail = (failed: string) =>
          setPending((all) =>
            all.map((p) => (p.id === id ? { ...p, failed } : p)),
          );
        setPending((all) => [...all, { id, name: file.name }]);
        if (!(PICTURE_TYPES as readonly string[]).includes(file.type)) {
          fail(t('studio.slates.upload.wrongType'));
          continue;
        }
        latest.current.upload(file).then(
          (asset) => {
            setPending((all) => all.filter((p) => p.id !== id));
            latest.current.onDone?.(asset);
          },
          (error: unknown) =>
            fail(errorMessage(error, t('studio.slates.editor.uploadFailed'))),
        );
      }
    },
    [errorMessage, t],
  );
  const dismiss = useCallback(
    (id: number) => setPending((all) => all.filter((p) => p.id !== id)),
    [],
  );
  return { pending, start, dismiss, busy: pending.some((p) => !p.failed) };
}

export type Uploads = ReturnType<typeof useUploads>;

/** A hidden file input and the function that opens it. */
export function useFilePicker(
  onFiles: (files: File[]) => void,
  multiple = true,
) {
  const { t } = useTranslation();
  const input = useRef<HTMLInputElement>(null);
  const element = (
    <input
      ref={input}
      type="file"
      accept={ACCEPT}
      multiple={multiple}
      className="hidden"
      aria-label={t('studio.slates.editor.upload')}
      onChange={(event) => {
        const files = [...(event.target.files ?? [])];
        if (files.length > 0) onFiles(files);
        event.target.value = '';
      }}
    />
  );
  return { open: () => input.current?.click(), input: element };
}

/**
 * Takes pictures dragged in from the desktop anywhere over `children`, and
 * says so while they hover.
 */
export function DropTarget({
  onFiles,
  className,
  testId,
  children,
}: {
  onFiles: (files: File[]) => void;
  className?: string;
  testId?: string;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  const [over, setOver] = useState(false);
  const depth = useRef(0);
  const carriesFiles = (event: DragEvent) =>
    event.dataTransfer.types.includes('Files');
  return (
    <div
      className={cn('relative', className)}
      data-drop={over || undefined}
      data-testid={testId}
      onDragEnter={(event) => {
        if (!carriesFiles(event)) return;
        event.preventDefault();
        depth.current += 1;
        setOver(true);
      }}
      onDragOver={(event) => {
        if (!carriesFiles(event)) return;
        event.preventDefault();
        event.dataTransfer.dropEffect = 'copy';
      }}
      onDragLeave={(event) => {
        if (!carriesFiles(event)) return;
        depth.current = Math.max(0, depth.current - 1);
        if (depth.current === 0) setOver(false);
      }}
      onDrop={(event) => {
        if (!carriesFiles(event)) return;
        event.preventDefault();
        depth.current = 0;
        setOver(false);
        onFiles([...event.dataTransfer.files]);
      }}
    >
      {children}
      {over ? (
        <div className="pointer-events-none absolute inset-0 z-10 flex items-center justify-center rounded-md border-2 border-dashed border-sky-500 bg-sky-500/10 text-sm font-medium text-sky-700 dark:text-sky-300">
          {t('studio.slates.upload.drop')}
        </div>
      ) : null}
    </div>
  );
}

/** A square that opens the file picker, sized as a picture tile. */
export function UploadTile({
  onClick,
  busy,
}: {
  onClick: () => void;
  busy: boolean;
}) {
  const { t } = useTranslation();
  return (
    <WithTooltip content={t('studio.slates.upload.tileHint')}>
      <button
        type="button"
        onClick={onClick}
        className="flex aspect-square flex-col items-center justify-center gap-0.5 rounded border border-dashed text-xs text-muted-foreground transition-colors hover:border-foreground/40 hover:bg-accent hover:text-foreground"
        data-testid="upload-tile"
      >
        {busy ? (
          <LoaderCircle className="size-4 animate-spin" aria-hidden />
        ) : (
          <ImageUp className="size-4" aria-hidden />
        )}
        <span className="whitespace-nowrap">
          {t('studio.slates.upload.tile')}
        </span>
      </button>
    </WithTooltip>
  );
}

/** Each upload under way, and each that failed with why. */
export function UploadStatus({ uploads }: { uploads: Uploads }) {
  const { t } = useTranslation();
  if (uploads.pending.length === 0) return null;
  return (
    <ul className="flex flex-col gap-1 text-xs" data-testid="upload-status">
      {uploads.pending.map((p) => (
        <li
          key={p.id}
          className={cn(
            'flex items-center gap-2 rounded border px-2 py-1',
            p.failed
              ? 'border-destructive/40 bg-destructive/5'
              : 'text-muted-foreground',
          )}
          data-upload={p.failed ? 'failed' : 'busy'}
        >
          {p.failed ? (
            <CircleAlert
              className="size-3.5 shrink-0 text-destructive"
              aria-hidden
            />
          ) : (
            <LoaderCircle
              className="size-3.5 shrink-0 animate-spin"
              aria-hidden
            />
          )}
          <span className="min-w-0 flex-1">
            <span className="block truncate font-medium text-foreground">
              {p.name}
            </span>
            {p.failed ? (
              <span className="block text-destructive">{p.failed}</span>
            ) : (
              <span className="block">{t('studio.slates.upload.busy')}</span>
            )}
          </span>
          {p.failed ? (
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="size-6 shrink-0"
              aria-label={t('studio.slates.upload.dismiss')}
              onClick={() => uploads.dismiss(p.id)}
            >
              <X />
            </Button>
          ) : null}
        </li>
      ))}
    </ul>
  );
}
