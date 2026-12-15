import { useErrorMessage } from '@broccoli/web-sdk/api';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  EmptyState,
  toast,
  useConfirmDialog,
  WithTooltip,
} from '@broccoli/web-sdk/ui';
import { Trash2 } from 'lucide-react';
import { useRef } from 'react';

import type { Pictures } from '../../feed/use-screen-feed.ts';
import { type Kit, KIT_SLOTS } from '../kit.ts';
import type { SlateSummary } from '../model.ts';
import type { Asset } from './api.ts';

interface Props {
  assets: Asset[] | null;
  artwork: Pictures;
  slates: SlateSummary[] | null;
  /** The kit as saved. */
  kit: Kit;
  onUpload: (file: File) => Promise<Asset | null>;
  onDelete: (hash: string) => Promise<void>;
}

/** Where a picture is used: the slates that draw it, and its kit slots. */
export function usesOf(
  hash: string,
  slates: SlateSummary[],
  kit: Kit,
  t: (key: string) => string,
): string[] {
  const uses = slates
    .filter((s) => s.pictures.includes(hash))
    .map((s) => s.name);
  for (const slot of KIT_SLOTS) {
    if (kit[slot] === hash) uses.push(t(`studio.slates.kit.slot.${slot}`));
  }
  if (kit.sponsors.some((s) => s.asset === hash)) {
    uses.push(t('studio.slates.kit.slot.sponsors'));
  }
  return uses;
}

/**
 * The contest's broadcast pictures, each with where it is used. A picture
 * a slate or the kit uses can't be deleted here: the row names what uses
 * it instead.
 */
export function PicturesPanel({
  assets,
  artwork,
  slates,
  kit,
  onUpload,
  onDelete,
}: Props) {
  const { t } = useTranslation();
  const format = useFormat();
  const errorMessage = useErrorMessage();
  const [confirm, confirmDialog] = useConfirmDialog();
  const file = useRef<HTMLInputElement>(null);
  return (
    <div className="flex min-h-0 flex-1 flex-col" data-testid="pictures-panel">
      <div className="flex flex-wrap items-center gap-2 border-b px-3 py-2">
        <h2 className="text-sm font-semibold">
          {t('studio.slates.pictures.title')}
        </h2>
        <span className="text-xs text-muted-foreground">
          {t('studio.slates.editor.uploadHint')}
        </span>
        <input
          ref={file}
          type="file"
          accept="image/png,image/jpeg,image/webp"
          className="hidden"
          aria-label={t('studio.slates.editor.upload')}
          onChange={(event) => {
            const chosen = event.target.files?.[0];
            if (chosen) void onUpload(chosen);
            event.target.value = '';
          }}
        />
        <Button
          type="button"
          size="sm"
          className="ml-auto"
          onClick={() => file.current?.click()}
        >
          {t('studio.slates.editor.upload')}
        </Button>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto p-3">
        {!assets || !slates ? (
          <EmptyState>{t('studio.console.connecting')}</EmptyState>
        ) : assets.length === 0 ? (
          <EmptyState>{t('studio.slates.pictures.none')}</EmptyState>
        ) : (
          <ul className="divide-y rounded-md border">
            {assets.map((asset) => {
              const url = artwork(asset.hash);
              const uses = usesOf(asset.hash, slates, kit, t);
              return (
                <li
                  key={asset.hash}
                  className="flex items-center gap-3 px-3 py-2 text-sm"
                  data-picture={asset.hash}
                >
                  <span className="flex h-10 w-16 shrink-0 items-center justify-center rounded border bg-[#0f1218] p-0.5">
                    {url ? (
                      <img
                        src={url}
                        alt=""
                        className="max-h-full max-w-full object-contain"
                      />
                    ) : null}
                  </span>
                  <span className="min-w-0 flex-1 truncate">{asset.name}</span>
                  <span className="shrink-0 text-xs tabular-nums text-muted-foreground">
                    {t('studio.slates.pictures.size', {
                      w: asset.width,
                      h: asset.height,
                    })}
                  </span>
                  <span
                    className="w-56 shrink-0 truncate text-xs text-muted-foreground"
                    data-uses={uses.length}
                  >
                    {uses.length > 0
                      ? t('studio.slates.pictures.usedBy', {
                          uses: format.list(uses),
                        })
                      : t('studio.slates.pictures.unused')}
                  </span>
                  <WithTooltip
                    content={
                      uses.length > 0
                        ? t('studio.slates.pictures.inUse')
                        : t('studio.slates.pictures.delete')
                    }
                  >
                    {/* A disabled button shows no tooltip: the span does. */}
                    <span>
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon"
                        className="size-8"
                        aria-label={t('studio.slates.pictures.delete')}
                        disabled={uses.length > 0}
                        data-delete={asset.hash}
                        onClick={() =>
                          confirm({
                            title: t('studio.slates.pictures.deleteTitle', {
                              name: asset.name,
                            }),
                            description: t('studio.slates.pictures.deleteBody'),
                            confirmLabel: t('studio.slates.pictures.delete'),
                            destructive: true,
                            onConfirm: () =>
                              onDelete(asset.hash).catch((error: unknown) =>
                                toast.error(
                                  errorMessage(
                                    error,
                                    t('studio.slates.pictures.deleteFailed'),
                                  ),
                                ),
                              ),
                          })
                        }
                      >
                        <Trash2 />
                      </Button>
                    </span>
                  </WithTooltip>
                </li>
              );
            })}
          </ul>
        )}
      </div>
      {confirmDialog}
    </div>
  );
}
