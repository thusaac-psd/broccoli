import { useErrorMessage, useServerNow } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { pollInterval, useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  EmptyState,
  PageLayout,
  QueryView,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  toast,
} from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { Pause, Play, Undo2 } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useLocation } from 'react-router';

import { contestClock } from '../clock.ts';
import type { BoardFeed, RunFeed, Shot, Show } from '../feed/types.ts';
import { useScreenFeed } from '../feed/use-screen-feed.ts';
import { resolveShot, type SceneShot } from '../shot.ts';
import { shotName } from '../ShotFrame.tsx';
import {
  type Move,
  useBroadcastApi,
  useMoveQueue,
  useStudioApi,
} from './api.ts';
import { Composer, CONSOLE_SCENES } from './Composer.tsx';
import { useConsoleKey } from './console-key.ts';
import {
  bySeverity,
  cleanParams,
  newer,
  sameShot,
  type Source,
  tally,
} from './model.ts';
import { Pane } from './Pane.tsx';
import { ShowLog } from './ShowLog.tsx';
import { Sources } from './Sources.tsx';
import { StatusStrip } from './StatusStrip.tsx';

/** How often the console asks how the sources stand. */
const SOURCES_POLL_MS = 2_000;
/** How long typing waits before the shot goes to preview. */
const PREVIEW_DEBOUNCE_MS = 250;

/**
 * The director console: preview and program side by side, the next shot
 * built below, Take, Undo and Hold, and every overlay's health. Its panes
 * read the contest with a broadcast key, as the overlays do, so nothing the
 * director's own account may see (a frozen board's hidden results) reaches
 * a pane, a team search or a template.
 */
export function StudioConsole() {
  const { t } = useTranslation();
  const { pathname } = useLocation();
  const contestId = Number(/\/contests\/(\d+)\//.exec(`${pathname}/`)?.[1]);
  if (!Number.isInteger(contestId)) {
    return (
      <EmptyState className="p-8">{t('studio.console.noContest')}</EmptyState>
    );
  }
  return <ConsoleKeyGate key={contestId} contestId={contestId} />;
}

function ConsoleKeyGate({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const errorMessage = useErrorMessage();
  const broadcast = useBroadcastApi(contestId);
  const label = t('studio.console.keyLabel', { name: user?.username ?? '' });
  const { key, renew } = useConsoleKey(contestId, label, broadcast.makeKey);

  return (
    <PageLayout pageId="studio-console" title={t('studio.console.title')}>
      {key.state === 'ready' ? (
        <Desk contestId={contestId} consoleKey={key.key} renewKey={renew} />
      ) : key.state === 'failed' ? (
        <EmptyState>
          {errorMessage(key.error, t('studio.console.keyFailed'))}
        </EmptyState>
      ) : (
        <EmptyState>{t('studio.console.connecting')}</EmptyState>
      )}
    </PageLayout>
  );
}

/** A frame's data, kept as it was when the show was held. */
function usePinned(
  held: boolean,
  board: BoardFeed | null,
  runs: RunFeed | null,
) {
  const pinned = useRef<{ board: BoardFeed | null; runs: RunFeed | null }>({
    board: null,
    runs: null,
  });
  pinned.current = {
    board: held ? (pinned.current.board ?? board) : board,
    runs: held ? (pinned.current.runs ?? runs) : runs,
  };
  return pinned.current;
}

function Desk({
  contestId,
  consoleKey,
  renewKey,
}: {
  contestId: number;
  consoleKey: string;
  renewKey: () => void;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const feed = useScreenFeed(contestId, consoleKey);
  const now = useServerNow(250);
  const studio = useStudioApi(contestId);
  const broadcast = useBroadcastApi(contestId);
  const searchRef = useRef<HTMLInputElement>(null);

  // A key revoked from the admin page: make a new one, once.
  useEffect(() => {
    if (feed.contest.failed === 401) renewKey();
  }, [feed.contest.failed, renewKey]);

  // The show: the newest of what the feed read and what a move answered.
  const [moved, setMoved] = useState<Show | null>(null);
  const show = newer(feed.show.data, moved);
  const latest = useRef(show);
  latest.current = show;

  // What the director is building: preview, as typed.
  const [draft, setDraft] = useState<Shot | null>(null);
  useEffect(() => {
    if (draft === null && show) setDraft(show.preview ?? show.program);
  }, [draft, show]);

  const reread = useCallback(() => {
    studio.show().then(
      (fresh) => setMoved((current) => newer(current, fresh)),
      () => undefined,
    );
  }, [studio]);

  const queue = useMoveQueue(
    studio.move,
    useCallback(() => latest.current, []),
    useCallback(
      (next: Show) => setMoved((current) => newer(current, next)),
      [],
    ),
  );
  const send = useCallback(
    (mv: Move) =>
      queue(mv).then(
        (outcome) => {
          if ('unknown' in outcome) {
            toast.warning(t('studio.console.moveUnknown'));
            reread();
          }
        },
        (error: unknown) => {
          toast.error(errorMessage(error, t('studio.console.moveFailed')));
          reread();
        },
      ),
    [errorMessage, queue, reread, t],
  );

  // Typing reaches preview a moment later, so every console (and the log)
  // sees what is ready to take.
  const timer = useRef<number | null>(null);
  const cleanDraft = useMemo(
    () =>
      draft ? { scene: draft.scene, params: cleanParams(draft.params) } : null,
    [draft],
  );
  const previewPending = Boolean(
    show && cleanDraft && !sameShot(cleanDraft, show.preview),
  );
  useEffect(() => {
    if (!previewPending || !cleanDraft) return;
    timer.current = window.setTimeout(() => {
      timer.current = null;
      void send({ kind: 'preview', shot: cleanDraft });
    }, PREVIEW_DEBOUNCE_MS);
    return () => {
      if (timer.current !== null) window.clearTimeout(timer.current);
      timer.current = null;
    };
  }, [cleanDraft, previewPending, send]);

  const take = useCallback(() => {
    if (!show || !cleanDraft) return;
    if (timer.current !== null) {
      window.clearTimeout(timer.current);
      timer.current = null;
    }
    if (!sameShot(cleanDraft, show.preview)) {
      void send({ kind: 'preview', shot: cleanDraft });
    }
    void send({ kind: 'take' });
  }, [cleanDraft, send, show]);
  const undo = useCallback(() => void send({ kind: 'undo' }), [send]);
  const hold = useCallback(
    () => void send({ kind: 'hold', held: !(latest.current?.held ?? false) }),
    [send],
  );

  // Hotkeys, never while typing in a field.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      const target = event.target as HTMLElement | null;
      if (
        target &&
        (target.isContentEditable ||
          ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName))
      ) {
        return;
      }
      if (event.code === 'Space') {
        event.preventDefault();
        take();
      } else if (event.key === 'u' || event.key === 'U') {
        undo();
      } else if (event.key === 'h' || event.key === 'H') {
        hold();
      } else if (event.key === '/') {
        event.preventDefault();
        setDraft((current) =>
          current?.scene === 'board' ? current : { scene: 'board', params: {} },
        );
        window.setTimeout(() => searchRef.current?.focus(), 0);
      } else if (/^[1-9]$/.test(event.key)) {
        const scene = CONSOLE_SCENES[Number(event.key) - 1];
        if (scene) setDraft({ scene, params: {} });
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [hold, take, undo]);

  // What is on air, as the overlays draw it.
  const lastProgram = useRef<SceneShot>({ scene: 'blank' });
  const program = resolveShot(show?.program, lastProgram.current);
  lastProgram.current = program;
  const lastPreview = useRef<SceneShot>({ scene: 'blank' });
  const preview = resolveShot(cleanDraft ?? undefined, lastPreview.current);
  lastPreview.current = preview;

  const held = show?.held ?? false;
  const onAir = usePinned(held, feed.board.data, feed.runs.data);
  const contest = feed.contest.data;
  const clock = contest
    ? contestClock(contest, now, feed.board.data?.holds_from_seconds)
    : null;

  const sourcesQuery = useQuery({
    queryKey: ['studio', String(contestId), 'sources'],
    queryFn: broadcast.sources,
    refetchInterval: pollInterval(SOURCES_POLL_MS),
  });
  const sourcesState = useQueryState(sourcesQuery);
  const sinceMs = show?.changed_at_ms ?? null;
  const ranked = useMemo(
    () =>
      bySeverity(
        sourcesState.status === 'data' ? (sourcesState.data as Source[]) : [],
        show ? { showing: shotName(program), sinceMs } : null,
        now,
      ),
    [sourcesState, program, show, sinceMs, now],
  );
  const counts = tally(ranked);

  return (
    <div className="flex flex-col gap-4" data-testid="studio-console">
      <StatusStrip
        clock={clock}
        heldBack={feed.board.data?.held_back ?? false}
        live={feed.live}
        counts={counts}
        held={held}
      />

      <div className="grid gap-4 lg:grid-cols-2">
        <Pane
          label={t('studio.console.preview')}
          tone="preview"
          shot={preview}
          contest={contest}
          board={feed.board.data}
          runs={feed.runs.data}
          now={now}
          flags={
            previewPending ? (
              <span className="text-xs text-muted-foreground">
                {t('studio.console.sending')}
              </span>
            ) : null
          }
        />
        <Pane
          label={t('studio.console.program')}
          tone="program"
          shot={program}
          contest={contest}
          board={onAir.board}
          runs={onAir.runs}
          now={now}
          flags={
            held ? (
              <span className="rounded-sm bg-amber-500 px-1.5 py-0.5 text-xs font-semibold text-black">
                {t('studio.console.held')}
              </span>
            ) : null
          }
        />
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <Button
          type="button"
          size="lg"
          className="bg-red-600 text-white hover:bg-red-700"
          disabled={!show || !cleanDraft}
          onClick={take}
          data-testid="take"
        >
          {t('studio.console.take')}
          <kbd className="rounded border border-white/40 px-1 font-mono text-2xs">
            {t('studio.console.keys.space')}
          </kbd>
        </Button>
        <Button
          type="button"
          variant="outline"
          disabled={!show?.previous}
          onClick={undo}
        >
          <Undo2 />
          {t('studio.console.undo')}
          <kbd className="rounded border px-1 font-mono text-2xs text-muted-foreground">
            {t('studio.console.keys.undo')}
          </kbd>
        </Button>
        <Button
          type="button"
          variant={held ? 'default' : 'outline'}
          disabled={!show}
          onClick={hold}
          aria-pressed={held}
        >
          {held ? <Play /> : <Pause />}
          {held ? t('studio.console.release') : t('studio.console.hold')}
          <kbd className="rounded border px-1 font-mono text-2xs text-muted-foreground">
            {t('studio.console.keys.hold')}
          </kbd>
        </Button>
        {show?.changed_by ? (
          <span className="ml-auto text-xs text-muted-foreground">
            {t('studio.console.lastMove', { name: show.changed_by })}
          </span>
        ) : null}
      </div>

      <div className="grid gap-4 lg:grid-cols-[minmax(0,1fr)_24rem]">
        <section className="flex flex-col gap-2" aria-labelledby="studio-next">
          <h2 id="studio-next" className="text-sm font-semibold">
            {t('studio.console.next')}
          </h2>
          {draft ? (
            <Composer
              draft={draft}
              onChange={setDraft}
              board={feed.board.data}
              searchRef={searchRef}
            />
          ) : null}
        </section>
        <Tabs defaultValue="sources">
          <TabsList>
            <TabsTrigger value="sources">
              {t('studio.console.sources.title')}
            </TabsTrigger>
            <TabsTrigger value="log">
              {t('studio.console.log.title')}
            </TabsTrigger>
          </TabsList>
          <TabsContent value="sources">
            <QueryView query={sourcesQuery}>
              {() => <Sources sources={ranked} />}
            </QueryView>
          </TabsContent>
          <TabsContent value="log">
            <ShowLog contestId={contestId} version={show?.version ?? 0} />
          </TabsContent>
        </Tabs>
      </div>
    </div>
  );
}
