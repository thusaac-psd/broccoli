import { cn } from '@broccoli/web-sdk/utils';
import { type ReactNode, useLayoutEffect, useRef, useState } from 'react';

import type {
  Aired,
  BoardFeed,
  CeremonyFeed,
  FeedSettings,
  RunFeed,
  ScreenContest,
} from '../feed/types.ts';
import type { FeedToken, Pictures, TeamRuns } from '../feed/use-screen-feed.ts';
import { useFrameScale } from '../monitor.ts';
import type { SceneShot } from '../shot.ts';
import { ShotFrame } from '../ShotFrame.tsx';
import type { SlateSource } from '../slate/SlateScene.tsx';

interface Props {
  /** How the pane sits in its row. */
  className?: string;
  label: ReactNode;
  /** `program` draws the on-air frame. */
  tone: 'preview' | 'program';
  shot: SceneShot;
  contest: ScreenContest | null;
  board: BoardFeed | null;
  runs: RunFeed | null;
  ceremony: CeremonyFeed | null;
  pictures: Pictures;
  now: number;
  /** The frame is held, as the overlays hold it. */
  held?: boolean;
  /** The run kept on the ticker. */
  pinnedRun?: number | null;
  /** One team's runs, for the team card's timeline. */
  teamRuns?: TeamRuns;
  /** Where team feeds play from. */
  feeds?: FeedSettings | null;
  /** Team screens may go on air (`screensOnAir`). */
  screens?: boolean;
  /** The feed token to show the relay. */
  feedToken?: FeedToken;
  slates?: SlateSource;
  /** Shown over the frame's corner: held, behind. */
  flags?: ReactNode;
  /** When program went on air, for how long its danmaku shows. */
  chatSince?: number | null;
  /** The last high story on air: what a replay of it says it shows. */
  aired?: Aired | null;
  /** The teams marked as at work on their screens, as on air. */
  working?: ReadonlySet<number>;
}

/**
 * One 16:9 monitor of the console: the broadcast frame, scaled to the
 * pane's width, over a checkerboard where the overlay is see-through.
 */
export function Pane({
  className,
  label,
  tone,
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
  flags,
  chatSince,
  aired = null,
  working,
}: Props) {
  const box = useRef<HTMLDivElement>(null);
  const scale = useFrameScale(box);
  // Team feeds play only while the monitor is on screen, so a console
  // scrolled away asks the relay for nothing.
  const [inView, setInView] = useState(true);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const observer = new IntersectionObserver(([entry]) =>
      setInView(entry?.isIntersecting ?? true),
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  return (
    <section
      className={cn('flex min-w-0 flex-col gap-1.5', className)}
      aria-label={typeof label === 'string' ? label : undefined}
      data-pane={tone}
    >
      <div className="flex h-5 items-center gap-2 text-sm">
        <span className="flex items-center gap-1.5 font-semibold">
          <span
            className={
              'size-2 rounded-full ' +
              (tone === 'program' ? 'bg-red-600' : 'bg-emerald-600')
            }
            aria-hidden
          />
          {label}
        </span>
        <div className="flex items-center gap-1.5">{flags}</div>
      </div>
      <div
        ref={box}
        className={
          tone === 'program'
            ? 'bc-monitor ring-2 ring-red-600'
            : 'bc-monitor ring-2 ring-emerald-600'
        }
      >
        {contest && scale > 0 ? (
          <div
            className="bc-monitor-frame"
            style={{ transform: `scale(${scale})` }}
          >
            <ShotFrame
              shot={shot}
              contest={contest}
              board={board}
              runs={runs}
              ceremony={ceremony}
              pictures={pictures}
              now={now}
              held={held}
              pinnedRun={pinnedRun}
              teamRuns={teamRuns}
              feeds={inView ? feeds : null}
              screens={screens}
              feedToken={feedToken}
              slates={slates}
              chatSince={tone === 'program' ? (chatSince ?? null) : undefined}
              aired={aired}
              working={working}
            />
          </div>
        ) : null}
      </div>
    </section>
  );
}
