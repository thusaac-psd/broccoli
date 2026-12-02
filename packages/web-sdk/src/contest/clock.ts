import type { ContestPhase } from './types.ts';

/** What a contest's countdown reads of it (`ContestResponse`). */
export interface ContestClockInputs {
  phase: ContestPhase;
  start_time: string;
  end_time: string;
  timeline: { ends_at: string; paused_since?: string | null };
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
): ContestCountdown {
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
 * When a contestant's Submit closes, in epoch milliseconds: the contest's
 * end with every pause so far. `null` while it is paused, since the pause
 * moves the end with it; Submit stays open and the server's refusal during
 * the pause says why, so a resume reopens it without waiting for the page
 * to hear of it.
 */
export function submitClosesAt(contest: ContestClockInputs): number | null {
  return contest.timeline.paused_since
    ? null
    : Date.parse(contest.timeline.ends_at);
}
