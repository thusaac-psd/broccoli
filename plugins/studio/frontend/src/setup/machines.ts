import { LIMITS } from '../contract.gen.ts';
import type {
  Capture,
  CaptureMachine,
  CaptureTeam,
  FeedRate,
} from '../feed/types.ts';
import { collator } from '../slate/floor.ts';
import type { PreflightInput } from './preflight.ts';

/** A machine silent this long has stopped: it beats every 10 seconds. */
export const SILENT_AFTER_SECS = LIMITS.MACHINE_SILENT_SECS;

/**
 * How a capture machine stands, most urgent first:
 * - `over`: the contest is over, so every machine has stopped by itself;
 * - `silent`: no beat for {@link SILENT_AFTER_SECS}, or none yet;
 * - `unassigned`: it captures nothing until it has a team;
 * - `stopped`: staff stopped it alone; `paused`: capture is off everywhere;
 * - `unconfirmed`: it enrolled again and the contest has started, so it
 *   sends nothing until staff confirm it is theirs;
 * - `failing`: it should capture and neither feed runs;
 * - `screenOnly` / `camOnly`: one of its two feeds runs;
 * - `behind`: both run, and one sends under {@link BEHIND_SHARE} of its
 *   frame rate;
 * - `capturing`: both run at their rate.
 */
/** The contest-wide facts a machine's state depends on. */
export interface Switches {
  /** Capture is paused for every machine. */
  paused: boolean;
  /** The contest has started, so a re-enrolled machine is held. */
  started: boolean;
  /** The contest is over and capture does not go on after it. */
  over: boolean;
}

/**
 * A feed sending under this share of its frame rate is behind: its ffmpeg
 * cannot keep up, as when the machine's CPU is busy.
 */
export const BEHIND_SHARE = 0.9;

/** A machine's busy CPU starves its feeds once this share of it is busy. */
export const CPU_BUSY_SHARE = 0.9;

/** The feeds of a report that fall behind their frame rate. */
export function behind(rates: FeedRate[]): FeedRate[] {
  return rates.filter(({ fps, want }) => fps < want * BEHIND_SHARE);
}

/**
 * How busy a machine's CPU was, as its slow feeds' row says it: `busy` when
 * the team's programs fill it, `idle` otherwise, none when not reported.
 */
export function cpuLoad(cpuBusy: number | null): 'busy' | 'idle' | null {
  if (cpuBusy === null) return null;
  return cpuBusy >= CPU_BUSY_SHARE ? 'busy' : 'idle';
}

export type MachineState =
  | 'over'
  | 'silent'
  | 'unassigned'
  | 'stopped'
  | 'unconfirmed'
  | 'paused'
  | 'failing'
  | 'screenOnly'
  | 'camOnly'
  | 'behind'
  | 'capturing';

export function machineState(
  machine: CaptureMachine,
  { paused, started, over }: Switches,
): MachineState {
  if (over) return 'over';
  const seen = machine.seen_secs_ago;
  if (seen === null || seen >= SILENT_AFTER_SECS || !machine.report)
    return 'silent';
  if (machine.user_id === null) return 'unassigned';
  if (machine.stopped) return 'stopped';
  if (machine.reenrolled && started) return 'unconfirmed';
  if (paused) return 'paused';
  const { cam_running: cam, screen_running: screen } = machine.report;
  if (cam && screen)
    return behind(machine.report.rates).length > 0 ? 'behind' : 'capturing';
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
    state === 'camOnly' ||
    state === 'behind'
  );
}

/** How urgent each state is, most urgent first. */
const RANK: Record<MachineState, number> = {
  silent: 0,
  failing: 1,
  screenOnly: 2,
  camOnly: 2,
  behind: 3,
  unassigned: 4,
  unconfirmed: 5,
  stopped: 6,
  paused: 7,
  capturing: 8,
  over: 9,
};

/**
 * Whether a machine's team is not the one the seat plan puts at it, so its
 * feeds may show another team under this one's name.
 */
export function offPlan(machine: CaptureMachine): boolean {
  return machine.plan_team !== null || machine.plan_machine !== null;
}

/**
 * Whether a machine needs someone: its state, a re-enrolment to confirm, or
 * a team the seat plan has elsewhere.
 */
export function machineNeedsAttention(
  machine: CaptureMachine,
  state: MachineState,
): boolean {
  if (state === 'over') return false;
  return needsAttention(state) || machine.reenrolled || offPlan(machine);
}

/** The machines as preflight counts them; none while none enrolled or once
    the contest is over. */
export function machineCounts(
  capture: Capture,
): PreflightInput['machines'] | undefined {
  const { agents, on_demand: onDemand } = capture;
  if (agents.length === 0 || capture.over) return undefined;
  const count = (counts: (machine: CaptureMachine) => boolean) =>
    agents.filter(counts).length;
  const fullRate = onDemand ? agents.filter((a) => a.report?.fallback) : [];
  return {
    attention: count((a) => machineNeedsAttention(a, machineState(a, capture))),
    confirm: count((a) => a.reenrolled),
    offPlan: count(offPlan),
    wayland: count((a) => a.report?.wayland === true),
    noTee: count((a) => a.report?.no_tee === true),
    copyLost: count((a) => (a.report?.copy_lost.length ?? 0) > 0),
    fullRate: fullRate.length,
    fullRateWhy: fullRate[0]?.report?.fallback ?? undefined,
  };
}

/** Teams in the order of the room: by room, seat and username, each as
    people read it, those with no room or seat last. */
export function bySeat(teams: CaptureTeam[]): CaptureTeam[] {
  const last = (a: string | null, b: string | null) =>
    a === null || b === null
      ? Number(a === null) - Number(b === null)
      : collator.compare(a, b);
  return [...teams].sort(
    (a, b) =>
      last(a.room, b.room) ||
      last(a.seat, b.seat) ||
      collator.compare(a.username, b.username),
  );
}

/**
 * The machines with their states, trouble first: by how urgent the state
 * is, a re-enrolment to confirm and a team the seat plan has elsewhere
 * counting with the unassigned, then by hostname.
 */
export function troubleFirst(
  machines: CaptureMachine[],
  switches: Switches,
): { machine: CaptureMachine; state: MachineState }[] {
  const rank = (machine: CaptureMachine, state: MachineState) =>
    machine.reenrolled || offPlan(machine)
      ? Math.min(RANK[state], RANK.unconfirmed)
      : RANK[state];
  return machines
    .map((machine) => ({ machine, state: machineState(machine, switches) }))
    .sort(
      (a, b) =>
        rank(a.machine, a.state) - rank(b.machine, b.state) ||
        collator.compare(a.machine.hostname, b.machine.hostname),
    );
}

/** Hours and minutes left on a code, rounded up so it never reads 0 m early. */
export function expiresIn(secs: number): { hours: number; minutes: number } {
  const minutes = Math.max(0, Math.ceil(secs / 60));
  return { hours: Math.floor(minutes / 60), minutes: minutes % 60 };
}
