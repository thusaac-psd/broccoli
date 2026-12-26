// What a clock block's units and ring styles draw, from the clock alone.

import type { ClockView } from '../clock.ts';
import type { ClockMode, Until } from './model.ts';

/** A time apart in its units, each as the block shows it. */
export interface Part {
  unit: 'hours' | 'minutes' | 'seconds';
  value: string;
}

const two = (n: number) => String(n).padStart(2, '0');

/**
 * `ms` in hours, minutes and seconds, rounded up to the second as the
 * digits are; the hours only while there is one to show.
 */
export function countParts(ms: number): Part[] {
  const total = Math.max(0, Math.ceil(ms / 1000));
  const h = Math.floor(total / 3600);
  const parts: Part[] = [
    { unit: 'minutes', value: two(Math.floor((total % 3600) / 60)) },
    { unit: 'seconds', value: two(total % 60) },
  ];
  return h > 0 ? [{ unit: 'hours', value: String(h) }, ...parts] : parts;
}

/** A time of day in hours and minutes. */
export const dayParts = (hours: number, minutes: number): Part[] => [
  { unit: 'hours', value: two(hours) },
  { unit: 'minutes', value: two(minutes) },
];

/**
 * How much of a ring is drawn: before the start, counting down to it, the
 * share of the last `spanMinutes`; counting the contest down, the share of
 * its length left; counting its time run, the share run, so the ring fills.
 * Null for the time of day, which has no end to run to.
 */
export function ringShare(
  mode: ClockMode,
  clock: ClockView,
  lengthSeconds: number,
  spanMinutes: number,
): number | null {
  const clamp = (n: number) => Math.min(1, Math.max(0, n));
  switch (mode) {
    case 'to_start':
      return clock.state === 'before'
        ? clamp(clock.leftMs / (spanMinutes * 60_000))
        : 0;
    case 'contest':
      return lengthSeconds > 0
        ? clamp(clock.elapsedMs / (lengthSeconds * 1000))
        : 0;
    case 'to_end':
      if (clock.state === 'before') return 1;
      return lengthSeconds > 0
        ? clamp(clock.leftMs / (lengthSeconds * 1000))
        : 0;
    case 'local':
      return null;
    default:
      return mode satisfies never;
  }
}

/** Whether the moment a clock in `mode` counts to has passed: the start
    for a countdown to it, the end for one to the end or through the
    contest. The time of day runs to nothing. */
export function countPassed(mode: ClockMode, clock: ClockView): boolean {
  switch (mode) {
    case 'to_start':
      return clock.state !== 'before';
    case 'to_end':
    case 'contest':
      return clock.state === 'ended';
    case 'local':
      return false;
    default:
      return mode satisfies never;
  }
}

/** Whether a text block that leaves at `until` is gone at `clock`. */
export function gone(until: Until | undefined, clock: ClockView): boolean {
  switch (until) {
    case undefined:
      return false;
    case 'start':
      return clock.state !== 'before';
    case 'end':
      return clock.state === 'ended';
    default:
      return until satisfies never;
  }
}
