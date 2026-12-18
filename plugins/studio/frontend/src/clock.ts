import type { ScreenContest } from './feed/types.ts';

/** Where the contest's clock stands for a screen. */
export interface ClockView {
  state: 'before' | 'running' | 'paused' | 'ended';
  /** Before: until the start. Otherwise: contest time left. */
  leftMs: number;
  /** Contest time run so far. */
  elapsedMs: number;
  /** Contest time until the board holds results back, while that is ahead. */
  toHoldMs: number | null;
}

/**
 * The clock at `nowMs` (the server's clock): the time left counts down the
 * contest's own time, so a pause stops it and moves the end.
 */
export function contestClock(
  contest: ScreenContest,
  nowMs: number,
  holdsFromSeconds?: number,
): ClockView {
  const start = Date.parse(contest.start_time);
  const length = Date.parse(contest.end_time) - start;
  const endsAt = Date.parse(contest.timeline.ends_at);
  const pausedSince = contest.timeline.paused_since
    ? Date.parse(contest.timeline.paused_since)
    : null;
  if (nowMs < start) {
    return {
      state: 'before',
      leftMs: start - nowMs,
      elapsedMs: 0,
      toHoldMs: null,
    };
  }
  const left = Math.max(0, endsAt - (pausedSince ?? nowMs));
  const elapsed = Math.max(0, length - left);
  const toHold =
    holdsFromSeconds === undefined ? null : holdsFromSeconds * 1000 - elapsed;
  return {
    state: pausedSince !== null ? 'paused' : left <= 0 ? 'ended' : 'running',
    leftMs: left,
    elapsedMs: elapsed,
    toHoldMs: toHold !== null && toHold > 0 ? toHold : null,
  };
}

/** The contest's own length in whole seconds: its time, pauses taken out. */
export function contestLength(contest: ScreenContest): number {
  return Math.max(
    0,
    Math.round(
      (Date.parse(contest.end_time) - Date.parse(contest.start_time)) / 1000,
    ),
  );
}

/** `h:mm:ss`, or `mm:ss` under an hour; whole seconds, rounded up. */
export function formatClock(ms: number): string {
  const total = Math.max(0, Math.ceil(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const two = (n: number) => String(n).padStart(2, '0');
  return h > 0 ? `${h}:${two(m)}:${two(s)}` : `${two(m)}:${two(s)}`;
}

/**
 * How far into the contest `atMs` was, read at `nowMs`: the contest time
 * now less the time since, where a pause since `atMs` stopped no clock
 * that time passed on. For a moment a few minutes back, as a replay's
 * verdict is.
 */
export function elapsedAtMs(
  contest: ScreenContest,
  nowMs: number,
  atMs: number,
): number {
  const view = contestClock(contest, nowMs);
  const pausedSince = contest.timeline.paused_since
    ? Date.parse(contest.timeline.paused_since)
    : null;
  const stoppedAt = Math.min(nowMs, pausedSince ?? nowMs);
  return Math.max(0, view.elapsedMs - Math.max(0, stoppedAt - atMs));
}

/** `seconds` into the contest as `h:mm`. */
export function contestTime(seconds: number): string {
  const minutes = Math.max(0, Math.floor(seconds / 60));
  return `${Math.floor(minutes / 60)}:${String(minutes % 60).padStart(2, '0')}`;
}

/**
 * A length in whole hours and minutes, rounded to the nearest minute: what a
 * stats figure says instead of a clock face.
 */
export function lengthParts(seconds: number): {
  hours: number;
  minutes: number;
} {
  const total = Math.max(0, Math.round(seconds / 60));
  return { hours: Math.floor(total / 60), minutes: total % 60 };
}
