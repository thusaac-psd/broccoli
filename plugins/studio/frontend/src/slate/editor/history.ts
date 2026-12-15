// Undo and redo for the slate editor. A drag shows every step on the
// canvas but lands in history once, when it is let go, so one undo takes
// back one gesture.

/** The most steps undo goes back. */
export const HISTORY_MAX = 100;

export interface History<T> {
  past: T[];
  present: T;
  future: T[];
  /** What the present was when the gesture under way began; null while
      none is. */
  gesture: T | null;
}

export function start<T>(present: T): History<T> {
  return { past: [], present, future: [], gesture: null };
}

/** A finished change: undo goes back to what was before it. A change that
    leaves the present as it was is not a step. */
export function commit<T>(h: History<T>, next: T): History<T> {
  const before = h.gesture ?? h.present;
  if (Object.is(before, next) || same(before, next)) {
    return { ...h, present: next, gesture: null };
  }
  return {
    past: [...h.past, before].slice(-HISTORY_MAX),
    present: next,
    future: [],
    gesture: null,
  };
}

/** A step of a gesture under way: shown, but not a step of its own. */
export function preview<T>(h: History<T>, next: T): History<T> {
  return { ...h, present: next, gesture: h.gesture ?? h.present };
}

/** Puts the gesture under way back, as if it never began (Escape). */
export function cancel<T>(h: History<T>): History<T> {
  return h.gesture === null ? h : { ...h, present: h.gesture, gesture: null };
}

export function undo<T>(h: History<T>): History<T> {
  const settled = cancel(h);
  const previous = settled.past[settled.past.length - 1];
  if (previous === undefined) return settled;
  return {
    past: settled.past.slice(0, -1),
    present: previous,
    future: [settled.present, ...settled.future],
    gesture: null,
  };
}

export function redo<T>(h: History<T>): History<T> {
  const settled = cancel(h);
  const next = settled.future[0];
  if (next === undefined) return settled;
  return {
    past: [...settled.past, settled.present].slice(-HISTORY_MAX),
    present: next,
    future: settled.future.slice(1),
    gesture: null,
  };
}

/** Starts over from `present` (another slate opened, a reload). */
export function reset<T>(present: T): History<T> {
  return start(present);
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}
