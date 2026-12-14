import { useApiClient, useErrorMessage } from '@broccoli/web-sdk/api';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Popover,
  PopoverContent,
  PopoverTrigger,
  WithTooltip,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import {
  Ban,
  Check,
  ImageOff,
  ImagePlus,
  Loader2,
  RotateCw,
  Trash2,
  TriangleAlert,
  Upload,
} from 'lucide-react';
import { useEffect, useId, useMemo, useRef, useState } from 'react';
import { toast } from 'sonner';

import {
  PictureError,
  preparePicture,
} from '@/features/admin/lib/prepare-picture';
import {
  matchPictures,
  PICTURE_KINDS,
  type PictureKind,
  type PictureTeam,
} from '@/features/admin/lib/team-pictures';

/** A participant as the roster lists it, with its pictures. */
export interface PicturedTeam extends PictureTeam {
  logo_hash?: string | null;
  photo_hash?: string | null;
}

const ACCEPT = 'image/png,image/jpeg,image/webp,image/svg+xml,image/gif';

/** Uploads run a few at a time: a roster's pictures, without a flood. */
const UPLOADS_AT_ONCE = 4;

/** `contestId`'s picture `hash` as an object URL, while it is shown. */
function usePictureUrl(contestId: number, hash: string | null | undefined) {
  const apiClient = useApiClient();
  const query = useQuery({
    queryKey: ['team-picture', contestId, hash],
    enabled: !!hash,
    // A hash names its bytes for good.
    staleTime: Infinity,
    queryFn: async () => {
      const { data, error } = await apiClient.GET(
        '/contests/{id}/team-images/{hash}',
        {
          params: { path: { id: contestId, hash: hash ?? '' } },
          parseAs: 'blob',
        },
      );
      if (error) throw error;
      return data as Blob;
    },
  });
  const state = useQueryState(query);
  const blob = state.status === 'data' ? state.data : null;
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    if (!blob) {
      setUrl(null);
      return;
    }
    const next = URL.createObjectURL(blob);
    setUrl(next);
    return () => URL.revokeObjectURL(next);
  }, [blob]);
  return { url, failed: state.status === 'error' };
}

/** A square picture, or what stands in for it while there is none. */
export function TeamPicture({
  contestId,
  hash,
  alt,
  className,
}: {
  contestId: number;
  hash: string | null | undefined;
  alt: string;
  className?: string;
}) {
  const { t } = useTranslation();
  const { url, failed } = usePictureUrl(contestId, hash);
  const box = cn(
    'flex shrink-0 items-center justify-center overflow-hidden rounded border bg-muted/40',
    className,
  );
  if (url)
    return (
      <span className={box}>
        <img src={url} alt={alt} className="h-full w-full object-contain" />
      </span>
    );
  if (failed)
    return (
      <span className={box} title={t('admin.participants.pictures.loadFailed')}>
        <ImageOff
          aria-label={t('admin.participants.pictures.loadFailed')}
          className="h-3.5 w-3.5 text-muted-foreground"
        />
      </span>
    );
  return <span aria-hidden className={box} />;
}

/** Sends `blob` as `kind` for `userIds`. */
function useUploadPicture(contestId: number) {
  const apiClient = useApiClient();
  return async (kind: PictureKind, userIds: number[], blob: Blob) => {
    const form = new FormData();
    form.append('kind', kind);
    for (const id of userIds) form.append('user_id', String(id));
    form.append('file', blob, 'picture');
    const { error } = await apiClient.POST(
      '/contests/{id}/participants/images',
      {
        params: { path: { id: contestId } },
        body: form as never,
        bodySerializer: (body) => body as BodyInit,
      },
    );
    if (error) throw error;
  };
}

function pictureFailure(
  error: unknown,
  t: ReturnType<typeof useTranslation>['t'],
  errorMessage: ReturnType<typeof useErrorMessage>,
) {
  if (error instanceof PictureError)
    return t(`admin.participants.pictures.${error.reason}`);
  return errorMessage(error, t('admin.participants.pictures.uploadFailed'));
}

/** One of a team's pictures in the cell's editor: shown, replaced, removed. */
function PictureSlot({
  contestId,
  team,
  kind,
}: {
  contestId: number;
  team: PicturedTeam;
  kind: PictureKind;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const upload = useUploadPicture(contestId);
  const input = useRef<HTMLInputElement>(null);
  const [busy, setBusy] = useState(false);
  const hash = kind === 'logo' ? team.logo_hash : team.photo_hash;
  const name = t(`admin.participants.pictures.${kind}`);
  const refresh = () =>
    void queryClient.invalidateQueries({
      queryKey: ['contest-participants', contestId],
    });

  async function replace(file: File) {
    setBusy(true);
    try {
      await upload(kind, [team.user_id], await preparePicture(file, kind));
      refresh();
    } catch (error) {
      toast.error(pictureFailure(error, t, errorMessage));
    } finally {
      setBusy(false);
    }
  }

  async function remove() {
    setBusy(true);
    const { error } = await apiClient.DELETE(
      '/contests/{id}/participants/{user_id}/images/{kind}',
      {
        params: { path: { id: contestId, user_id: team.user_id, kind } },
      },
    );
    setBusy(false);
    if (error) {
      toast.error(
        errorMessage(error, t('admin.participants.pictures.removeFailed')),
      );
      return;
    }
    refresh();
  }

  return (
    <div role="group" aria-label={name} className="flex items-center gap-3">
      <TeamPicture
        contestId={contestId}
        hash={hash}
        alt={name}
        className="h-14 w-14"
      />
      <div className="min-w-0 flex-1 space-y-1.5">
        <p className="text-xs font-medium">{name}</p>
        <div className="flex gap-1.5">
          <input
            ref={input}
            type="file"
            accept={ACCEPT}
            className="hidden"
            aria-label={t('admin.participants.pictures.choose', { kind: name })}
            onChange={(e) => {
              const file = e.target.files?.[0];
              e.target.value = '';
              if (file) void replace(file);
            }}
          />
          <Button
            type="button"
            size="sm"
            variant="outline"
            className="h-7"
            disabled={busy}
            onClick={() => input.current?.click()}
          >
            {busy ? (
              <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" />
            ) : (
              <Upload className="mr-1.5 h-3.5 w-3.5" />
            )}
            {hash
              ? t('admin.participants.pictures.replace')
              : t('admin.participants.pictures.upload')}
          </Button>
          {hash && (
            <Button
              type="button"
              size="sm"
              variant="ghost"
              className="h-7 text-destructive hover:text-destructive"
              disabled={busy}
              onClick={() => void remove()}
            >
              <Trash2 className="mr-1.5 h-3.5 w-3.5" />
              {t('admin.participants.pictures.remove')}
            </Button>
          )}
        </div>
      </div>
    </div>
  );
}

/**
 * A team's pictures in the roster: its logo (or its photo) as a small
 * square that opens an editor for both.
 */
export function TeamPicturesCell({
  contestId,
  team,
}: {
  contestId: number;
  team: PicturedTeam;
}) {
  const { t } = useTranslation();
  const shown = team.logo_hash ?? team.photo_hash;
  const label = t('admin.participants.pictures.edit', {
    username: team.username,
  });
  return (
    <Popover>
      <WithTooltip content={label}>
        <PopoverTrigger asChild>
          <button
            type="button"
            aria-label={label}
            className="rounded focus-visible:outline-hidden focus-visible:ring-2 focus-visible:ring-ring"
          >
            {shown ? (
              <TeamPicture
                contestId={contestId}
                hash={shown}
                alt=""
                className="h-8 w-8"
              />
            ) : (
              <span className="flex h-8 w-8 items-center justify-center rounded border border-dashed text-muted-foreground hover:bg-muted">
                <ImagePlus className="h-3.5 w-3.5" />
              </span>
            )}
          </button>
        </PopoverTrigger>
      </WithTooltip>
      <PopoverContent align="start" className="w-80 space-y-3 p-4">
        <p className="text-sm font-medium leading-none">{label}</p>
        <PictureSlot contestId={contestId} team={team} kind="logo" />
        <PictureSlot contestId={contestId} team={team} kind="photo" />
      </PopoverContent>
    </Popover>
  );
}

type RowState =
  | { status: 'sending' }
  | { status: 'done' }
  | { status: 'failed'; message: string };

/** A chosen file as a small picture, while its row is shown. */
function FileThumb({ file }: { file: File }) {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    const next = URL.createObjectURL(file);
    setUrl(next);
    return () => URL.revokeObjectURL(next);
  }, [file]);
  return url ? (
    <img
      src={url}
      alt=""
      className="h-8 w-8 shrink-0 rounded border bg-white object-contain"
    />
  ) : (
    <span className="h-8 w-8 shrink-0 rounded border" />
  );
}

/**
 * Many pictures at once: files named after a school (its logo) or a team
 * (its photo or logo), matched to the roster before anything is sent. Each
 * row says before sending whether its file will upload or is skipped and
 * why; after a run, the files that failed can be sent again alone.
 */
export function PicturesTab({
  contestId,
  teams,
}: {
  contestId: number;
  teams: PicturedTeam[];
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const queryClient = useQueryClient();
  const upload = useUploadPicture(contestId);
  const inputId = useId();
  const [kind, setKind] = useState<PictureKind>('logo');
  const [files, setFiles] = useState<File[]>([]);
  const [states, setStates] = useState<(RowState | undefined)[]>([]);
  const [running, setRunning] = useState(false);

  const matches = useMemo(
    () => matchPictures(files, kind, teams),
    [files, kind, teams],
  );
  const ready = matches.filter((m) => m.target !== null).length;
  const skipped = matches.length - ready;
  const done = states.filter((s) => s?.status === 'done').length;
  const failed = states.filter((s) => s?.status === 'failed').length;
  const ran = done + failed > 0;

  function pick(list: FileList | null) {
    setFiles(list ? [...list] : []);
    setStates([]);
  }

  /** Sends every matched file that has not gone up yet. */
  async function send() {
    setRunning(true);
    const next = [...states];
    const set = (index: number, state: RowState) => {
      next[index] = state;
      setStates([...next]);
    };
    const todo = matches.flatMap((match, index) =>
      match.target !== null && next[index]?.status !== 'done' ? [index] : [],
    );
    let cursor = 0;
    const worker = async () => {
      while (cursor < todo.length) {
        const index = todo[cursor++]!;
        const match = matches[index];
        if (!match || match.target === null) continue;
        set(index, { status: 'sending' });
        try {
          await upload(
            kind,
            match.userIds,
            await preparePicture(match.file, kind),
          );
          set(index, { status: 'done' });
        } catch (error) {
          set(index, {
            status: 'failed',
            message: pictureFailure(error, t, errorMessage),
          });
        }
      }
    };
    await Promise.all(Array.from({ length: UPLOADS_AT_ONCE }, worker));
    setRunning(false);
    void queryClient.invalidateQueries({
      queryKey: ['contest-participants', contestId],
    });
  }

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center gap-2">
        <div
          role="radiogroup"
          aria-label={t('admin.participants.pictures.kind')}
          className="inline-flex rounded-md border p-0.5"
        >
          {PICTURE_KINDS.map((k) => (
            <button
              key={k}
              type="button"
              role="radio"
              aria-checked={kind === k}
              disabled={running}
              onClick={() => {
                setKind(k);
                setStates([]);
              }}
              className={cn(
                'rounded px-3 py-1 text-sm',
                kind === k
                  ? 'bg-primary text-primary-foreground'
                  : 'text-muted-foreground hover:bg-muted',
              )}
            >
              {t(`admin.participants.pictures.${k}s`)}
            </button>
          ))}
        </div>
        <input
          id={inputId}
          type="file"
          multiple
          accept={ACCEPT}
          className="hidden"
          disabled={running}
          onChange={(e) => {
            pick(e.target.files);
            e.target.value = '';
          }}
        />
        <Button asChild variant="outline" size="sm" disabled={running}>
          <label htmlFor={inputId} className="cursor-pointer">
            <ImagePlus className="mr-1.5 h-4 w-4" />
            {t('admin.participants.pictures.chooseFiles')}
          </label>
        </Button>
        <Button
          size="sm"
          className="ml-auto"
          disabled={running || (ran ? failed === 0 : ready === 0)}
          onClick={() => void send()}
        >
          {running ? (
            <Loader2 className="mr-1.5 h-4 w-4 animate-spin" />
          ) : ran ? (
            <RotateCw className="mr-1.5 h-4 w-4" />
          ) : (
            <Upload className="mr-1.5 h-4 w-4" />
          )}
          {ran
            ? t('admin.participants.pictures.retry', { count: failed })
            : t('admin.participants.pictures.send', { count: ready })}
        </Button>
      </div>
      <p className="text-xs text-muted-foreground">
        {t(`admin.participants.pictures.${kind}Hint`)}
      </p>
      {files.length > 0 && (
        <div className="flex flex-col gap-2">
          <p className="text-sm" data-testid="pictures-summary">
            {ran
              ? t('admin.participants.pictures.summaryRan', {
                  done,
                  failed,
                  skipped,
                })
              : t('admin.participants.pictures.summary', { ready, skipped })}
          </p>
          <ul className="divide-y rounded-md border text-sm">
            {matches.map((match, index) => {
              const state = states[index];
              const skip = match.target === null;
              return (
                <li
                  key={`${match.file.name}:${match.file.size}:${match.file.lastModified}`}
                  className="flex items-center gap-3 px-3 py-2"
                  data-will={skip ? 'skip' : 'upload'}
                >
                  <FileThumb file={match.file} />
                  {/* Side by side where there is room; on a phone the file
                      name keeps a line of its own. */}
                  <div className="flex min-w-0 flex-1 flex-col sm:flex-row sm:items-center sm:gap-3">
                    <span
                      className={cn(
                        'min-w-0 flex-1 truncate',
                        skip && 'text-muted-foreground',
                      )}
                      title={match.file.name}
                    >
                      {match.file.name}
                    </span>
                    <span
                      className={cn(
                        'min-w-0 truncate text-xs sm:text-right sm:text-sm',
                        skip && 'text-amber-700 dark:text-amber-400',
                        state?.status === 'failed' && 'text-destructive',
                      )}
                    >
                      {state?.status === 'failed'
                        ? state.message
                        : match.target === null
                          ? t(`admin.participants.pictures.${match.reason}`)
                          : match.target.by === 'school'
                            ? t('admin.participants.pictures.toSchool', {
                                school: match.target.name,
                                count: match.userIds.length,
                              })
                            : t('admin.participants.pictures.toTeam', {
                                username: match.target.username,
                              })}
                    </span>
                  </div>
                  <span className="flex shrink-0 items-center justify-end gap-1.5 text-xs sm:w-24">
                    {state?.status === 'sending' ? (
                      <Loader2
                        aria-label={t('admin.participants.pictures.sending')}
                        className="h-4 w-4 animate-spin"
                      />
                    ) : state?.status === 'done' ? (
                      <>
                        <Check aria-hidden className="h-4 w-4 text-green-600" />
                        <span className="sr-only sm:not-sr-only">
                          {t('admin.participants.pictures.sent')}
                        </span>
                      </>
                    ) : state?.status === 'failed' ? (
                      <>
                        <TriangleAlert
                          aria-hidden
                          className="h-4 w-4 text-destructive"
                        />
                        <span className="sr-only sm:not-sr-only">
                          {t('admin.participants.pictures.failed')}
                        </span>
                      </>
                    ) : skip ? (
                      <>
                        <Ban
                          aria-hidden
                          className="h-4 w-4 text-amber-700 dark:text-amber-400"
                        />
                        <span className="sr-only sm:not-sr-only">
                          {t('admin.participants.pictures.skipped')}
                        </span>
                      </>
                    ) : (
                      <>
                        <Upload
                          aria-hidden
                          className="h-4 w-4 text-muted-foreground"
                        />
                        <span className="sr-only sm:not-sr-only">
                          {t('admin.participants.pictures.willUpload')}
                        </span>
                      </>
                    )}
                  </span>
                </li>
              );
            })}
          </ul>
        </div>
      )}
    </div>
  );
}
