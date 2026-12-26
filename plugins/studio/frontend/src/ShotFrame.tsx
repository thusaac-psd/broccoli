import { Faces } from '@broccoli/web-sdk/motion';
import type { ReactNode } from 'react';

import { contestClock, contestLength, elapsedAtMs } from './clock.ts';
import type {
  Aired,
  BoardFeed,
  CeremonyFeed,
  FeedSettings,
  RunFeed,
  ScreenContest,
} from './feed/types.ts';
import type {
  FeedToken,
  Pictures,
  StudioCall,
  TeamRuns,
} from './feed/use-screen-feed.ts';
import { feedUrl, shotFeeds } from './feed/whep.ts';
import { useHeldTime } from './held.ts';
import { ReplayClip } from './replay/ReplayClip.tsx';
import { ReplayStory } from './replay/ReplayStory.tsx';
import { Bar } from './scenes/Bar.tsx';
import { Board } from './scenes/Board.tsx';
import {
  ChatLine,
  FirstSolveCard,
  firstSolveOf,
  HoldFrame,
  LowerThird,
  PausedCard,
  ReplayMark,
} from './scenes/Cards.tsx';
import { Ceremony } from './scenes/Ceremony.tsx';
import {
  Feed,
  type FeedAddress,
  FeedFallback,
  NameBar,
  Split,
} from './scenes/Feeds.tsx';
import { Stats } from './scenes/Stats.tsx';
import { TeamCard, teamOf, WorkingMark } from './scenes/TeamCard.tsx';
import { Ticker } from './scenes/Ticker.tsx';
import type { SceneShot } from './shot.ts';
import { SlateScene, type SlateSource } from './slate/SlateScene.tsx';
import { rotation } from './split.ts';

interface Props {
  shot: SceneShot;
  contest: ScreenContest;
  /** The public board and runs: what a broadcast key reads. */
  board: BoardFeed | null;
  runs: RunFeed | null;
  /** The awards ceremony as revealed so far, where the contest has one. */
  ceremony: CeremonyFeed | null;
  /** The board's team pictures, loaded with the key. */
  pictures: Pictures;
  /** Server time, epoch milliseconds. */
  now: number;
  /** The frame is held: what moves on by itself (the ticker, a rotating
      split, a page of tiles) stays; clocks and live video go on. */
  held?: boolean;
  /** The run the director keeps on the ticker. */
  pinnedRun?: number | null;
  /** One team's runs, read for the team card's timeline. */
  teamRuns?: TeamRuns;
  /** Where team feeds play from; none plays without a relay. */
  feeds?: FeedSettings | null;
  /** Team screens may go on air (`screensOnAir`); otherwise every team
      feed is a webcam. */
  screens?: boolean;
  /** The feed token to show the relay. */
  feedToken?: FeedToken;
  /** Where the slate scene reads slates and their pictures. */
  slates?: SlateSource;
  /** When the shot went on air, epoch milliseconds: its danmaku shows for
      `CHAT_ON_AIR_MS` from then. Left out, as in preview, it shows while
      the shot has one; `false` never shows one. */
  chatSince?: number | null | false;
  /** This frame plays sound: the program overlay's alone, so a slate's
      test tone is heard on air and stops when the slate leaves it. */
  audible?: boolean;
  /** Plays the replay on air: the program overlay's alone. Elsewhere a
      replay draws the team's photo in the clip's place. */
  replay?: { atMs: number; call: StudioCall } | null;
  /** The last high story on air: what a replay of it says it shows. */
  aired?: Aired | null;
  /** The teams to mark as at work on their screens (`useWorkingMarks`):
      marked over the top corner of a team focus's feed and of each split
      panel, only while screens may go on air. */
  working?: ReadonlySet<number>;
}

/** How long a danmaku stays on air once taken. Pinned to the server's
    `danmaku::ON_AIR_MS`. */
export const CHAT_ON_AIR_MS = 12_000;

/** Whether a danmaku taken at `since` is still up at `now`; one with no
    time stays up. */
export const chatUp = (since: number | null | undefined, now: number) =>
  since == null || now - since < CHAT_ON_AIR_MS;

/** The big slot of the team focus scene, and its name bar. */
const FOCUS = { x: 64, y: 48, w: 1280, h: 720 };

/**
 * One 1920×1080 frame of the broadcast: `shot` drawn from the public feeds.
 * The program overlay draws it full screen; the director console draws the
 * same frame, scaled, for preview and program, so what the director sees is
 * what goes on air.
 */
export function ShotFrame({
  shot,
  contest,
  board,
  runs,
  ceremony,
  pictures,
  now,
  held = false,
  pinnedRun = null,
  teamRuns,
  feeds = null,
  screens = false,
  feedToken,
  slates,
  chatSince,
  audible = false,
  replay = null,
  aired = null,
  working,
}: Props) {
  const turn = useHeldTime(held, now);
  // Held screens hold the mark too: it says what a screen shows.
  const marked = screens ? working : undefined;
  const relay = feeds?.relay_url ?? null;
  const copies = feeds?.small_copies ?? false;
  const address: FeedAddress = (row, kind) =>
    relay ? feedUrl(relay, contest.id, row.user_id, kind) : null;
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
      {runs ? (
        <Ticker
          feed={runs}
          board={board}
          now={now}
          held={held}
          pinned={pinnedRun}
        />
      ) : null}
    </>
  );

  let scene: ReactNode = null;
  switch (shot.scene) {
    case 'board':
      scene = desk();
      break;
    case 'team': {
      // A team the public board does not list keeps the desk up.
      const row =
        board && shot.team !== undefined ? teamOf(board, shot.team) : null;
      if (!board || !row) {
        scene = desk();
        break;
      }
      // With a relay, the big slot plays the team's screen and the card's
      // photo slot its webcam; while screens may not go on air, or when
      // the director asks, the big slot plays the webcam and no screen is
      // on air.
      const plays = shotFeeds('team', shot.view, screens);
      const fallback = <FeedFallback row={row} pictures={pictures} />;
      scene = (
        <>
          {relay ? (
            <>
              <Feed
                key={`${row.user_id}-${plays.main}`}
                url={address(row, plays.main)}
                token={feedToken}
                copies={copies}
                slot={FOCUS}
                fallback={fallback}
              />
              <Faces
                id={marked?.has(row.user_id) ? 'working' : null}
                className="working-corner pop"
                style={{ left: FOCUS.x + 8, top: FOCUS.y + 8 }}
              >
                <WorkingMark />
              </Faces>
              <div className="focusbar">
                <NameBar row={row} held={board.held_back} />
              </div>
            </>
          ) : null}
          <TeamCard
            board={board}
            row={row}
            runs={runs}
            pictures={pictures}
            teamRuns={teamRuns}
            lengthSeconds={contestLength(contest)}
            held={held}
            webcam={
              relay && plays.cam ? (
                <Feed
                  key={`${row.user_id}-cam`}
                  url={address(row, 'cam')}
                  token={feedToken}
                  copies={copies}
                  slot={{ x: 0, y: 0, w: 480, h: 270 }}
                  fallback={fallback}
                />
              ) : undefined
            }
          />
        </>
      );
      break;
    }
    case 'split': {
      const teams = shot.rotate
        ? rotation(board, shot.rotate, turn)
        : (shot.teams ?? []);
      const plays = shotFeeds('split', shot.view, screens);
      scene = (
        <>
          {board ? (
            <Split
              board={board}
              teams={teams}
              kind={plays.main}
              withCam={plays.cam}
              address={address}
              copies={copies}
              token={feedToken}
              pictures={pictures}
              working={marked}
            />
          ) : null}
        </>
      );
      break;
    }
    case 'stats':
      scene = (
        <>
          {board ? (
            <Stats
              board={board}
              problem={shot.problem}
              ended={clock.state === 'ended'}
            />
          ) : null}
        </>
      );
      break;
    case 'first-solve':
      // The card alone over the hall, in type a phone's portrait player
      // reads; before the board marks the solve, the desk stays up.
      scene =
        board && shot.problem && firstSolveOf(board, shot.problem) ? (
          <>
            <FirstSolveCard board={board} label={shot.problem} />
          </>
        ) : (
          desk()
        );
      break;
    case 'paused':
      scene = (
        <>
          <PausedCard reason={shot.reason ?? null} note={shot.note ?? null} />
        </>
      );
      break;
    case 'lower-third':
      scene = (
        <>
          {shot.name ? (
            <LowerThird name={shot.name} role={shot.role ?? null} />
          ) : null}
        </>
      );
      break;
    case 'hold':
      scene = <HoldFrame text={shot.text ?? null} clock={clock} />;
      break;
    case 'slate':
      // A slate that cannot be drawn (deleted, unreadable) holds the frame
      // with the text hold, never a blank one.
      scene = (
        <SlateScene
          id={shot.slate ?? null}
          version={shot.version ?? null}
          source={slates}
          data={{ contest, board, runs, now, turn, audible }}
          fallback={<HoldFrame text={null} clock={clock} />}
        />
      );
      break;
    case 'ceremony':
      // Before a presenter starts it, or where the contest has none, the
      // desk stays up.
      scene = ceremony?.started ? (
        <>
          <Ceremony feed={ceremony} />
        </>
      ) : (
        desk()
      );
      break;
    case 'replay': {
      // The team's webcam around the verdict in the big slot, named, with
      // the team card beside it; a team the public board does not list
      // keeps the desk up.
      const row =
        board && shot.team !== undefined ? teamOf(board, shot.team) : null;
      if (!board || !row) {
        scene = desk();
        break;
      }
      const fallback = <FeedFallback row={row} pictures={pictures} />;
      scene = (
        <>
          {replay && shot.verdictAt !== undefined ? (
            <ReplayClip
              key={replay.atMs}
              atMs={replay.atMs}
              verdictAtMs={shot.verdictAt}
              now={now}
              call={replay.call}
              slot={FOCUS}
              fallback={fallback}
            />
          ) : (
            <div
              className="feed"
              data-state="none"
              style={{
                left: FOCUS.x,
                top: FOCUS.y,
                width: FOCUS.w,
                height: FOCUS.h,
              }}
            >
              <div className="fallback">{fallback}</div>
            </div>
          )}
          <div className="focusbar">
            <NameBar row={row} held={board.held_back} />
          </div>
          <ReplayStory
            why={
              aired &&
              aired.team === shot.team &&
              aired.verdict_at_ms === shot.verdictAt
                ? aired.why
                : null
            }
            elapsedMs={
              shot.verdictAt === undefined
                ? null
                : elapsedAtMs(contest, now, shot.verdictAt)
            }
          />
          <ReplayMark />
          <TeamCard
            board={board}
            row={row}
            runs={runs}
            pictures={pictures}
            teamRuns={teamRuns}
            lengthSeconds={contestLength(contest)}
            held={held}
            bare
          />
        </>
      );
      break;
    }
    case 'blank':
      scene = null;
      break;
    default:
      scene = shot.scene satisfies never;
  }
  const chat =
    shot.chat && chatSince !== false && chatUp(chatSince, now)
      ? shot.chat
      : null;
  // The bar stays on air across cuts between shots that both have it, so
  // it never fades out and back in with the scenes around it.
  const barred = !['hold', 'slate', 'blank'].includes(shot.scene);
  return (
    <div className="bc-screen" data-scene={shot.scene}>
      {/* A new shot enters as the last one leaves; the same shot with new
          data does neither. */}
      <Faces id={scene === null ? null : sceneKey(shot)} className="scene">
        {scene}
      </Faces>
      <Faces id={barred ? 'bar' : null} className="layer">
        {bar}
      </Faces>
      <Faces id={chat ? `${chat.name}\n${chat.text}` : null} className="layer">
        {chat ? <ChatLine name={chat.name} text={chat.text} /> : null}
      </Faces>
    </div>
  );
}

/**
 * Which shots are one scene on screen: the board is one, whatever its page
 * or the team it centres on, so a page turn scrolls the board rather than
 * cutting to a new one. Slates are one: the scene dissolves from each to the
 * next once that one is read. Words the shot carries (a lower third's name, a
 * hold's text) make it another scene, so new words dissolve in with their
 * panel rather than resizing it in a frame.
 */
function sceneKey(shot: SceneShot): string {
  if (shot.scene === 'board') return 'board';
  if (shot.scene === 'slate') return 'slate';
  return [shotName(shot), shot.name, shot.role, shot.text]
    .filter((part) => part !== undefined && part !== null)
    .join('\n');
}

/** A shot as the studio's list of sources shows it: `first-solve:C`. */
export function shotName(shot: SceneShot): string {
  const detail =
    shot.problem ??
    (shot.rotate !== undefined ? `rotate${shot.rotate}` : undefined) ??
    (shot.teams?.length ? shot.teams.join(',') : undefined) ??
    (shot.slate !== undefined
      ? `${shot.slate}@${shot.version ?? ''}`
      : undefined) ??
    (shot.team !== undefined
      ? String(shot.team)
      : shot.page !== undefined
        ? `p${shot.page + 1}`
        : null);
  return (detail ? `${shot.scene}:${detail}` : shot.scene).slice(0, 200);
}
