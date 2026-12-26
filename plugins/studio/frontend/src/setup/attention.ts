import type { Venue } from '../contract.gen.ts';
import { LIMITS } from '../contract.gen.ts';
import type { Capture } from '../feed/types.ts';
import { SILENT_MS } from '../venue/usage.ts';
import { machineState, offPlan } from './machines.ts';

/** How long before a contest's start its broadcast is watched, as Operations
    watches its sources. */
const WATCH_BEFORE_START_MS = 30 * 60_000;

/** Whether the broadcast of a contest starting at `startMs` is watched now:
    from half an hour before it until it ends, so gear put away for the night
    asks nobody for anything. */
export function watched(
  contest: { phase: string; start_time: string },
  nowMs: number,
): boolean {
  return (
    contest.phase === 'running' ||
    (contest.phase === 'upcoming' &&
      nowMs >= Date.parse(contest.start_time) - WATCH_BEFORE_START_MS)
  );
}

/** How the relay needs someone: it never reported, or it stopped. */
export function relayTrouble(
  heardSecsAgo: number | null,
): 'never' | 'silent' | null {
  if (heardSecsAgo === null) return 'never';
  return heardSecsAgo >= LIMITS.RELAY_QUIET_SECS ? 'silent' : null;
}

/** The hostnames of machines gone silent that should capture, of those held
    until staff confirm them, and of those whose team the seat plan puts
    elsewhere: their feed carries another team's name. */
export function machineTrouble(view: Capture): {
  silent: string[];
  held: string[];
  moved: string[];
} {
  const silent: string[] = [];
  const held: string[] = [];
  const moved: string[] = [];
  if (view.paused) return { silent, held, moved };
  for (const machine of view.agents) {
    if (machine.stopped) continue;
    const state = machineState(machine, view);
    if (state === 'silent') silent.push(machine.hostname);
    if (state === 'unconfirmed') held.push(machine.hostname);
    if (offPlan(machine)) moved.push(machine.hostname);
  }
  return { silent, held, moved };
}

/** The names of the paired screens unheard at `readAtMs`, when `venue` was
    read. */
export function silentScreens(venue: Venue, readAtMs: number): string[] {
  return venue.screens.flatMap((screen) =>
    screen.name && readAtMs - screen.seen_at_ms > SILENT_MS
      ? [screen.name]
      : [],
  );
}
