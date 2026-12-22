import { useRef } from 'react';

import type { BoardFeed, CeremonyFeed, RunFeed } from './feed/types.ts';

/** The contest data a frame draws from. */
export interface FrameData {
  board: BoardFeed | null;
  runs: RunFeed | null;
  ceremony: CeremonyFeed | null;
}

/**
 * What a frame of the program draws from: `live`, or while the show is
 * `held` the data it had when the hold began; the clock still runs. A
 * screen that opens while the show is held has no such data, so it keeps
 * the first it reads.
 */
export function useHeldData(held: boolean, live: FrameData): FrameData {
  const kept = useRef<FrameData>({ board: null, runs: null, ceremony: null });
  const hold = <T>(before: T | null, now: T | null) =>
    held ? (before ?? now) : now;
  kept.current = {
    board: hold(kept.current.board, live.board),
    runs: hold(kept.current.runs, live.runs),
    ceremony: hold(kept.current.ceremony, live.ceremony),
  };
  return kept.current;
}
