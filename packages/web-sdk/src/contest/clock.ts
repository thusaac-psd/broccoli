import type { ContestPhase } from './types.ts';

/** What a contest's countdown reads of it (`ContestResponse`). */
export interface ContestClockInputs {
  phase: ContestPhase;
  start_time: string;
  end_time: string;
  timeline: {
    ends_at: string;
    paused_since?: string | null;
    closes_at?: string;
  };
}

/**
 * A contestant's own window, when they are timed apart from the contest
 * (`ContestUserContextResponse.window`): a late start, extra time, or a
 * pause of their own. Their start, their end with their extra time and every
 * finished pause after their start, and since when an organizer has paused
 * them alone while they are.
 */
export interface ContestWindowInputs {
  starts_at: string;
  ends_at: string;
  paused_since?: string | null;
  /** Their extra time, in milliseconds (`extra_seconds` of the same response). */
  extra_ms?: number;
}

/**
 * When the contestant's clock stopped, in epoch milliseconds, while it is
 * stopped: the earlier of the contest's pause and their own, never before
 * their start. `null` while it runs.
 */
function stoppedAt(
  contest: ContestClockInputs,
  window: ContestWindowInputs,
): number | null {
  const starts = [contest.timeline.paused_since, window.paused_since]
    .filter((at): at is string => !!at)
    .map((at) => Date.parse(at));
  if (starts.length === 0) return null;
  return Math.max(Math.min(...starts), Date.parse(window.starts_at));
}

/**
 * Where a contest's countdown stands at `nowMs`, the server's clock:
 * counting down to the start, to the end, stopped by a pause, or over. The
 * server's phase decides which; its timeline, with every pause taken into
 * account, decides how long is left. `progress` is the share of the
 * contest's length that has run, from 0 to 1.
 */
export type ContestCountdown =
  | { kind: 'upcoming'; remainingMs: number }
  | { kind: 'running'; remainingMs: number; progress: number }
  | { kind: 'paused'; remainingMs: number; progress: number }
  | { kind: 'ended' };

export function contestCountdown(
  contest: ContestClockInputs,
  nowMs: number,
  window?: ContestWindowInputs | null,
): ContestCountdown {
  if (window) return ownCountdown(contest, nowMs, window);
  const startMs = Date.parse(contest.start_time);
  switch (contest.phase) {
    case 'unactivated':
    case 'upcoming':
      return { kind: 'upcoming', remainingMs: Math.max(0, startMs - nowMs) };
    case 'ended':
    case 'deactivated':
      return { kind: 'ended' };
    case 'running': {
      const durationMs = Date.parse(contest.end_time) - startMs;
      const endsAtMs = Date.parse(contest.timeline.ends_at);
      const pausedSince = contest.timeline.paused_since;
      // A pause stops the clock at the time left when it began.
      const remainingMs = Math.max(
        0,
        endsAtMs - (pausedSince ? Date.parse(pausedSince) : nowMs),
      );
      // Past the end while the phase still runs for a later starter: over
      // for everyone who started on time.
      if (remainingMs === 0 && !pausedSince) return { kind: 'ended' };
      const progress =
        durationMs > 0
          ? Math.min(1, Math.max(0, (durationMs - remainingMs) / durationMs))
          : 1;
      return pausedSince
        ? { kind: 'paused', remainingMs, progress }
        : { kind: 'running', remainingMs, progress };
    }
    default:
      return contest.phase satisfies never;
  }
}

/**
 * The countdown of a contestant timed apart from the contest: to their own
 * start, then to their own end, which the contest's pause and a pause of
 * their own both stop. The contest's phase still bounds it: nothing runs
 * before the contest starts or after it closes.
 */
function ownCountdown(
  contest: ContestClockInputs,
  nowMs: number,
  window: ContestWindowInputs,
): ContestCountdown {
  if (contest.phase !== 'running') return contestCountdown(contest, nowMs);
  const startMs = Date.parse(window.starts_at);
  if (nowMs < startMs)
    return { kind: 'upcoming', remainingMs: startMs - nowMs };
  const durationMs =
    Date.parse(contest.end_time) - Date.parse(contest.start_time);
  // Their own length: the contest's and their extra time.
  const ownDurationMs = durationMs + (window.extra_ms ?? 0);
  const stopped = stoppedAt(contest, window);
  const remainingMs = Math.max(
    0,
    Date.parse(window.ends_at) - (stopped ?? nowMs),
  );
  if (remainingMs === 0 && stopped === null) return { kind: 'ended' };
  const progress =
    ownDurationMs > 0
      ? Math.min(1, Math.max(0, (ownDurationMs - remainingMs) / ownDurationMs))
      : 1;
  return stopped !== null
    ? { kind: 'paused', remainingMs, progress }
    : { kind: 'running', remainingMs, progress };
}

/**
 * When a contestant's Submit closes, in epoch milliseconds: the contest's
 * end with every pause so far, or their own when they are timed apart from
 * it. `null` while the contest or they alone are paused, since the pause
 * moves the end with it; Submit stays open and the server's refusal during
 * the pause says why, so a resume reopens it without waiting for the page
 * to hear of it.
 */
export function submitClosesAt(
  contest: ContestClockInputs,
  window?: ContestWindowInputs | null,
): number | null {
  if (contest.timeline.paused_since || window?.paused_since) return null;
  return Date.parse((window ?? contest.timeline).ends_at);
}
