import type { ReactNode } from 'react';

import { contestClock, contestLength } from './clock.ts';
import type {
  BoardFeed,
  CeremonyFeed,
  RunFeed,
  ScreenContest,
} from './feed/types.ts';
import type { Pictures, TeamRuns } from './feed/use-screen-feed.ts';
import { Bar } from './scenes/Bar.tsx';
import { Board } from './scenes/Board.tsx';
import {
  FirstSolveCard,
  firstSolveOf,
  HoldFrame,
  LowerThird,
  PausedCard,
} from './scenes/Cards.tsx';
import { Ceremony } from './scenes/Ceremony.tsx';
import { Stats } from './scenes/Stats.tsx';
import { TeamCard, teamOf } from './scenes/TeamCard.tsx';
import { Ticker } from './scenes/Ticker.tsx';
import type { SceneShot } from './shot.ts';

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
  /** The frame is held: what moves on by itself (the ticker) stays. */
  held?: boolean;
  /** The run the director keeps on the ticker. */
  pinnedRun?: number | null;
  /** One team's runs, read for the team card's timeline. */
  teamRuns?: TeamRuns;
}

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
}: Props) {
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
      {bar}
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
      scene =
        board && row ? (
          <>
            <TeamCard
              board={board}
              row={row}
              runs={runs}
              pictures={pictures}
              teamRuns={teamRuns}
              lengthSeconds={contestLength(contest)}
              held={held}
            />
            {bar}
          </>
        ) : (
          desk()
        );
      break;
    }
    case 'stats':
      scene = (
        <>
          {board ? <Stats board={board} problem={shot.problem} /> : null}
          {bar}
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
    case 'ceremony':
      // Before a presenter starts it, or where the contest has none, the
      // desk stays up.
      scene = ceremony?.started ? (
        <>
          <Ceremony feed={ceremony} />
          {bar}
        </>
      ) : (
        desk()
      );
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
export function shotName(shot: SceneShot): string {
  const detail =
    shot.problem ??
    (shot.team !== undefined
      ? String(shot.team)
      : shot.page !== undefined
        ? `p${shot.page + 1}`
        : null);
  return (detail ? `${shot.scene}:${detail}` : shot.scene).slice(0, 200);
}
