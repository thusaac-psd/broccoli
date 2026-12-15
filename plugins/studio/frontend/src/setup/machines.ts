import type { CaptureMachine } from '../feed/types.ts';

/** A machine silent this long has stopped: it beats every 10 seconds. */
export const SILENT_AFTER_SECS = 30;

/**
 * How a capture machine stands, most urgent first:
 * - `silent`: no beat for {@link SILENT_AFTER_SECS}, or none yet;
 * - `unassigned`: it captures nothing until it has a team;
 * - `stopped`: staff stopped it alone; `paused`: capture is off everywhere;
 * - `failing`: it should capture and neither feed runs;
 * - `screenOnly` / `camOnly`: one of its two feeds runs;
 * - `capturing`: both run.
 */
export type MachineState =
  | 'silent'
  | 'unassigned'
  | 'stopped'
  | 'paused'
  | 'failing'
  | 'screenOnly'
  | 'camOnly'
  | 'capturing';

export function machineState(
  machine: CaptureMachine,
  paused: boolean,
): MachineState {
  const seen = machine.seen_secs_ago;
  if (seen === null || seen >= SILENT_AFTER_SECS || !machine.report)
    return 'silent';
  if (machine.user_id === null) return 'unassigned';
  if (machine.stopped) return 'stopped';
  if (paused) return 'paused';
  const { cam_running: cam, screen_running: screen } = machine.report;
  if (cam && screen) return 'capturing';
  if (screen) return 'screenOnly';
  if (cam) return 'camOnly';
  return 'failing';
}

/** States that need someone at the machine or on this page. */
export function needsAttention(state: MachineState): boolean {
  return (
    state === 'silent' ||
    state === 'unassigned' ||
    state === 'failing' ||
    state === 'screenOnly' ||
    state === 'camOnly'
  );
}

/** Hours and minutes left on a code, rounded up so it never reads 0 m early. */
export function expiresIn(secs: number): { hours: number; minutes: number } {
  const minutes = Math.max(0, Math.ceil(secs / 60));
  return { hours: Math.floor(minutes / 60), minutes: minutes % 60 };
}
