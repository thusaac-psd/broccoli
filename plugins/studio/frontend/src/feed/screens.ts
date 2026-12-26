// Whether a team's screen may go on air. A screen shows the team's own
// verdicts as they come, so it stays off air while the contest keeps any
// result from the public. The server says whether it does, by the contest
// type's own rule, which covers what no board says of itself: a contest that
// hides each problem's score until the end holds nothing "back" on its
// board. Between two answers of the server, the board and the contest clock
// close the edge of a freeze: a board read before it still says "not held"
// after it. Anything short of current answers plays webcams only.

import type { FeedSettings } from './types.ts';

/** How the page's last reads stand, at the moment of drawing. */
export interface BoardRead {
  /** Milliseconds since the board was last read. */
  agoMs: number;
  /** The board and the server's `results` are current: no change heard since
      that they have not answered. */
  current: boolean;
}

/**
 * True only while the server says the contest's `results` are public, a
 * current board read says results are not held, and that read came after the
 * freeze began or the freeze is still ahead.
 * `elapsedMs` is contest time now; `holdsFromSeconds` is when the board
 * starts holding results back, where it ever does.
 */
export function screensAllowed(
  results: FeedSettings['results'] | null,
  heldBack: boolean | null,
  read: BoardRead | null,
  elapsedMs: number,
  holdsFromSeconds: number | null | undefined,
): boolean {
  if (results !== 'open' || heldBack !== false || !read?.current) return false;
  if (holdsFromSeconds === null || holdsFromSeconds === undefined) return true;
  const holdsFromMs = holdsFromSeconds * 1000;
  // Contest time at the read, no later than it was: a pause since only
  // makes it earlier, which plays webcams.
  const readAtMs = elapsedMs - read.agoMs;
  return elapsedMs < holdsFromMs || readAtMs >= holdsFromMs;
}
