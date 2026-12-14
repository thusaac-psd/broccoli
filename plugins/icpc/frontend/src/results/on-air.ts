// The presenter's side of the ceremony on air: each press is sent to the
// server, which hands overlays the board up to it and none past. Only the
// latest press matters, so a press made while one is on its way replaces
// it, and a failed send is retried until it lands.

import {
  appliedAt,
  type Beat,
  type CeremonyStatus,
  type Spot,
  spotOf,
  type WireSpot,
} from './board.ts';

/** The server's name for the spot beat `index` of `beats` shows. */
export function wireSpot(beats: Beat[], index: number): WireSpot {
  const spot = spotOf(beats, index);
  return spot.at === 'beat'
    ? { at: 'beat', step: spot.step, beat: spot.kind }
    : spot;
}

/** The page's spot for the server's name of one. */
export function spotOfWire(spot: WireSpot): Spot {
  return spot.at === 'beat'
    ? { at: 'beat', step: spot.step, kind: spot.beat }
    : spot;
}

/** How many steps the server has applied at `spot`, out of `total`. */
export function appliedOn(spot: WireSpot, total: number): number {
  if (spot.at === 'start') return 0;
  if (spot.at === 'end') return total;
  return appliedAt([{ kind: spot.beat, step: spot.step }], 0, total);
}

/** How the stream stands with the presenter's last press. */
export type OnAir =
  /** This presenter keeps off the stream: presses send nothing. */
  | { kind: 'off' }
  /** Taking the ceremony off the stream. */
  | { kind: 'leaving' }
  /** The press is on its way. */
  | { kind: 'sending'; landed: WireSpot | null }
  /** The stream shows the last press. */
  | { kind: 'synced'; landed: WireSpot }
  /** The last send failed; it is sent again by itself. */
  | { kind: 'retrying'; landed: WireSpot | null }
  /** Another presenter drives the stream: nothing is sent until this one
      takes over. */
  | { kind: 'taken' };

/** The wait before the `failures`-th retry: 1 s, doubling, at most 10 s. */
export function retryDelay(failures: number): number {
  return Math.min(1000 * 2 ** Math.max(0, failures - 1), 10_000);
}

/**
 * How a presenter opening the ceremony meets the one on air: its own to go
 * on with (a reload of the same window), another presenter's, or none yet.
 */
export function meet(
  ceremony: CeremonyStatus | null | undefined,
  presenter: string,
): { action: 'start' | 'move' | 'taken'; seq: number } {
  if (!ceremony) return { action: 'start', seq: 0 };
  if (ceremony.presenter === presenter) {
    return { action: 'move', seq: ceremony.seq };
  }
  return { action: 'taken', seq: 0 };
}
