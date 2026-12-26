import { LIMITS } from '../contract.gen.ts';
import type { Recording, RecordingMode } from '../feed/types.ts';

/** Bytes as a person reads a disk's size: `1.3 TB`, `640 GB`, `12 MB`. */
export function formatBytes(bytes: number): string {
  const units = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];
  let value = Math.max(0, bytes);
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  return `${value.toFixed(digits)} ${units[unit]}`;
}

/** What the relay does with recordings now, as the page says it. */
export type RecordingState =
  | 'off'
  | 'deleting'
  | 'no_space'
  | 'recording'
  | 'before_window'
  | 'after_window';

export function recordingState(view: Recording): RecordingState {
  if (view.delete_pending) return 'deleting';
  if (view.mode === 'off') return 'off';
  if (view.stopped_for_space) return 'no_space';
  if (view.recording_webcams || view.recording_screens) return 'recording';
  return view.now_ms < view.window_start_ms ? 'before_window' : 'after_window';
}

/** How long replays keep webcams, in minutes. */
export const { REPLAY_KEEP_MINUTES } = LIMITS;

/** How long the relay keeps a recorded file under `mode`, in minutes. */
export function keepMinutes(
  view: Recording,
  mode: RecordingMode,
  days: number,
): number {
  // Turning recording off keeps the rule the footage was made under.
  if (mode === 'off') return view.keep_minutes;
  return mode === 'replays' ? REPLAY_KEEP_MINUTES : days * 24 * 60;
}

/**
 * Whether saving `mode` and `days` deletes footage the relay keeps now: it
 * keeps files for less time, and holds some, or has not said.
 */
export function deletesFootage(
  view: Recording,
  mode: RecordingMode,
  days: number,
): boolean {
  return (
    keepMinutes(view, mode, days) < view.keep_minutes &&
    (view.disk === null ? view.due_ms !== null : view.disk.recorded_bytes > 0)
  );
}

/** What `mode` takes over the window; replays, at any one time. */
export function estimateOf(view: Recording, mode: RecordingMode): number {
  return mode === 'off' ? 0 : view.estimates[mode];
}

/** The share of the relay's free disk past which an estimate is too much. */
export const TIGHT_SHARE = 0.8;

/**
 * Whether `mode`'s estimate does not fit the relay's free disk with room
 * to spare. Unknown, with no disk reported yet, is not tight.
 */
export function tight(view: Recording, mode: RecordingMode): boolean {
  if (!view.disk) return false;
  return estimateOf(view, mode) > view.disk.free_bytes * TIGHT_SHARE;
}

/** The share of the relay's disk free, in percent. */
export function freePercent(view: Recording): number | null {
  if (!view.disk || view.disk.total_bytes === 0) return null;
  return (view.disk.free_bytes * 100) / view.disk.total_bytes;
}

/** Below this share free, the page warns: the relay stops at 2%. */
export const LOW_FREE_PERCENT = 5;
