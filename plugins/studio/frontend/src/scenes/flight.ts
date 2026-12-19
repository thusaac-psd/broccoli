// How the board's rows move when places change, kept apart from React so it
// unit-tests: a row never jumps, it flies to its new place, and the rows it
// passes step aside as it reaches them.

/** The shortest move, one place. */
export const FLIGHT_MIN_MS = 600;
/** The longest move, however far: a climb from the foot of a 200-team board
    still lands in two seconds. */
export const FLIGHT_MAX_MS = 2000;
/** A row stepping one place aside as a flying row passes it. */
export const STEP_MS = 300;

/** Slow out, slow in: a row lifts off, travels, and settles. */
export const FLIGHT_EASE: [number, number, number, number] = [0.65, 0, 0.35, 1];

export const FLIGHT_EASING = 'cubic-bezier(0.65, 0, 0.35, 1)';

/** How long a move of `places` takes: longer the further, never longer than
    [`FLIGHT_MAX_MS`]. */
export function flightMs(places: number): number {
  const far = Math.abs(places);
  if (far === 0) return 0;
  return Math.min(FLIGHT_MAX_MS, FLIGHT_MIN_MS + 400 * Math.sqrt(far - 1));
}

/** The cubic Bézier through (0,0), (x1,y1), (x2,y2), (1,1) at `t`. */
function bezier(t: number, a: number, b: number): number {
  const u = 1 - t;
  return 3 * u * u * t * a + 3 * u * t * t * b + t * t * t;
}

/**
 * The share of a move's time at which the eased row has covered `share` of
 * its way: when a flying row reaches a row it passes.
 */
export function timeAt(
  share: number,
  [x1, y1, x2, y2]: [number, number, number, number] = FLIGHT_EASE,
): number {
  const s = Math.max(0, Math.min(1, share));
  // y(t) rises with t, so halve the parameter until y meets the share.
  let lo = 0;
  let hi = 1;
  for (let i = 0; i < 30; i++) {
    const mid = (lo + hi) / 2;
    if (bezier(mid, y1, y2) < s) lo = mid;
    else hi = mid;
  }
  return bezier((lo + hi) / 2, x1, x2);
}

/** The share of its way an eased move has covered at `time`, a share of
    its duration: the inverse of [`timeAt`]. */
export function wayAt(
  time: number,
  [x1, y1, x2, y2]: [number, number, number, number] = FLIGHT_EASE,
): number {
  const x = Math.max(0, Math.min(1, time));
  let lo = 0;
  let hi = 1;
  for (let i = 0; i < 30; i++) {
    const mid = (lo + hi) / 2;
    if (bezier(mid, x1, x2) < x) lo = mid;
    else hi = mid;
  }
  return bezier((lo + hi) / 2, y1, y2);
}

/** One row's move: from one place to another, after a delay. */
export interface Move {
  id: number;
  from: number;
  to: number;
  /** Where the move starts and ends on screen, in places: a row coming from
      or going to a place out of view starts or ends just past the edge, so
      none of its time is spent unseen. */
  shownFrom: number;
  shownTo: number;
  delayMs: number;
  ms: number;
  /** The row that flies: lifted over the others while it moves. */
  flies: boolean;
}

/**
 * The moves from the places rows had (`before`, by id) to the order they
 * have now, seen through the places `view` shows (first and past-the-last;
 * the whole board when the view travels with the move). The row that moves
 * furthest flies; a row it passes that steps one place the other way waits
 * until the flier reaches it. Every other row moves at once, over its own
 * distance.
 */
export function plan(
  before: Map<number, number>,
  order: number[],
  view: [number, number] = [-Infinity, Infinity],
): Move[] {
  const shown = (place: number) =>
    Math.max(view[0] - 1, Math.min(view[1], place));
  const moves: Move[] = [];
  order.forEach((id, to) => {
    const from = before.get(id);
    if (from === undefined || from === to) return;
    const shownFrom = shown(from);
    const shownTo = shown(to);
    moves.push({
      id,
      from,
      to,
      shownFrom,
      shownTo,
      delayMs: 0,
      ms: flightMs(shownTo - shownFrom || 1),
      flies: false,
    });
  });
  if (moves.length === 0) return moves;
  const flier = moves.reduce((far, move) =>
    Math.abs(move.to - move.from) > Math.abs(far.to - far.from) ? move : far,
  );
  flier.flies = Math.abs(flier.to - flier.from) > 1;
  if (!flier.flies) return moves;
  const up = flier.to < flier.from;
  const lo = Math.min(flier.from, flier.to);
  const hi = Math.max(flier.from, flier.to);
  for (const move of moves) {
    if (move === flier) continue;
    const step = move.to - move.from;
    if (step !== (up ? 1 : -1) || move.from < lo || move.from > hi) continue;
    // Reached as the flier's middle crosses this row's middle.
    const way = flier.shownTo - flier.shownFrom;
    const share = way === 0 ? 0 : (move.shownFrom - flier.shownFrom) / way;
    move.ms = STEP_MS;
    move.delayMs = Math.max(0, flier.ms * timeAt(share) - STEP_MS / 2);
  }
  // A row whose whole move is out of view has nothing to show.
  return moves.filter((move) => move.flies || move.shownFrom !== move.shownTo);
}
