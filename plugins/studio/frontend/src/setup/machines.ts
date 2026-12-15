import type { CaptureMachine } from '../feed/types.ts';

/** A machine silent this long has stopped: it beats every 10 seconds. */
export const SILENT_AFTER_SECS = 30;

/**
 * How a capture machine stands, most urgent first:
 * - `silent`: no beat for {@link SILENT_AFTER_SECS}, or none yet;
 * - `unassigned`: it captures nothing until it has a team;
 * - `stopped`: staff stopped it alone; `paused`: capture is off everywhere;
 * - `unconfirmed`: it enrolled again and the contest has started, so it
 *   sends nothing until staff confirm it is theirs;
 * - `failing`: it should capture and neither feed runs;
 * - `screenOnly` / `camOnly`: one of its two feeds runs;
 * - `capturing`: both run.
 */
/** The contest-wide facts a machine's state depends on. */
export interface Switches {
  /** Capture is paused for every machine. */
  paused: boolean;
  /** Machines also send the small copies the console's feed wall plays. */
  thumbs: boolean;
  /** The contest has started, so a re-enrolled machine is held. */
  started: boolean;
}

export type MachineState =
  | 'silent'
  | 'unassigned'
  | 'stopped'
  | 'unconfirmed'
  | 'paused'
  | 'failing'
  | 'screenOnly'
  | 'camOnly'
  | 'capturing';

export function machineState(
  machine: CaptureMachine,
  { paused, started }: Switches,
): MachineState {
  const seen = machine.seen_secs_ago;
  if (seen === null || seen >= SILENT_AFTER_SECS || !machine.report)
    return 'silent';
  if (machine.user_id === null) return 'unassigned';
  if (machine.stopped) return 'stopped';
  if (machine.reenrolled && started) return 'unconfirmed';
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
    state === 'unconfirmed' ||
    state === 'failing' ||
    state === 'screenOnly' ||
    state === 'camOnly'
  );
}

/** How urgent each state is, most urgent first. */
const RANK: Record<MachineState, number> = {
  silent: 0,
  failing: 1,
  screenOnly: 2,
  camOnly: 2,
  unassigned: 3,
  unconfirmed: 4,
  stopped: 5,
  paused: 6,
  capturing: 7,
};

/** Whether a machine needs someone: its state, or a re-enrolment to confirm. */
export function machineNeedsAttention(
  machine: CaptureMachine,
  state: MachineState,
): boolean {
  return needsAttention(state) || machine.reenrolled;
}

/**
 * The machines with their states, trouble first: by how urgent the state
 * is, a re-enrolment to confirm counting with the unassigned, then by
 * hostname.
 */
export function troubleFirst(
  machines: CaptureMachine[],
  switches: Switches,
): { machine: CaptureMachine; state: MachineState }[] {
  const rank = (machine: CaptureMachine, state: MachineState) =>
    machine.reenrolled ? Math.min(RANK[state], 4) : RANK[state];
  return machines
    .map((machine) => ({ machine, state: machineState(machine, switches) }))
    .sort(
      (a, b) =>
        rank(a.machine, a.state) - rank(b.machine, b.state) ||
        a.machine.hostname.localeCompare(b.machine.hostname),
    );
}

/** Hours and minutes left on a code, rounded up so it never reads 0 m early. */
export function expiresIn(secs: number): { hours: number; minutes: number } {
  const minutes = Math.max(0, Math.ceil(secs / 60));
  return { hours: Math.floor(minutes / 60), minutes: minutes % 60 };
}
