// How a board's rows move when places change, kept apart from React so it
// unit-tests: a row never jumps, it flies to its new place, and the rows it
// passes step aside as it reaches them. Every board that moves rows (the
// broadcast overlay's, a results presentation's) plans its moves here, so
// they keep one pace and one rule whatever a row's height.

/** The frames a second a screen is drawn at, in the browser and in OBS's
    browser source alike. Every motion's speed is planned for it: at half the
    rate, a move covers twice as much in a frame. */
export const FRAME_RATE = 60;

/** The shortest move, one place. */
export const FLIGHT_MIN_MS = 600;
/** The longest a move takes by its distance alone; a move further than
    that lands in it allows only takes as long as [`MAX_FRAME_ROWS`] needs. */
export const FLIGHT_MAX_MS = 2000;
/** The most a move carries a row, or the board, in one frame at
    [`FRAME_RATE`], at its fastest: half a row. Further, and the rows, alike
    in their lines and columns, look to stand still or run backwards while
    only their text flickers: at a whole row a frame every row lands where
    its neighbour was. It holds only when the output runs at [`FRAME_RATE`];
    OBS at 30 fps shows every other frame, a whole row apart. */
export const MAX_FRAME_ROWS = 0.5;
/** A row stepping one place aside as a flying row passes it. */
export const STEP_MS = 300;

/** Slow out, slow in: a row lifts off, travels, and settles, at its
    fastest under one and a half times its mean speed, so a long climb
    stays within [`MAX_FRAME_ROWS`] without taking long. */
export const FLIGHT_EASE: [number, number, number, number] = [0.3, 0, 0.7, 1];

export const FLIGHT_EASING = 'cubic-bezier(0.3, 0, 0.7, 1)';

/** How long a move of `places` takes: longer the further, never longer than
    [`FLIGHT_MAX_MS`] unless its fastest frame would go past
    [`MAX_FRAME_ROWS`]. At `speed` above 1 (a presenter hurrying the show),
    a move takes that much less time, but never so little that a frame
    carries it past [`MAX_FRAME_ROWS`]. */
export function flightMs(places: number, speed = 1): number {
  const far = Math.abs(places);
  if (far === 0) return 0;
  const byWay =
    Math.min(FLIGHT_MAX_MS, FLIGHT_MIN_MS + 400 * Math.sqrt(far - 1)) / speed;
  const bySpeed = ((far * PEAK_SPEED) / MAX_FRAME_ROWS) * (1000 / FRAME_RATE);
  return Math.max(byWay, bySpeed);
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

/** How fast [`FLIGHT_EASE`] moves at its fastest, against its mean speed. */
const PEAK_SPEED = (() => {
  const steps = 2000;
  let peak = 0;
  for (let i = 0; i < steps; i += 1) {
    peak = Math.max(peak, (wayAt((i + 1) / steps) - wayAt(i / steps)) * steps);
  }
  return peak;
})();

/** One row's move: from one place to another, after a delay. */
export interface Move {
  id: number;
  from: number;
  to: number;
  /** Where the move starts and ends on screen, in places: a row coming from
      or going to a place out of view starts or ends two places past the
      edge, out of reach of its glow, so little of its time is spent unseen. */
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
 * distance, at `speed` (see [`flightMs`]); a step aside keeps its time.
 */
export function plan(
  before: Map<number, number>,
  order: number[],
  view: [number, number] = [-Infinity, Infinity],
  speed = 1,
): Move[] {
  // Two places past each edge: a row's glow while it flies reaches under
  // a place past its box, so from there none of it shows in the window.
  const shown = (place: number) =>
    Math.max(view[0] - 2, Math.min(view[1] + 1, place));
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
      ms: flightMs(shownTo - shownFrom || 1, speed),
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
  return moves.filter(
    (move) =>
      move.flies ||
      (move.shownFrom !== move.shownTo &&
        Math.min(move.shownFrom, move.shownTo) < view[1] &&
        Math.max(move.shownFrom, move.shownTo) > view[0] - 1),
  );
}
