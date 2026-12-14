// Whether a team's screen may go on air. A screen shows the team's own
// verdicts as they come, so it is a frozen result once the board holds
// results back. The board's word alone is not enough: a board read before
// the freeze still says "not held" after it, so the contest clock decides
// too, and anything short of a current board read after the freeze began
// plays webcams only.

/** How the page's last board read stands, at the moment of drawing. */
export interface BoardRead {
  /** Milliseconds since the board was last read. */
  agoMs: number;
  /** The read is current: no change heard since that it has not answered. */
  current: boolean;
}

/**
 * True only while a current board read says results are not held, and
 * that read came after the freeze began or the freeze is still ahead.
 * `elapsedMs` is contest time now; `holdsFromSeconds` is when the board
 * starts holding results back, where it ever does.
 */
export function screensAllowed(
  heldBack: boolean | null,
  read: BoardRead | null,
  elapsedMs: number,
  holdsFromSeconds: number | null | undefined,
): boolean {
  if (heldBack !== false || !read?.current) return false;
  if (holdsFromSeconds === null || holdsFromSeconds === undefined) return true;
  const holdsFromMs = holdsFromSeconds * 1000;
  // Contest time at the read, no later than it was: a pause since only
  // makes it earlier, which plays webcams.
  const readAtMs = elapsedMs - read.agoMs;
  return elapsedMs < holdsFromMs || readAtMs >= holdsFromMs;
}
