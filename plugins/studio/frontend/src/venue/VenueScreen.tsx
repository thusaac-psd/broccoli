import { useServerNow } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { type ReactNode, useEffect, useMemo, useRef, useState } from 'react';
import { useLocation } from 'react-router';

import {
  dataAgeMs,
  screensOnAir,
  useScreenFeed,
} from '../feed/use-screen-feed.ts';
import { useFontsReady } from '../fonts.ts';
import { useHeartbeat } from '../heartbeat.ts';
import { useHeldData } from '../held.ts';
import { Qr } from '../setup/Qr.tsx';
import { resolveShot, type SceneShot } from '../shot.ts';
import { ShotFrame, shotName } from '../ShotFrame.tsx';
import { venueSource } from './api.ts';
import { type Report, storedKey, useVenueHello } from './hello.ts';

/** How long a screen keeps its last frame when its data stops coming,
    before it shows the holding card. */
const HOLD_AFTER_MS = 60_000;

/**
 * A venue screen: a hall projector, a lobby TV or a team machine, opened
 * at `/screen/contests/{id}/venue`, full screen in a kiosk browser. Until
 * it is paired it shows a large code to pair it by on the Screens page;
 * then it shows what its group, or the screen itself, is assigned. Nothing
 * on it asks for a click, and it never shows an error or a spinner: a
 * screen that loses the server keeps its last frame, then shows a plain
 * card with the contest's name. The Screens page says what went wrong.
 */
export function VenueScreen() {
  const { pathname } = useLocation();
  const contestId = Number(/\/contests\/(\d+)\//.exec(pathname)?.[1]);
  const latest = useRef<Report>({
    width: 0,
    height: 0,
    live: false,
    showing: 'code',
    fault: null,
  });
  const {
    data: answer,
    isError: unheard,
    refetch,
    dataUpdatedAt,
  } = useVenueHello(contestId, () => ({
    ...latest.current,
    width: innerWidth,
    height: innerHeight,
  }));
  const paired = Boolean(answer?.name);
  // Read again whenever an answer may have brought or dropped the key.
  const key = useMemo(
    () => (paired ? storedKey(contestId) : null),
    [contestId, paired, answer?.key],
  );
  const feed = useScreenFeed(contestId, key, {
    onVenue: () => void refetch(),
  });
  const now = useServerNow(250);
  const fontsReady = useFontsReady();
  const identifying = useIdentify(answer?.identify_ms ?? 0, dataUpdatedAt);
  useWakeLock();

  const item = answer ? answer.showing : null;
  const known = useRef<SceneShot>({ scene: 'blank' });
  const shot = resolveShot(
    item?.kind === 'shot' ? item.shot : feed.show.data?.program,
    known.current,
  );
  known.current = shot;
  // Hold is the program's: a screen on a shot of its own follows the contest.
  // The data is kept from the moment the show is held whatever the screen
  // shows, so one moved to the program then draws what the stream draws.
  const showHeld = feed.show.data?.held ?? false;
  const held = item?.kind === 'program' && showHeld;
  const live = {
    board: feed.board.data,
    runs: feed.runs.data,
    ceremony: feed.ceremony.data,
  };
  const kept = useHeldData(showHeld, live);
  const { board, runs, ceremony } = held ? kept : live;
  const age = key ? dataAgeMs(feed, performance.now()) : null;
  const holding =
    !key || !feed.contest.data || (age !== null && age > HOLD_AFTER_MS);
  const contest = feed.contest.data;
  const screens = screensOnAir(feed, now, performance.now(), 'hall');
  const showing = !paired
    ? 'code'
    : holding
      ? 'holding'
      : fontsReady
        ? shotName(shot)
        : 'loading';
  latest.current = {
    width: innerWidth,
    height: innerHeight,
    live: feed.live === 'live',
    showing,
    fault:
      paired && !key
        ? 'no-key'
        : unheard || (age !== null && age > HOLD_AFTER_MS)
          ? 'offline'
          : null,
  };

  useHeartbeat({
    contestId,
    key,
    kind: 'venue',
    watched: true,
    source: answer ? venueSource(answer.id) : '',
    showing,
    showVersion: feed.show.data?.version ?? null,
    dataAgeMs: () => dataAgeMs(feed, performance.now()),
  });

  if (!answer) return <div className="bc-venue" />;
  if (!paired) return <Pairing contestId={contestId} code={answer.code} />;
  let frame: ReactNode;
  if (holding || !contest) {
    frame = <Holding title={answer.contest_title} />;
  } else if (!fontsReady) {
    // Nothing until the faces are in, so the frame never swaps on the
    // hall's screen.
    frame = null;
  } else {
    frame = (
      <Fitted>
        <ShotFrame
          shot={shot}
          contest={contest}
          board={board}
          runs={runs}
          ceremony={ceremony}
          pictures={feed.pictures}
          now={now}
          held={held}
          pinnedRun={feed.show.data?.pinned_run ?? null}
          teamRuns={feed.teamRuns}
          feeds={feed.feeds.data}
          screens={screens}
          feedToken={feed.feedToken}
          slates={feed.slates}
          // A viewer's danmaku is for the stream, never the hall's screens.
          chatSince={false}
          aired={feed.show.data?.aired ?? null}
        />
      </Fitted>
    );
  }
  return (
    <div className="bc-venue">
      {frame}
      {identifying && (
        <div className="bc-venue-name" data-testid="venue-name">
          {answer.name}
        </div>
      )}
    </div>
  );
}

/** Whether the screen shows its name large now: for `ms` from the answer
    read at `readAt`, as the studio asks once it is paired or when staff
    press Identify. */
function useIdentify(ms: number, readAt: number): boolean {
  const [on, setOn] = useState(false);
  useEffect(() => {
    if (ms <= 0) return;
    setOn(true);
    const timer = setTimeout(() => setOn(false), ms);
    return () => clearTimeout(timer);
  }, [ms, readAt]);
  return on;
}

/**
 * The 1920×1080 frame scaled to whatever display the screen is, centred
 * with dark bars where the shape differs: a projector at 1280×800 shows the
 * whole frame, a 4K TV a sharp one.
 */
function Fitted({ children }: { children: ReactNode }) {
  const [scale, setScale] = useState(1);
  useEffect(() => {
    const fit = () =>
      setScale(Math.min(innerWidth / 1920, innerHeight / 1080) || 1);
    fit();
    addEventListener('resize', fit);
    return () => removeEventListener('resize', fit);
  }, []);
  return (
    <div
      className="bc-venue-frame"
      style={{ transform: `translate(-50%, -50%) scale(${scale})` }}
    >
      {children}
    </div>
  );
}

/** The code a new screen shows, readable from the back of a hall, and a
    QR code that opens the Screens page with the code filled in. */
function Pairing({
  contestId,
  code,
}: {
  contestId: number;
  code: string | null;
}) {
  const { t } = useTranslation();
  return (
    <div className="bc-venue bc-pairing" data-testid="venue-pairing">
      <span className="bc-pairing-label">{t('studio.venue.pairLabel')}</span>
      {code && (
        <span className="bc-pairing-code" data-testid="venue-code">
          {code}
        </span>
      )}
      <span className="bc-pairing-hint">{t('studio.venue.pairHint')}</span>
      {code && (
        <div className="bc-pairing-qr">
          <Qr
            text={`${location.origin}/contests/${contestId}/studio/screens?code=${encodeURIComponent(code)}`}
            label={t('studio.venue.pairQr')}
            size={180}
          />
        </div>
      )}
    </div>
  );
}

/** What a paired screen shows with nothing to draw: the contest's name. */
function Holding({ title }: { title: string | null }) {
  return (
    <div className="bc-pairing" data-testid="venue-holding">
      <span className="bc-holding-title">{title}</span>
    </div>
  );
}

/** Keeps the display awake while the page is shown: asked at once (which
    a kiosk browser allows), again each time the page comes back, and on
    the first touch where a browser asks for one; the first touch also
    goes full screen. Browsers without a wake lock rely on the kiosk's own
    power settings. */
function useWakeLock() {
  useEffect(() => {
    const lock = (
      navigator as Navigator & {
        wakeLock?: { request: (type: 'screen') => Promise<unknown> };
      }
    ).wakeLock;
    const request = () => {
      if (lock && document.visibilityState === 'visible') {
        lock.request('screen').catch(() => {});
      }
    };
    const touched = () => {
      request();
      if (!document.fullscreenElement) {
        document.documentElement.requestFullscreen?.().catch(() => {});
      }
    };
    request();
    document.addEventListener('visibilitychange', request);
    addEventListener('pointerdown', touched);
    return () => {
      document.removeEventListener('visibilitychange', request);
      removeEventListener('pointerdown', touched);
    };
  }, []);
}
