import { TranslatedError } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  QueryView,
  Timestamp,
} from '@broccoli/web-sdk/ui';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { Film } from 'lucide-react';
import { useState } from 'react';

import { useStudioApi } from '../console/api.ts';
import type { PlaybackGrant } from '../feed/types.ts';
import {
  blockedByHttps,
  clockOf,
  type FeedKind,
  listUrl,
  playUrl,
  SEEK_STEP_SECS,
  type Span,
  spansDays,
  spansOf,
} from './playback.ts';

/** A playback token is asked for again this long before it runs out. */
const TOKEN_MARGIN_SECS = 60;

const KINDS: readonly FeedKind[] = ['cam', 'screen'];

/** A team as the recordings dialog names it. */
export interface PlaybackTeam {
  user_id: number;
  display_name: string;
  username: string;
}

/**
 * Opens a team's recordings on the relay. The dialog asks for a playback
 * token only once it opens, and studio logs each one with who asked.
 */
export function RecordingsButton({
  contestId,
  team,
}: {
  contestId: number;
  team: PlaybackTeam;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        aria-label={t('studio.playback.openFor', { team: team.display_name })}
        data-testid="recordings-open"
        onClick={() => setOpen(true)}
      >
        <Film />
        {t('studio.playback.open')}
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="sm:max-w-4xl">
          <DialogHeader>
            <DialogTitle>
              {t('studio.playback.title', { team: team.display_name })}
            </DialogTitle>
            <DialogDescription>{t('studio.playback.logged')}</DialogDescription>
          </DialogHeader>
          {open ? <Recordings contestId={contestId} team={team} /> : null}
        </DialogContent>
      </Dialog>
    </>
  );
}

function grantKey(contestId: number, userId: number) {
  return ['studio', String(contestId), 'playback', userId] as const;
}

function Recordings({
  contestId,
  team,
}: {
  contestId: number;
  team: PlaybackTeam;
}) {
  const studio = useStudioApi(contestId);
  const queryClient = useQueryClient();
  const grant = useQuery({
    queryKey: grantKey(contestId, team.user_id),
    queryFn: async () => {
      const grant = await studio.playback(team.user_id);
      // The log just gained a line.
      await queryClient.invalidateQueries({
        queryKey: ['studio', String(contestId), 'recording'],
      });
      return grant;
    },
    staleTime: (query) =>
      ((query.state.data?.expires_in_secs ?? 0) - TOKEN_MARGIN_SECS) * 1000,
    gcTime: 0,
    retry: false,
    refetchOnWindowFocus: false,
  });
  return (
    <QueryView query={grant}>
      {(granted) => (
        <Player
          grant={granted}
          stale={grant.isStale}
          renew={async () => {
            const { data, error } = await grant.refetch();
            if (!data) throw error ?? new Error('No playback token');
            return data;
          }}
        />
      )}
    </QueryView>
  );
}

function Player({
  grant,
  stale,
  renew,
}: {
  grant: PlaybackGrant;
  stale: boolean;
  renew: () => Promise<PlaybackGrant>;
}) {
  const { t } = useTranslation();
  const [kind, setKind] = useState<FeedKind>('cam');
  const [picked, setPicked] = useState<{ span: Span; offset: number } | null>(
    null,
  );
  // The address playing, built with the token it was asked with.
  const [src, setSrc] = useState<string | null>(null);
  const path = grant[kind];
  const spans = useQuery({
    queryKey: ['studio', 'relay-recordings', grant.base, path, grant.token],
    queryFn: async () => {
      const unreachable = new TranslatedError(
        t('studio.playback.unreachable', { address: grant.base }),
      );
      if (blockedByHttps(window.location.protocol, grant.base)) {
        throw new TranslatedError(
          t('studio.playback.mixed', { address: grant.base }),
        );
      }
      let response: Response;
      try {
        response = await fetch(listUrl(grant.base, path, grant.token));
      } catch {
        throw unreachable;
      }
      // MediaMTX answers 404 for a feed with nothing recorded.
      if (response.status === 404) return [];
      if (!response.ok) throw unreachable;
      return spansOf(await response.json());
    },
    retry: false,
    refetchOnWindowFocus: false,
  });

  const play = async (span: Span, offset: number) => {
    setPicked({ span, offset });
    const fresh = stale ? await renew() : grant;
    setSrc(playUrl(fresh.base, fresh[kind], span, offset, fresh.token));
  };

  return (
    <div className="flex min-w-0 flex-col gap-3" data-testid="recordings">
      <div className="flex gap-1" role="group">
        {KINDS.map((option) => (
          <Button
            key={option}
            type="button"
            size="sm"
            variant={option === kind ? 'secondary' : 'ghost'}
            aria-pressed={option === kind}
            onClick={() => {
              setKind(option);
              setPicked(null);
              setSrc(null);
            }}
          >
            {t(`studio.setup.relay.${option}`)}
          </Button>
        ))}
      </div>
      <div className="flex min-w-0 flex-col gap-3 sm:flex-row">
        <div className="flex max-h-80 shrink-0 flex-col overflow-y-auto rounded-md border sm:w-56">
          <QueryView
            query={spans}
            isEmpty={(list) => list.length === 0}
            empty={
              <p className="p-3 text-sm text-muted-foreground">
                {t(`studio.playback.none.${kind}`)}
              </p>
            }
          >
            {(list) => (
              <ul className="divide-y" data-testid="recording-spans">
                {list.map((span) => {
                  const active = picked?.span.start === span.start;
                  return (
                    <li key={span.start}>
                      <button
                        type="button"
                        className={`flex w-full items-baseline justify-between gap-2 px-3 py-2 text-left text-sm hover:bg-muted ${active ? 'bg-muted font-semibold' : ''}`}
                        aria-current={active}
                        onClick={() => void play(span, 0)}
                      >
                        <span className="tabular-nums">
                          <Timestamp
                            value={span.startMs}
                            format={spansDays(list) ? 'dateTime' : 'time'}
                          />
                        </span>
                        <span className="text-xs tabular-nums text-muted-foreground">
                          {clockOf(span.secs)}
                        </span>
                      </button>
                    </li>
                  );
                })}
              </ul>
            )}
          </QueryView>
        </div>
        <div className="flex min-w-0 flex-1 flex-col gap-2">
          {src && picked ? (
            <>
              <video
                key={src}
                src={src}
                controls
                autoPlay
                playsInline
                className="aspect-video w-full rounded-md bg-black"
                data-testid="recording-video"
              />
              <Seek
                span={picked.span}
                withDay={spansDays(spans.data ?? [picked.span])}
                offset={picked.offset}
                onSeek={(offset) => void play(picked.span, offset)}
              />
            </>
          ) : (
            <div className="flex aspect-video w-full items-center justify-center rounded-md border border-dashed p-4 text-center text-sm text-muted-foreground">
              {t('studio.playback.pick')}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

/** Where in a stretch playing starts, in steps, by the relay's clock. */
function Seek({
  span,
  withDay,
  offset,
  onSeek,
}: {
  span: Span;
  /** The stretches run over more than one day: say which. */
  withDay: boolean;
  offset: number;
  onSeek: (offset: number) => void;
}) {
  const { t } = useTranslation();
  const [draft, setDraft] = useState(offset);
  const max = Math.max(
    0,
    Math.floor(span.secs / SEEK_STEP_SECS) * SEEK_STEP_SECS,
  );
  const commit = () => {
    if (draft !== offset) onSeek(draft);
  };
  return (
    <label className="flex flex-col gap-1 text-xs text-muted-foreground">
      <span className="flex items-baseline justify-between gap-2">
        <span>
          {t('studio.playback.from')}{' '}
          <Timestamp
            value={span.startMs + draft * 1000}
            format={withDay ? 'dateTime' : 'time'}
            className="text-foreground tabular-nums"
          />
        </span>
        <span className="tabular-nums">
          {clockOf(draft)} / {clockOf(span.secs)}
        </span>
      </span>
      <input
        type="range"
        min={0}
        max={max}
        step={SEEK_STEP_SECS}
        value={Math.min(draft, max)}
        className="w-full accent-primary"
        aria-label={t('studio.playback.seek')}
        onChange={(event) => setDraft(Number(event.target.value))}
        onPointerUp={commit}
        onKeyUp={commit}
      />
    </label>
  );
}
