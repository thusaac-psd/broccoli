import { useServerNow } from '@broccoli/web-sdk/api';
import { screenKey, screenParams } from '@broccoli/web-sdk/screen';
import { type ReactNode, useMemo, useRef } from 'react';
import { useLocation } from 'react-router';

import { contestClock } from './clock.ts';
import type { BoardFeed, RunFeed } from './feed/types.ts';
import { dataAgeMs, useScreenFeed } from './feed/use-screen-feed.ts';
import { useFontsReady } from './fonts.ts';
import { useHeartbeat } from './heartbeat.ts';
import { Bar } from './scenes/Bar.tsx';
import { Board } from './scenes/Board.tsx';
import {
  FirstSolveCard,
  firstSolveOf,
  HoldFrame,
  LowerThird,
  PausedCard,
} from './scenes/Cards.tsx';
import { Check } from './scenes/Check.tsx';
import { Ticker } from './scenes/Ticker.tsx';
import { resolveShot, type SceneShot } from './shot.ts';

/**
 * The program overlay: what the director has on air, drawn over the
 * broadcast's video at 1920×1080 with a transparent background. OBS opens
 * it as a browser source at `/screen/contests/{id}/program#key=bk_…`;
 * `#lang=` picks its language, `#source=` names it in the studio's list of
 * sources, and `#check` shows what it found instead of the show.
 */
export function ProgramScreen() {
  // The host matches the page by its pattern but passes no params: the
  // contest comes from the address.
  const { pathname } = useLocation();
  const contestId = Number(/\/contests\/(\d+)\//.exec(pathname)?.[1]);
  const params = useMemo(() => screenParams(), []);
  const key = screenKey(params);
  const feed = useScreenFeed(contestId, key);
  const now = useServerNow(250);
  const fontsReady = useFontsReady();

  // What is on air: an unknown scene (a newer console's) keeps the last one
  // this screen knows, so the frame never goes blank by surprise.
  const known = useRef<SceneShot>({ scene: 'blank' });
  const shot = resolveShot(feed.show.data?.program, known.current);
  known.current = shot;

  // A held show keeps the contest data it had when the hold began; the
  // clock still runs. A screen that opens while the show is held has no
  // such data, so it keeps the first it reads.
  const held = feed.show.data?.held ?? false;
  const pinned = useRef<{ board: BoardFeed | null; runs: RunFeed | null }>({
    board: null,
    runs: null,
  });
  pinned.current = {
    board: held ? (pinned.current.board ?? feed.board.data) : feed.board.data,
    runs: held ? (pinned.current.runs ?? feed.runs.data) : feed.runs.data,
  };
  const { board, runs } = pinned.current;

  const showing = fontsReady ? shotName(shot) : 'loading';
  useHeartbeat({
    contestId,
    key,
    source: params.get('source')?.trim() || 'program',
    showing,
    showVersion: feed.show.data?.version ?? null,
    dataAgeMs: () => dataAgeMs(feed, performance.now()),
  });

  if (params.has('check')) {
    return (
      <div className="bc-screen">
        <Check contestId={contestId} hasKey={key !== null} feed={feed} />
      </div>
    );
  }
  // Nothing until both faces are in, so no face swaps on air.
  if (!fontsReady || !feed.contest.data) return <div className="bc-screen" />;

  const contest = feed.contest.data;
  const clock = contestClock(contest, now, board?.holds_from_seconds);
  const bar = (
    <Bar
      title={contest.title}
      clock={clock}
      heldBack={board?.held_back ?? false}
      notice={shot.notice ?? null}
    />
  );
  const desk = () => (
    <>
      {board ? (
        <Board board={board} page={shot.page} around={shot.around} />
      ) : null}
      {runs ? <Ticker feed={runs} /> : null}
      {bar}
    </>
  );

  let scene: ReactNode = null;
  switch (shot.scene) {
    case 'board':
      scene = desk();
      break;
    case 'first-solve':
      // The card alone over the hall, in type a phone's portrait player
      // reads; before the board marks the solve, the desk stays up.
      scene =
        board && shot.problem && firstSolveOf(board, shot.problem) ? (
          <>
            <FirstSolveCard board={board} label={shot.problem} />
            {bar}
          </>
        ) : (
          desk()
        );
      break;
    case 'paused':
      scene = (
        <>
          <PausedCard reason={shot.reason ?? null} note={shot.note ?? null} />
          {bar}
        </>
      );
      break;
    case 'lower-third':
      scene = (
        <>
          {shot.name ? (
            <LowerThird name={shot.name} role={shot.role ?? null} />
          ) : null}
          {bar}
        </>
      );
      break;
    case 'hold':
      scene = <HoldFrame text={shot.text ?? null} clock={clock} />;
      break;
    case 'blank':
      scene = null;
      break;
    default:
      scene = shot.scene satisfies never;
  }
  return (
    <div className="bc-screen" data-scene={shot.scene}>
      {/* A new shot enters; the same shot with new data does not. */}
      <div className="scene" key={shotName(shot)}>
        {scene}
      </div>
    </div>
  );
}

/** A shot as the studio's list of sources shows it: `first-solve:C`. */
function shotName(shot: SceneShot): string {
  const detail =
    shot.problem ?? (shot.page !== undefined ? `p${shot.page + 1}` : null);
  return (detail ? `${shot.scene}:${detail}` : shot.scene).slice(0, 200);
}
