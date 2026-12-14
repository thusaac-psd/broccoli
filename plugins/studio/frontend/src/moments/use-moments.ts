import { useEffect, useMemo, useRef, useState } from 'react';

import type { BoardFeed, RunFeed } from '../feed/types.ts';
import {
  type LeaderChange,
  type Moment,
  moments,
  nextLeader,
} from './moments.ts';

/**
 * The moments worth a cut now, from the public board and runs at
 * `elapsedSeconds` of contest time, remembering a leader change the page
 * saw while it is news.
 */
export function useMoments(
  board: BoardFeed | null,
  runs: RunFeed | null,
  elapsedSeconds: number | null,
): Moment[] {
  const seen = useRef<{ board: BoardFeed | null; leader?: number | null }>({
    board: null,
  });
  const [change, setChange] = useState<LeaderChange | null>(null);
  useEffect(() => {
    // Only a new board can change the leader; the clock ticking cannot.
    if (!board || elapsedSeconds === null || seen.current.board === board) {
      return;
    }
    const next = nextLeader(seen.current.leader, change, board, elapsedSeconds);
    seen.current = { board, leader: next.last };
    if (next.change !== change) setChange(next.change);
  }, [board, change, elapsedSeconds]);
  const second = elapsedSeconds === null ? null : Math.floor(elapsedSeconds);
  return useMemo(
    () =>
      second === null
        ? []
        : moments({
            board,
            runs,
            elapsedSeconds: second,
            leaderChange: change,
          }),
    [board, runs, second, change],
  );
}
