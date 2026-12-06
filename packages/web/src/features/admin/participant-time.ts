/** What an organizer can do to contestants' own time (`TimeChange`). */
export type TimeAction =
  | 'add_extra_time'
  | 'set_extra_time'
  | 'set_late_start'
  | 'pause'
  | 'resume';

export const TIME_ACTIONS: readonly TimeAction[] = [
  'add_extra_time',
  'set_extra_time',
  'set_late_start',
  'pause',
  'resume',
];

/** The minutes an organizer adds most often, offered as one-click amounts. */
export const QUICK_MINUTES = [5, 10, 15, 30] as const;

/** The most a late start or extra time may be, in minutes: a day. */
export const MAX_MINUTES = 1440;

/** Whether `action` takes an amount of minutes. */
export function takesMinutes(action: TimeAction): boolean {
  return action !== 'pause' && action !== 'resume';
}

/**
 * The request body for `action` with `minutes`, or `null` when the amount
 * is not one the server takes: a whole number, from 0 to a day (an amount to
 * add may be negative, to take time back, but never zero).
 */
export function timeChange(
  action: TimeAction,
  minutes: string,
):
  | { action: 'pause' | 'resume' }
  | {
      action: 'add_extra_time' | 'set_extra_time' | 'set_late_start';
      seconds: number;
    }
  | null {
  if (!takesMinutes(action))
    return { action } as { action: 'pause' | 'resume' };
  if (minutes.trim() === '') return null;
  const value = Number(minutes);
  if (!Number.isInteger(value)) return null;
  if (action === 'add_extra_time') {
    if (value === 0 || Math.abs(value) > MAX_MINUTES) return null;
  } else if (value < 0 || value > MAX_MINUTES) {
    return null;
  }
  return {
    action: action as 'add_extra_time' | 'set_extra_time' | 'set_late_start',
    seconds: value * 60,
  };
}

/**
 * Whether `change` gives time back to a contestant whose time has already
 * run out at `nowMs`: their end has passed, and the change moves it past
 * now. A paused contestant's time has not run out.
 */
export function reopensEndedTime(
  time: {
    extra_seconds: number;
    window: { ends_at: string; paused_since?: string | null };
  },
  change: ReturnType<typeof timeChange>,
  nowMs: number,
): boolean {
  if (!change || time.window.paused_since) return false;
  const endMs = Date.parse(time.window.ends_at);
  if (endMs > nowMs) return false;
  const movedBySeconds =
    change.action === 'add_extra_time'
      ? change.seconds
      : change.action === 'set_extra_time'
        ? change.seconds - time.extra_seconds
        : 0;
  return endMs + movedBySeconds * 1000 > nowMs;
}
