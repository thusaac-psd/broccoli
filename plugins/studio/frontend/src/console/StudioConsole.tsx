import {
  serverNow,
  useErrorMessage,
  useServerNow,
} from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';
import { useSidebarState } from '@broccoli/web-sdk/sidebar';
import {
  Button,
  EmptyState,
  QueryView,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  toast,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import {
  LayoutTemplate,
  MonitorSpeaker,
  Pause,
  Play,
  Settings2,
  Undo2,
} from 'lucide-react';
import {
  type KeyboardEvent as ReactKeyboardEvent,
  type SetStateAction,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { Link, useLocation } from 'react-router';

import { contestClock } from '../clock.ts';
import { chatOf, DanmakuPanel } from '../danmaku/DanmakuPanel.tsx';
import { useDanmaku } from '../danmaku/use-danmaku.ts';
import { given, notUpdatingFor } from '../feed/stale.ts';
import type { Seats } from '../feed/team-search.ts';
import type { BoardRow, Shot, Show } from '../feed/types.ts';
import {
  ceremonyOffered,
  POLL_MS,
  screensOnAir,
  useScreenFeed,
} from '../feed/use-screen-feed.ts';
import { useWorkingMarks } from '../feed/working.ts';
import { useHeldData } from '../held.ts';
import { readyInMs } from '../replay/clip.ts';
import {
  resolveShot,
  type Scene,
  type SceneShot,
  withoutChat,
} from '../shot.ts';
import { chatUp } from '../ShotFrame.tsx';
import type { SlateSummary } from '../slate/model.ts';
import { toggleTeam } from '../split.ts';
import { StaffOnly } from '../StaffOnly.tsx';
import {
  SuggestionList,
  useReasonText,
} from '../suggestions/SuggestionList.tsx';
import { type Suggestion, suggestionTeam } from '../suggestions/suggestions.ts';
import { useSuggestions } from '../suggestions/use-suggestions.ts';
import {
  type Move,
  type MoveFailure,
  moveFailure,
  type Presets,
  useBroadcastApi,
  useMoveQueue,
  useStudioApi,
} from './api.ts';
import { autoState } from './auto.ts';
import { AutoBanner, AutoSwitch } from './AutoCut.tsx';
import {
  Composer,
  CONSOLE_SCENES,
  type SavePresets,
  SlateCards,
  WITH_NOTICE,
} from './Composer.tsx';
import { useConsoleKey } from './console-key.ts';
import { Choice, FeedWall, useWallLook } from './FeedWall.tsx';
import { consoleKeyLabel } from './key-label.ts';
import { keyTaken } from './keyboard.ts';
import {
  bySeverity,
  cleanParams,
  newer,
  sameShot,
  type Source,
  tally,
} from './model.ts';
import { Pane } from './Pane.tsx';
import { ReplayButton, replayShot } from './ReplayButton.tsx';
import { RunsFeed } from './RunsFeed.tsx';
import { ShowLog } from './ShowLog.tsx';
import { Sources } from './Sources.tsx';
import { Standings } from './Standings.tsx';
import { StatusStrip } from './StatusStrip.tsx';
import { TeamBrief } from './TeamBrief.tsx';
import { useOnAir } from './use-on-air.ts';

/** How often the console asks how the sources stand. */
const SOURCES_POLL_MS = 2_000;
/** Whether `shot` names all a scene needs to go to preview. */
const complete = (shot: Shot): boolean =>
  shot.scene !== 'slate' || typeof shot.params.slate === 'number';

/** How often the console reads the slates, for a save made in the editor. */
const SLATES_POLL_MS = 5_000;
/** How long typing waits before the shot goes to preview. */
const PREVIEW_DEBOUNCE_MS = 250;
/** How long a preview the server did not answer, or was too busy for, waits
    before it is sent again. */
const PREVIEW_RETRY_MS = 2_000;
/** How long the preview pane names another console that set it. */
const SET_BY_SHOWN_MS = 8_000;
/** A monitor's share of the row, never taller than a third of the window,
    so the picker below keeps its height. */
const MONITOR = 'flex-1 sm:max-w-[calc(36svh*16/9)]';

/** No suggestions, kept one identity across renders. */
const NO_SUGGESTIONS: readonly Suggestion[] = [];
/** The scenes that play a team's feed: its webcam alone while screens may
    not go on air. */
const CAM_ONLY_SCENES: ReadonlySet<string> = new Set(['team', 'split']);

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
  return (
    <StaffOnly>
      <ConsoleKeyGate key={contestId} contestId={contestId} />
    </StaffOnly>
  );
}

function ConsoleKeyGate({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const errorMessage = useErrorMessage();
  const broadcast = useBroadcastApi(contestId);
  const label = consoleKeyLabel(user?.username ?? '');
  const { key, renew, retry } = useConsoleKey(
    contestId,
    label,
    broadcast.makeKey,
  );

  useFocusedDesk();

  if (key.state === 'ready') {
    return <Desk contestId={contestId} consoleKey={key.key} renewKey={renew} />;
  }
  return (
    <div className="p-4">
      {key.state === 'failed' ? (
        <KeyFailed
          message={errorMessage(key.error, t('studio.console.keyFailed'))}
          onRetry={retry}
        />
      ) : (
        <EmptyState>{t('studio.console.connecting')}</EmptyState>
      )}
    </div>
  );
}

/**
 * The console wants the whole window: the app's sidebar folds while it is
 * open and comes back as it was when the director leaves.
 */
function useFocusedDesk() {
  const { sidebarState, setSidebarState } = useSidebarState();
  const before = useRef(sidebarState);
  useEffect(() => {
    const was = before.current;
    setSidebarState('collapsed');
    return () => setSidebarState(was);
  }, [setSidebarState]);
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
  // The board and runs are read with the key, as the overlays read them;
  // the show is the desk's own, read as staff.
  const feed = useScreenFeed(contestId, consoleKey, {
    staffShow: true,
    withActivity: true,
  });
  // The same marks the program overlay draws, so preview and program show
  // what goes on air.
  const working = useWorkingMarks(feed.activity);
  // The ceremony is offered only where the contest's plugin serves it.
  const offersCeremony = ceremonyOffered(feed) === true;
  const scenes = useMemo(
    () =>
      CONSOLE_SCENES.filter((scene) => scene !== 'ceremony' || offersCeremony),
    [offersCeremony],
  );
  const scenesRef = useRef(scenes);
  scenesRef.current = scenes;
  const now = useServerNow(250);
  // When the console opened, for reads never answered: it renders four
  // times a second with the clock, so the age below stays current.
  const [openedAt] = useState(() => performance.now());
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

  // What the director is building: preview, as typed here. A draft is
  // dirty from a local edit until the server answers the preview it sent;
  // only a dirty draft is sent, and a clean one follows the show's preview,
  // so two consoles open on one show never send each other's preview back.
  const [draft, setDraftState] = useState<Shot | null>(null);
  const [edits, setEdits] = useState({ made: 0, acked: 0 });
  const dirty = edits.made > edits.acked;
  const setDraft = useCallback((next: SetStateAction<Shot | null>) => {
    // An edit by hand drops a danmaku: one goes to preview from the
    // danmaku list only, as the server stored it.
    setDraftState((current) => {
      const value = typeof next === 'function' ? next(current) : next;
      return value ? withoutChat(value) : value;
    });
    setEdits((current) => ({ ...current, made: current.made + 1 }));
  }, []);
  const ack = useCallback(
    (upTo: number) =>
      setEdits((current) => ({
        ...current,
        acked: Math.max(current.acked, upTo),
      })),
    [],
  );

  const reread = useCallback(() => {
    studio.show().then(
      (fresh) => setMoved((current) => newer(current, fresh)),
      () => undefined,
    );
  }, [studio]);

  /** The newest show a move of this console answered: a change of preview
      by that version is its own. */
  const ownVersion = useRef(0);
  /** Moves on their way: what the show changed to may be theirs. */
  const [moving, setMoving] = useState(0);
  const queue = useMoveQueue(
    studio.move,
    useCallback(() => latest.current, []),
    useCallback((next: Show) => {
      ownVersion.current = next.version;
      setMoved((current) => newer(current, next));
    }, []),
  );
  /**
   * Makes `mv`, unless the move it `needs` failed (`dropped`, which the
   * caller tells of) or one ahead of it went unanswered (`stalled`, which
   * that one told of), and says when it did not go: a `repeat` of one that
   * failed before says nothing again.
   */
  const make = useCallback(
    (
      mv: Move,
      needs?: Promise<boolean>,
      repeat = false,
    ): Promise<'made' | 'dropped' | 'stalled' | MoveFailure> => {
      setMoving((n) => n + 1);
      return queue(mv, needs)
        .then(
          (outcome) => {
            if ('dropped' in outcome) {
              return outcome.dropped === 'needs' ? 'dropped' : 'stalled';
            }
            if ('unknown' in outcome) {
              if (!repeat) toast.warning(t('studio.console.moveUnknown'));
              reread();
              return 'unanswered';
            }
            return 'made';
          },
          (error: unknown) => {
            const failure = moveFailure(error);
            // A preview that another move came before goes again by itself.
            if (!repeat && !(mv.kind === 'preview' && failure === 'changed')) {
              toast.error(errorMessage(error, t('studio.console.moveFailed')));
            }
            reread();
            return failure;
          },
        )
        .finally(() => setMoving((n) => n - 1));
    },
    [errorMessage, queue, reread, t],
  );
  /** `make`; true when the server made the move. */
  const send = useCallback(
    async (mv: Move, needs?: Promise<boolean>): Promise<boolean> =>
      (await make(mv, needs)) === 'made',
    [make],
  );

  const cleanDraft = useMemo(
    () =>
      draft ? { scene: draft.scene, params: cleanParams(draft.params) } : null,
    [draft],
  );
  const serverPreview = show?.preview ?? null;
  const differs = Boolean(
    serverPreview && cleanDraft && !sameShot(cleanDraft, serverPreview),
  );

  // A clean draft follows the show's preview: the first read, and a change
  // another console made.
  useEffect(() => {
    if (!dirty && serverPreview && (draft === null || differs)) {
      setDraftState(serverPreview);
    }
  }, [differs, dirty, draft, serverPreview]);

  // Another console changed preview: this one follows it and says who set
  // it, or, with edits not yet sent, keeps them and says so.
  const [overridden, setOverridden] = useState(false);
  const [setBy, setSetBy] = useState<{ name: string; at: number } | null>(null);
  const seenPreview = useRef<Shot | null>(null);
  useEffect(() => {
    const before = seenPreview.current;
    seenPreview.current = serverPreview;
    if (!before || !serverPreview || sameShot(before, serverPreview)) return;
    if (!differs) return;
    if (dirty) setOverridden(true);
    else if (moving === 0 && show && show.version > ownVersion.current) {
      setSetBy({ name: show.changed_by ?? '', at: performance.now() });
    }
  }, [differs, dirty, moving, serverPreview, show]);
  useEffect(() => {
    if (!dirty) setOverridden(false);
  }, [dirty]);

  // Local typing reaches preview a moment later, so every console (and the
  // log) sees what is ready to take.
  const timer = useRef<number | null>(null);
  // Previews sent and not yet answered: until they are, the show's preview
  // is about to change, so a draft matching it now is not yet in step.
  const [sending, setSending] = useState(0);
  /** The last edit sent to preview. */
  const sentUpTo = useRef(0);
  /** The edit the server last failed to answer, and when it goes again. */
  const failed = useRef({ edit: 0, againAt: 0 });
  const sendPreview = useCallback(
    (shot: Shot, upTo: number) => {
      sentUpTo.current = upTo;
      setSending((n) => n + 1);
      const repeat = failed.current.edit === upTo;
      return make({ kind: 'preview', shot }, undefined, repeat)
        .then((outcome) => {
          // A refused shot never goes to preview: the draft lets go of it
          // and shows what is ready.
          if (outcome === 'made' || outcome === 'refused') ack(upTo);
          if (outcome === 'unanswered' || outcome === 'stalled') {
            failed.current = {
              edit: upTo,
              againAt: performance.now() + PREVIEW_RETRY_MS,
            };
          }
          return outcome;
        })
        .finally(() => setSending((n) => n - 1));
    },
    [ack, make],
  );
  useEffect(() => {
    if (!dirty || !cleanDraft || !serverPreview) return;
    if (!differs) {
      // An edit taking back one still on its way: the answer brings that
      // one, and this draft goes after it.
      if (sending === 0) ack(edits.made);
      return;
    }
    // On its way already: sent again it could land after a Take. An edit the
    // server did not take goes again once nothing is on its way.
    if (sending > 0 && edits.made <= sentUpTo.current) return;
    // A slate scene goes to preview once a slate is picked; until then the
    // draft stays the console's own.
    if (!complete(cleanDraft)) return;
    const upTo = edits.made;
    const wait =
      failed.current.edit === upTo
        ? failed.current.againAt - performance.now()
        : 0;
    timer.current = window.setTimeout(
      () => {
        timer.current = null;
        void sendPreview(cleanDraft, upTo);
      },
      Math.max(PREVIEW_DEBOUNCE_MS, wait),
    );
    return () => {
      if (timer.current !== null) window.clearTimeout(timer.current);
      timer.current = null;
    };
  }, [
    ack,
    cleanDraft,
    differs,
    dirty,
    edits.made,
    sendPreview,
    sending,
    serverPreview,
  ]);
  const previewPending =
    dirty && differs && cleanDraft !== null && complete(cleanDraft);
  /** Preview shows what is already on air: Take would change nothing. */
  const onProgram = Boolean(
    show && cleanDraft && sameShot(cleanDraft, show.program),
  );

  /** The last Take, until the server answers it. */
  const taking = useRef<Promise<boolean> | null>(null);
  /** Takes on their way, which the Take button shows. */
  const [takes, setTakes] = useState(0);
  const take = useCallback(() => {
    if (!show || !cleanDraft) return;
    if (timer.current !== null) {
      window.clearTimeout(timer.current);
      timer.current = null;
    }
    // A preview on its way is about to change what the show has ready, so
    // the shot goes again even when the show's preview matches it now. A
    // Take whose preview did not go through would air the one before it.
    const ready =
      sending > 0 || !sameShot(cleanDraft, show.preview)
        ? sendPreview(cleanDraft, edits.made)
        : undefined;
    setTakes((n) => n + 1);
    const taken = make(
      { kind: 'take' },
      ready?.then((outcome) => outcome === 'made'),
    )
      .then(async (outcome) => {
        if (outcome === 'dropped') {
          // A refused edit is let go: another Take airs the shot that was
          // ready before it, so only an edit still kept is to take again.
          toast.error(
            (await ready) === 'refused'
              ? t('studio.console.takeRefused')
              : t('studio.console.takeDropped'),
          );
        }
        return outcome === 'made';
      })
      .finally(() => {
        if (taking.current === taken) taking.current = null;
        setTakes((n) => n - 1);
      });
    taking.current = taken;
  }, [cleanDraft, edits.made, make, sendPreview, sending, show, t]);
  // An Undo pressed behind a Take takes that cut back: when the Take did not
  // go there is no cut, and the Undo would swap out the shot still on air.
  const undo = useCallback(
    () => void send({ kind: 'undo' }, taking.current ?? undefined),
    [send],
  );
  const hold = useCallback(
    () => void send({ kind: 'hold', held: !(latest.current?.held ?? false) }),
    [send],
  );

  /** A shot picked whole: a scene's key, a suggestion. */
  const pickShot = useCallback(
    ({ scene, params }: Shot) =>
      setDraft((current) => withNotice(current, scene as Scene, params)),
    [setDraft],
  );

  // Hotkeys, never while typing in a field, nor while a menu, a picker or a
  // dialog has the keys. Space is Take wherever else the
  // focus is, a console button included (it never also presses the
  // button), and a held Space takes once.
  useEffect(() => {
    const typing = (target: EventTarget | null) =>
      target instanceof HTMLElement &&
      (target.isContentEditable ||
        ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName));
    const onKey = (event: KeyboardEvent) => {
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      if (typing(event.target) || keyTaken(event)) return;
      if (event.code === 'Space') {
        event.preventDefault();
        if (!event.repeat) take();
        return;
      }
      if (event.repeat) return;
      if (event.key === 'Escape') {
        if (latest.current?.auto?.driver) autoSwitch.current(false);
      } else if (event.key === 'u' || event.key === 'U') {
        undo();
      } else if (event.key === 'h' || event.key === 'H') {
        hold();
      } else if (event.key === 'r' || event.key === 'R') {
        // R readies the replay the server offers, while it offers one.
        const offer = latest.current?.replay_offer;
        if (offer && serverNow() <= offer.until_ms) setDraft(replayShot(offer));
      } else if (event.key === '/') {
        event.preventDefault();
        searchRef.current?.focus();
      } else if (/^Digit[1-9]$/.test(event.code)) {
        const n = Number(event.code.slice('Digit'.length));
        // 1 to 5 ready the suggestion of that number; with Shift, 1 to 9
        // ready the scene of that number.
        if (event.shiftKey) {
          const scene = scenesRef.current[n - 1];
          if (scene) pickShot({ scene, params: {} });
        } else {
          const suggestion = suggestionsRef.current[n - 1];
          if (suggestion) pickShot(suggestion.shot);
        }
      }
    };
    // A button presses on Space's keyup: that one is the console's too.
    const onKeyUp = (event: KeyboardEvent) => {
      if (event.code === 'Space' && !typing(event.target)) {
        event.preventDefault();
      }
    };
    window.addEventListener('keydown', onKey);
    window.addEventListener('keyup', onKeyUp);
    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('keyup', onKeyUp);
    };
  }, [hold, pickShot, setDraft, take, undo]);

  // Auto's switch, for Esc, read when the key lands.
  const autoSwitch = useRef<(on: boolean) => void>(() => undefined);
  // The suggestions for the keys 1 to 5, read when a key lands.
  const suggestionsRef = useRef<readonly Suggestion[]>([]);

  // What is on air, as the overlays draw it.
  const lastProgram = useRef<SceneShot>({ scene: 'blank' });
  const program = resolveShot(show?.program, lastProgram.current);
  lastProgram.current = program;
  const lastPreview = useRef<SceneShot>({ scene: 'blank' });
  const preview = resolveShot(cleanDraft ?? undefined, lastPreview.current);
  lastPreview.current = preview;

  const held = show?.held ?? false;
  const onAir = useHeldData(held, {
    board: feed.board.data,
    runs: feed.runs.data,
    ceremony: feed.ceremony.data,
  });
  const contest = feed.contest.data;
  // The slate cards redraw once a second, not with every tick of the clock.
  const second = Math.floor(now / 1000) * 1000;
  const slateData = useMemo(
    () =>
      contest
        ? { contest, board: feed.board.data, runs: feed.runs.data, now: second }
        : null,
    [contest, feed.board.data, feed.runs.data, second],
  );
  const clock = contest
    ? contestClock(contest, now, feed.board.data?.holds_from_seconds)
    : null;

  // The director's suggestions: the engine reads the public feeds live,
  // never the held frame, so what is worth the next cut is what is
  // happening now.
  const suggestionsState = useSuggestions(contestId);
  const suggested = useMemo(
    () =>
      suggestionsState?.state === 'live'
        ? suggestionsState.list
        : NO_SUGGESTIONS,
    [suggestionsState],
  );
  suggestionsRef.current = suggested;

  const screens = screensOnAir(feed, now, performance.now(), 'stream');

  const setAuto = useCallback(
    (on: boolean) => void send(on ? { kind: 'auto-on' } : { kind: 'auto-off' }),
    [send],
  );
  autoSwitch.current = setAuto;

  // The desk's presets: read once, and again with each change made to them.
  const queryClient = useQueryClient();
  const presetsKey = useMemo(
    () => ['studio', String(contestId), 'presets'],
    [contestId],
  );
  const presetsQuery = useQuery({
    queryKey: presetsKey,
    queryFn: studio.presets,
  });
  const presetsState = useQueryState(presetsQuery);
  const presets =
    presetsState.status === 'data' ? (presetsState.data as Presets) : null;
  const savePresets = useCallback<SavePresets>(
    (edit, forgot) => {
      const from = queryClient.getQueryData<Presets>(presetsKey);
      if (!from) return;
      studio.editPresets(from, edit).then(
        (saved) => {
          queryClient.setQueryData(presetsKey, saved);
          // Forgotten for every console with one press: so is the way back.
          if (forgot) {
            toast(t('studio.console.presets.forgot', { what: forgot.what }), {
              action: {
                label: t('studio.console.undo'),
                onClick: () => savePresetsRef.current(forgot.back),
              },
            });
          }
        },
        (error: unknown) =>
          toast.error(
            errorMessage(error, t('studio.console.presets.saveFailed')),
          ),
      );
    },
    [errorMessage, presetsKey, queryClient, studio, t],
  );
  const savePresetsRef = useRef(savePresets);
  savePresetsRef.current = savePresets;

  // The contest's slates: what the composer picks from, and whether the
  // slate on air has a later save.
  const slatesQuery = useLiveQuery({
    queryKey: ['studio', String(contestId), 'slates'],
    queryFn: studio.slates,
    pace: SLATES_POLL_MS,
    // Every save of a slate is announced, so a later save shows at once.
    live: {
      channel: contestChannel(contestId),
      topics: 'studio.slates',
      spreadMs: 0,
    },
  });
  const slatesState = useQueryState(slatesQuery);
  const slateList =
    slatesState.status === 'data'
      ? (slatesState.data as { slates: SlateSummary[] }).slates
      : null;
  const laterSave =
    program.scene === 'slate' && program.version !== undefined
      ? slateList?.find(
          (slate) =>
            slate.id === program.slate &&
            slate.version > (program.version ?? 0),
        )
      : undefined;

  // A slate in preview with a later save than the one on air: preview
  // draws that save, which is what Update on air or the next take brings.
  const previewLatest =
    preview.scene === 'slate' &&
    slateList?.find(
      (slate) =>
        slate.id === preview.slate && slate.version > (preview.version ?? 0),
    );
  const previewShown = previewLatest
    ? { ...preview, version: previewLatest.version }
    : preview;

  // The danmaku tab shows only while danmaku is on; a failed read leaves
  // it out, as it was before anyone turned danmaku on.
  const danmakuState = useQueryState(useDanmaku(contestId));
  const danmaku =
    danmakuState.status === 'data' && danmakuState.data.enabled
      ? danmakuState.data
      : null;

  const sourcesQuery = useLiveQuery({
    queryKey: ['studio', String(contestId), 'sources'],
    queryFn: broadcast.sources,
    pace: SOURCES_POLL_MS,
    live: {
      pollOnly:
        "a source's state follows its overlay's heartbeats, which no event names",
    },
  });
  const sourcesState = useQueryState(sourcesQuery);
  const airing = useOnAir(show, program, now);
  const ranked = useMemo(
    () =>
      bySeverity(
        sourcesState.status === 'data' ? (sourcesState.data as Source[]) : [],
        airing,
        now,
      ),
    [sourcesState, airing, now],
  );
  // Only the overlays are what viewers see: the tablets, docks and halls'
  // screens stand apart, and count in no alarm.
  const overlays = ranked.filter(({ source }) => source.kind === 'overlay');
  const otherPages = ranked.filter(({ source }) => source.kind !== 'overlay');
  const counts = tally(overlays);
  const forgetSource = (source: string) =>
    void broadcast
      .forgetSource(source)
      .catch((error: unknown) =>
        toast.error(
          errorMessage(error, t('studio.console.sources.forgetFailed')),
        ),
      )
      .then(() => sourcesQuery.refetch());

  // What a pick from the standings, a run or a moment sets: the shot, with
  // the notice the bar already carries.
  const pick = useCallback(
    (scene: Scene, params: Record<string, unknown>) =>
      setDraft((current) => withNotice(current, scene, params)),
    [setDraft],
  );
  const boardRef = useRef(feed.board.data);
  useEffect(() => {
    boardRef.current = feed.board.data;
  }, [feed.board.data]);
  const inPreview = teamOf(cleanDraft);
  const boardPage =
    cleanDraft?.scene === 'board' && typeof cleanDraft.params.page === 'number'
      ? cleanDraft.params.page
      : 0;
  const boardAround =
    cleanDraft?.scene === 'board' &&
    typeof cleanDraft.params.around === 'number'
      ? cleanDraft.params.around
      : undefined;
  // The standings redraw only for a new board, filter or selection, never
  // for the clock's tick: these keep their identity between ticks.
  const boardView = useMemo(
    () =>
      cleanDraft?.scene === 'board'
        ? { page: boardPage, around: boardAround }
        : null,
    [cleanDraft?.scene, boardPage, boardAround],
  );
  const standingsPicks = useMemo(
    () => ({
      // In a split, a team's row adds it or takes it out; otherwise it
      // readies the team's card.
      onTeam: (row: BoardRow) =>
        setDraft((current) =>
          current?.scene === 'split'
            ? {
                scene: 'split',
                params: {
                  ...current.params,
                  rotate: undefined,
                  teams: toggleTeam(
                    boardRef.current,
                    current.params.teams,
                    row.user_id,
                  ),
                },
              }
            : withNotice(current, 'team', { team: row.user_id }),
        ),
      onBoardAround: (row: BoardRow) => pick('board', { around: row.user_id }),
      onProblem: (label: string) => pick('stats', { problem: label }),
      onBoardPage: (page: number) => pick('board', { page: page || undefined }),
    }),
    [pick],
  );
  const onAirTeam = teamOf(show?.program ?? null);
  const hasFeeds = Boolean(feed.feeds.data?.relay_url);
  const [lower, setLower] = useLower(contestId);
  const [tab, setTab] = useState('suggestions');
  const wallShown = hasFeeds && lower !== 'standings';
  const standingsShown = !hasFeeds || lower !== 'wall';
  const beside = wallShown && standingsShown;
  const wallLook = useWallLook();
  const [query, setQuery] = useState('');
  const places = feed.slates.floor;
  const seats = useMemo<Seats>(
    () => new Map(places?.map((place) => [place.user_id, place])),
    [places],
  );
  const suggestedTeams = useMemo(
    () =>
      suggested.flatMap((suggestion) => {
        const team = suggestionTeam(suggestion);
        return team === null ? [] : [team];
      }),
    [suggested],
  );
  const reasonText = useReasonText(feed.board.data);
  const reasons = useMemo(() => {
    const byTeam = new Map<number, string>();
    for (const suggestion of suggested) {
      const team = suggestionTeam(suggestion);
      if (team !== null && !byTeam.has(team)) {
        byTeam.set(team, reasonText(suggestion.reason));
      }
    }
    return byTeam;
  }, [reasonText, suggested]);
  const lowerSwitch = hasFeeds ? (
    <Choice
      label={t('studio.console.wall.switch')}
      value={lower}
      options={[
        { value: 'standings', label: t('studio.console.standings.title') },
        { value: 'both', label: t('studio.console.wall.sideBySide') },
        { value: 'wall', label: t('studio.console.wall.title') },
      ]}
      onChange={setLower}
      testId="lower-switch"
    />
  ) : undefined;

  return (
    <div
      className="flex min-h-0 flex-col lg:h-svh"
      data-testid="studio-console"
      onKeyDown={leaveField}
    >
      <StatusStrip
        title={contest?.title ?? ''}
        clock={clock}
        heldBack={feed.board.data?.held_back ?? false}
        holdsFromSeconds={
          feed.board.data?.full
            ? feed.board.data.holds_from_seconds
            : (feed.board.data?.holds_from_seconds ?? null)
        }
        live={feed.live}
        liveReason={feed.liveReason}
        pollMs={POLL_MS.show}
        counts={counts}
        held={held}
        notUpdatingMs={notUpdatingFor(
          [feed.show, feed.board, ...given(feed.runs)],
          feed.live === 'live',
          performance.now(),
          openedAt,
        )}
        screensWhileHeld={feed.feeds.data?.screens_while_held ?? false}
        actions={
          <>
            {show?.changed_by ? (
              <span className="whitespace-nowrap text-xs text-muted-foreground">
                {show.changed_by.startsWith('auto:')
                  ? t('studio.console.lastMoveAuto')
                  : t('studio.console.lastMove', { name: show.changed_by })}
              </span>
            ) : null}
            <Button asChild variant="ghost" size="sm">
              <Link to={`/contests/${contestId}/studio/slates`}>
                <LayoutTemplate />
                {t('studio.slates.title')}
              </Link>
            </Button>
            <Button asChild variant="ghost" size="sm">
              <Link to={`/contests/${contestId}/studio/screens`}>
                <MonitorSpeaker />
                {t('studio.venue.screensTitle')}
              </Link>
            </Button>
            <Button asChild variant="ghost" size="sm">
              <Link to={`/contests/${contestId}/studio/setup`}>
                <Settings2 />
                {t('studio.console.setup')}
              </Link>
            </Button>
          </>
        }
      />

      <div className="flex flex-col gap-3 p-3 lg:min-h-0 lg:flex-1">
        <AutoBanner
          auto={show?.auto}
          board={feed.board.data}
          nowMs={now}
          ownOnAir={Boolean(
            show?.auto?.own && sameShot(show.auto.own, show.program),
          )}
          onUndo={undo}
        />
        <div className="grid grid-cols-[minmax(0,1fr)] gap-3 lg:min-h-0 lg:flex-1 lg:grid-cols-[minmax(0,1fr)_22rem] lg:grid-rows-[auto_minmax(0,1fr)] xl:grid-cols-[minmax(0,1fr)_26rem]">
          <div className="flex min-w-0 gap-3 max-sm:flex-col">
            <Pane
              className={MONITOR}
              label={t('studio.console.preview')}
              tone="preview"
              aired={show?.aired ?? null}
              working={working}
              shot={previewShown}
              contest={contest}
              board={feed.board.data}
              runs={feed.runs.data}
              ceremony={feed.ceremony.data}
              pictures={feed.pictures}
              teamRuns={feed.teamRuns}
              feeds={feed.feeds.data}
              screens={screens}
              feedToken={feed.feedToken}
              slates={feed.slates}
              now={now}
              pinnedRun={show?.pinned_run ?? null}
              flags={
                overridden ? (
                  <span
                    className="text-xs text-amber-700 dark:text-amber-400"
                    data-testid="preview-overridden"
                  >
                    {t('studio.console.overridden')}
                  </span>
                ) : previewPending ? (
                  <span className="text-xs text-muted-foreground">
                    {t('studio.console.sending')}
                  </span>
                ) : setBy &&
                  !dirty &&
                  performance.now() - setBy.at < SET_BY_SHOWN_MS ? (
                  <span
                    className="truncate text-xs text-amber-700 dark:text-amber-400"
                    role="status"
                    data-testid="preview-set-by"
                  >
                    {t('studio.console.setBy', { name: setBy.name })}
                  </span>
                ) : previewLatest ? (
                  <span
                    className="text-xs text-amber-700 dark:text-amber-400"
                    data-testid="preview-latest-save"
                  >
                    {t('studio.console.slateLatest')}
                  </span>
                ) : onProgram ? (
                  <span
                    className="text-xs text-muted-foreground"
                    data-testid="preview-on-program"
                  >
                    {t('studio.console.onProgram')}
                  </span>
                ) : null
              }
            />
            <Pane
              className={MONITOR}
              label={t('studio.console.program')}
              tone="program"
              chatSince={show?.on_air_at_ms ?? null}
              aired={show?.aired ?? null}
              working={working}
              shot={program}
              contest={contest}
              board={onAir.board}
              runs={onAir.runs}
              ceremony={onAir.ceremony}
              pictures={feed.pictures}
              teamRuns={feed.teamRuns}
              feeds={feed.feeds.data}
              screens={screens}
              feedToken={feed.feedToken}
              slates={feed.slates}
              now={now}
              held={held}
              pinnedRun={show?.pinned_run ?? null}
              flags={
                <>
                  {program.scene === 'replay' &&
                  program.verdictAt !== undefined &&
                  readyInMs(program.verdictAt, now) > 0 ? (
                    <span
                      className="text-xs text-muted-foreground tabular-nums"
                      data-testid="replay-waiting"
                    >
                      {t('studio.console.replay.monitorWait', {
                        seconds: Math.ceil(
                          readyInMs(program.verdictAt, now) / 1000,
                        ),
                      })}
                    </span>
                  ) : null}
                  {laterSave ? (
                    <>
                      <span
                        className="text-xs text-amber-700 dark:text-amber-400"
                        data-testid="slate-not-on-air"
                      >
                        {t('studio.console.slateChanged')}
                      </span>
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        className="h-6 px-2 text-xs"
                        onClick={() =>
                          void send({
                            kind: 'update-slate',
                            slate: laterSave.id,
                          })
                        }
                        data-testid="slate-update-on-air"
                      >
                        {t('studio.console.slateUpdate')}
                      </Button>
                    </>
                  ) : null}
                  {held ? (
                    <span className="text-xs text-amber-700 dark:text-amber-400">
                      {t('studio.console.held')}
                    </span>
                  ) : null}
                </>
              }
            />
          </div>
          {/* On a narrow screen the column dissolves into the page: the next
              shot under the monitors, then the picker, then the tabs. */}
          <div className="min-w-0 gap-2 max-lg:contents lg:row-span-2 lg:flex lg:min-h-0 lg:flex-col lg:overflow-y-auto">
            <Button
              type="button"
              className={
                'h-11 justify-between px-4 text-base font-semibold ' +
                (onProgram
                  ? 'border border-red-600/50 bg-transparent text-red-700 hover:bg-red-600/10 dark:text-red-400'
                  : 'bg-red-600 text-white hover:bg-red-700')
              }
              disabled={!show || !cleanDraft}
              onClick={take}
              aria-busy={takes > 0}
              data-testid="take"
            >
              {takes > 0
                ? t('studio.console.taking')
                : t('studio.console.take')}
              <kbd
                className={
                  'rounded border px-1.5 font-mono text-xs font-normal ' +
                  (onProgram ? 'border-current/40' : 'border-white/60')
                }
              >
                {t('studio.console.keys.space')}
              </kbd>
            </Button>
            <div className="grid grid-cols-2 gap-2">
              <Button
                type="button"
                variant="outline"
                disabled={!show?.previous}
                onClick={undo}
              >
                <Undo2 />
                {t('studio.console.undo')}
                <kbd className="ml-auto rounded border px-1 font-mono text-xs text-muted-foreground">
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
                <kbd className="ml-auto rounded border px-1 font-mono text-xs text-muted-foreground">
                  {t('studio.console.keys.hold')}
                </kbd>
              </Button>
            </div>
            {hasFeeds ? (
              <ReplayButton
                offer={show?.replay_offer}
                unoffered={show?.replay_unoffered}
                board={feed.board.data}
                now={now}
                onAir={program.scene === 'replay'}
                onReady={setDraft}
              />
            ) : null}
            <AutoSwitch
              auto={show?.auto}
              state={autoState(show, suggestionsState, now)}
              scene={show?.program.scene}
              onChange={setAuto}
              onKeep={(paused) => void send({ kind: 'auto-pause', paused })}
            />
            {inPreview !== null ? (
              <TeamBrief
                board={feed.board.data}
                runs={feed.runs.data}
                teamRuns={feed.teamRuns}
                team={inPreview}
              />
            ) : null}
            {draft ? (
              <section
                className="shrink-0"
                aria-label={t('studio.console.next')}
              >
                <Composer
                  scenes={scenes}
                  draft={draft}
                  onChange={setDraft}
                  board={feed.board.data}
                  presets={presets}
                  onSavePresets={savePresets}
                  hasFeeds={hasFeeds}
                  onOpenSlates={() => setTab('slates')}
                />
              </section>
            ) : null}
            <Tabs
              value={tab}
              onValueChange={setTab}
              className="flex min-h-48 flex-col max-lg:order-2 max-lg:h-[24rem] lg:flex-1"
            >
              <TabsList className="self-start">
                <TabsTrigger value="suggestions">
                  {t('studio.suggestions.title')}
                </TabsTrigger>
                <TabsTrigger value="runs">
                  {t('studio.console.runs.title')}
                </TabsTrigger>
                {scenes.includes('slate') ? (
                  <TabsTrigger value="slates">
                    {t('studio.slates.title')}
                  </TabsTrigger>
                ) : null}
                <TabsTrigger value="sources">
                  {t('studio.console.sources.title')}
                </TabsTrigger>
                <TabsTrigger value="log">
                  {t('studio.console.log.title')}
                </TabsTrigger>
                {danmaku ? (
                  <TabsTrigger value="danmaku">
                    {t('studio.danmaku.title')}
                  </TabsTrigger>
                ) : null}
              </TabsList>
              <TabsContent
                value="suggestions"
                className="min-h-0 overflow-y-auto"
              >
                <SuggestionList
                  state={suggestionsState}
                  board={feed.board.data}
                  setupHref={`/contests/${contestId}/studio/setup`}
                  onPick={(suggestion) => pickShot(suggestion.shot)}
                  shotName={(suggestion) => {
                    const shot = t(
                      `studio.console.scenes.${suggestion.shot.scene}`,
                    );
                    // A team's feed plays its webcam alone while screens
                    // may not go on air: said here, so a pick never
                    // surprises.
                    return hasFeeds &&
                      !screens &&
                      CAM_ONLY_SCENES.has(suggestion.shot.scene)
                      ? t('studio.suggestions.webcamOnly', { shot })
                      : shot;
                  }}
                />
              </TabsContent>
              <TabsContent value="runs" className="flex min-h-0 flex-col">
                <RunsFeed
                  runs={feed.runs.data}
                  pinned={show?.pinned_run ?? null}
                  onPin={(run) => void send({ kind: 'pin', run })}
                  onTeam={(run) => pick('team', { team: run.user_id })}
                  onFirstSolve={(run) =>
                    pick('first-solve', { problem: run.label })
                  }
                />
              </TabsContent>
              {scenes.includes('slate') ? (
                <TabsContent value="slates" className="min-h-0 overflow-y-auto">
                  <SlateCards
                    chosen={
                      draft?.scene === 'slate' &&
                      typeof draft.params.slate === 'number'
                        ? draft.params.slate
                        : null
                    }
                    onChoose={(slate) =>
                      setDraft({ scene: 'slate', params: { slate } })
                    }
                    slates={slateList}
                    href={`/contests/${contestId}/studio/slates`}
                    source={feed.slates}
                    data={slateData}
                  />
                </TabsContent>
              ) : null}
              <TabsContent value="sources" className="min-h-0 overflow-y-auto">
                <QueryView query={sourcesQuery}>
                  {() => (
                    <Sources
                      contestId={contestId}
                      overlays={overlays}
                      others={otherPages}
                      onForget={forgetSource}
                    />
                  )}
                </QueryView>
              </TabsContent>
              <TabsContent value="log" className="min-h-0 overflow-y-auto">
                <ShowLog
                  contestId={contestId}
                  version={show?.version ?? 0}
                  board={feed.board.data}
                  slates={slateList}
                />
              </TabsContent>
              {danmaku ? (
                <TabsContent value="danmaku" className="flex min-h-0 flex-col">
                  <DanmakuPanel
                    danmaku={danmaku}
                    onAir={
                      chatUp(show?.on_air_at_ms, now)
                        ? chatOf(show?.program.params)
                        : null
                    }
                    inPreview={chatOf(show?.preview?.params)?.msgId ?? null}
                    onPick={(msgId) =>
                      void send({ kind: 'chat-preview', msgId })
                    }
                    onOff={() => void send({ kind: 'chat-off' })}
                  />
                </TabsContent>
              ) : null}
            </Tabs>
          </div>
          <div
            className={cn(
              'grid min-h-0 grid-rows-[minmax(0,1fr)] gap-3 max-lg:order-1 max-lg:h-[28rem]',
              beside &&
                'max-md:h-[52rem] max-md:grid-rows-[minmax(0,1fr)_minmax(0,1fr)]',
              // Beside the standings the wall is a column or two of tiles.
              beside && 'md:grid-cols-[minmax(0,1fr)_minmax(15rem,34%)]',
            )}
            data-lower={hasFeeds ? lower : 'standings'}
          >
            {standingsShown ? (
              <Standings
                board={feed.board.data}
                inPreview={inPreview}
                onAir={onAirTeam}
                filterRef={searchRef}
                boardView={boardView}
                query={query}
                seats={seats}
                onQuery={setQuery}
                beside={beside}
                heading={lowerSwitch}
                {...standingsPicks}
              />
            ) : null}
            {wallShown ? (
              <FeedWall
                contestId={contestId}
                board={feed.board.data}
                relayUrl={feed.feeds.data?.relay_url ?? null}
                feedToken={feed.feedToken}
                pictures={feed.pictures}
                inPreview={inPreview}
                onAir={onAirTeam}
                suggested={suggestedTeams}
                reasons={reasons}
                heldBack={feed.board.data?.held_back ?? false}
                screens={screens}
                screensWhileHeld={feed.feeds.data?.screens_while_held ?? false}
                onTeam={standingsPicks.onTeam}
                onTake={take}
                look={wallLook}
                query={query}
                onQuery={setQuery}
                beside={beside}
                filterRef={searchRef}
                heading={beside ? undefined : lowerSwitch}
              />
            ) : null}
          </div>
        </div>
      </div>
    </div>
  );
}

/** Which the console shows below the monitors: the standings, the feed
    wall, or both side by side, kept per contest on this computer. */
type Lower = 'standings' | 'both' | 'wall';
const LOWERS: readonly Lower[] = ['standings', 'both', 'wall'];
/** From this window width the standings and the wall fit side by side with
    every problem's column in view. */
const BESIDE_FROM_PX = 1600;

function useLower(contestId: number): [Lower, (next: Lower) => void] {
  const key = `broccoli-studio-lower-${contestId}`;
  const [lower, setLowerState] = useState<Lower>(() => {
    const kept = LOWERS.find((value) => value === localStorage.getItem(key));
    return kept ?? (window.innerWidth >= BESIDE_FROM_PX ? 'both' : 'standings');
  });
  const setLower = useCallback(
    (next: Lower) => {
      localStorage.setItem(key, next);
      setLowerState(next);
    },
    [key],
  );
  return [lower, setLower];
}

/**
 * Enter or Esc in a one-line field leaves it, so Space takes again. Not
 * while an input method composes: there they pick or drop its words.
 */
function leaveField(event: ReactKeyboardEvent) {
  if (event.key !== 'Enter' && event.key !== 'Escape') return;
  if (event.nativeEvent.isComposing) return;
  if (event.target instanceof HTMLInputElement) event.target.blur();
}

/** `scene` with `params`, keeping the notice of `current` where the scene
    has the bar. */
function withNotice(
  current: Shot | null,
  scene: Scene,
  params: Record<string, unknown>,
): Shot {
  const notice = current?.params.notice;
  return {
    scene,
    params:
      typeof notice === 'string' && WITH_NOTICE.includes(scene)
        ? { ...params, notice }
        : params,
  };
}

/** The team a shot is about: a team card's, or the team a board centres on. */
function teamOf(shot: Shot | null): number | null {
  if (!shot) return null;
  const team =
    shot.scene === 'team'
      ? shot.params.team
      : shot.scene === 'board'
        ? shot.params.around
        : undefined;
  return typeof team === 'number' ? team : null;
}

/** The console's key could not be made: why, and a way to try again. */
export function KeyFailed({
  message,
  onRetry,
}: {
  message: string;
  onRetry: () => void;
}) {
  const { t } = useTranslation();
  return (
    <div
      className="flex flex-col items-start gap-2 rounded-md border px-3 py-2 text-sm"
      role="alert"
      data-testid="console-key-failed"
    >
      <span>{message}</span>
      <Button type="button" variant="outline" size="sm" onClick={onRetry}>
        {t('studio.console.retry')}
      </Button>
    </div>
  );
}
